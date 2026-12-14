//! Remote images: downloaded once, scaled down, cached on disk and in memory.

use std::{
    collections::HashMap,
    fs,
    io::{Cursor, ErrorKind},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};

use anyhow::{Result, ensure};
use gpui_kit::{App, Global, RenderImage};
use image::{DynamicImage, Frame, ImageFormat, ImageReader, Limits, imageops::FilterType};
use tokio::sync::Semaphore;

use crate::{api::runtime, config};

const MAX_DOWNLOAD_BYTES: usize = 25 * 1024 * 1024;
const MAX_PARALLEL_DOWNLOADS: usize = 8;
const MAX_IN_MEMORY: usize = 600;
/// A few thousand covers and banners. Trimmed when the app starts.
const MAX_ON_DISK: u64 = 512 * 1024 * 1024;
const MARK_USED_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const BLUR_SIGMA: f32 = 5.;

/// Largest width an image is displayed at, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageSize {
    /// A blurred version, to fill the space around or behind another image.
    Blur = 64,
    Thumb = 120,
    Cover = 420,
    /// A screenshot inside a dialog.
    Large = 1280,
    Hero = 1920,
}

type Key = (String, ImageSize);

#[derive(Default)]
struct ImageStore {
    entries: HashMap<Key, Entry>,
    clock: u64,
    /// The clock when the frame being drawn started: images used since then are on screen.
    frame_start: u64,
    /// An eviction is waiting for the end of the frame.
    eviction_pending: bool,
}

struct Entry {
    image: Loadable,
    last_used: u64,
}

enum Loadable {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

impl Global for ImageStore {}

pub fn init(cx: &mut App) {
    cx.set_global(ImageStore::default());
    if let Some(dir) = config::image_cache_dir() {
        runtime().spawn_blocking(move || {
            if let Err(error) = trim_disk_cache(&dir, MAX_ON_DISK) {
                eprintln!("cannot trim the image cache: {error:#}");
            }
        });
    }
}

/// Removes the images used least lately until the cache is well under `limit`, so that it is not
/// trimmed again on every start. Leftovers of an interrupted write go first.
fn trim_disk_cache(dir: &Path, limit: u64) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        // Nothing was cached yet.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let mut files = Vec::new();
    let mut total = 0;
    for entry in entries {
        let entry = entry?;
        let metadata = entry.metadata()?;
        if !metadata.is_file() {
            continue;
        }
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "tmp") {
            // An image being written right now is only missed until the next start.
            let _ = fs::remove_file(path);
            continue;
        }
        total += metadata.len();
        files.push((metadata.modified()?, metadata.len(), path));
    }
    if total <= limit {
        return Ok(());
    }
    files.sort_by_key(|(used, _, _)| *used);
    let target = limit / 10 * 8;
    for (_, size, path) in files {
        if total <= target {
            break;
        }
        // One being read right now stays, and the next one goes in its place.
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
    Ok(())
}

/// Dates a cached image as just used, so that trimming the cache keeps it. Once a day is enough
/// to tell the images in use from the forgotten ones, and spares a write on every read.
fn mark_used(path: &Path) {
    let Ok(modified) = fs::metadata(path).and_then(|metadata| metadata.modified()) else {
        return;
    };
    let now = SystemTime::now();
    if now
        .duration_since(modified)
        .is_ok_and(|age| age > MARK_USED_EVERY)
        && let Ok(file) = fs::File::options().write(true).open(path)
    {
        let _ = file.set_modified(now);
    }
}

/// Marks the start of a frame. The root view calls it before anything else, so that an eviction
/// can tell the images on screen from those that left it.
pub fn begin_frame(cx: &mut App) {
    let store = cx.global_mut::<ImageStore>();
    store.frame_start = store.clock + 1;
}

/// Where an image stands.
pub enum Picture {
    Ready(Arc<RenderImage>),
    /// On its way. Screens show a placeholder of the same size, so nothing jumps.
    Loading,
    /// It could not be downloaded or read.
    Missing,
}

/// Returns the image if it is in memory.
pub fn load(url: &str, size: ImageSize, cx: &mut App) -> Option<Arc<RenderImage>> {
    match picture(url, size, cx) {
        Picture::Ready(image) => Some(image),
        Picture::Loading | Picture::Missing => None,
    }
}

/// The image if it is in memory. Otherwise starts loading it, and the windows are redrawn when
/// it arrives.
pub fn picture(url: &str, size: ImageSize, cx: &mut App) -> Picture {
    let store = cx.global_mut::<ImageStore>();
    store.clock += 1;
    let clock = store.clock;
    let key = (url.to_owned(), size);
    if let Some(entry) = store.entries.get_mut(&key) {
        entry.last_used = clock;
        return match &entry.image {
            Loadable::Ready(image) => Picture::Ready(image.clone()),
            Loadable::Loading => Picture::Loading,
            Loadable::Failed => Picture::Missing,
        };
    }
    store.entries.insert(
        key.clone(),
        Entry {
            image: Loadable::Loading,
            last_used: clock,
        },
    );
    // Evicting now could drop an image the rest of this frame is about to draw. It would load
    // again, redraw the window and be evicted again, forever.
    if store.entries.len() > MAX_IN_MEMORY && !store.eviction_pending {
        store.eviction_pending = true;
        cx.defer(evict);
    }

    let request = runtime().spawn(fetch(url.to_owned(), size));
    cx.spawn(async move |cx| {
        let image = match request.await {
            Ok(Ok(image)) => Loadable::Ready(Arc::new(to_render_image(image))),
            _ => Loadable::Failed,
        };
        cx.update(|cx| {
            if let Some(entry) = cx.global_mut::<ImageStore>().entries.get_mut(&key) {
                entry.image = image;
            }
            cx.refresh_windows();
        });
    })
    .detach();
    Picture::Loading
}

/// Lets failed images be tried again.
pub fn forget_failures(cx: &mut App) {
    cx.global_mut::<ImageStore>()
        .entries
        .retain(|_, entry| !matches!(entry.image, Loadable::Failed));
}

fn evict(cx: &mut App) {
    let store = cx.global_mut::<ImageStore>();
    store.eviction_pending = false;
    let dropped: Vec<_> = evictable(store)
        .into_iter()
        .filter_map(|key| match store.entries.remove(&key)?.image {
            Loadable::Ready(image) => Some(image),
            _ => None,
        })
        .collect();
    // Frees the copy in GPU memory too.
    for image in dropped {
        cx.drop_image(image, None);
    }
}

/// The oldest loaded images, when the store holds too many. Those drawn in the current frame are
/// never among them: a screen that shows more than the limit keeps them all until it shows fewer.
fn evictable(store: &ImageStore) -> Vec<Key> {
    if store.entries.len() <= MAX_IN_MEMORY {
        return vec![];
    }
    let mut by_age: Vec<_> = store
        .entries
        .iter()
        .filter(|(_, entry)| {
            matches!(entry.image, Loadable::Ready(_)) && entry.last_used < store.frame_start
        })
        .map(|(key, entry)| (entry.last_used, key))
        .collect();
    by_age.sort_by_key(|(age, _)| *age);
    by_age
        .into_iter()
        .take(MAX_IN_MEMORY / 4)
        .map(|(_, key)| key.clone())
        .collect()
}

async fn fetch(url: String, size: ImageSize) -> Result<DynamicImage> {
    static DOWNLOADS: Semaphore = Semaphore::const_new(MAX_PARALLEL_DOWNLOADS);
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();

    let cached = cache_path(&url, size);
    if let Some(path) = cached.clone() {
        let hit = tokio::task::spawn_blocking(move || {
            let image = decode(&fs::read(&path)?)?;
            mark_used(&path);
            Ok(image)
        })
        .await?;
        if hit.is_ok() {
            return hit;
        }
    }

    let bytes = {
        let _permit = DOWNLOADS.acquire().await?;
        let http = HTTP.get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default()
        });
        let mut response = http.get(&url).send().await?.error_for_status()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            bytes.extend_from_slice(&chunk);
            ensure!(bytes.len() <= MAX_DOWNLOAD_BYTES, "image is too large");
        }
        bytes
    };
    tokio::task::spawn_blocking(move || {
        let mut image = decode(&bytes)?;
        let width = size as u32;
        if image.width() > width {
            let height = (image.height() * width / image.width()).max(1);
            image = image.resize_exact(width, height, FilterType::Lanczos3);
        }
        if size == ImageSize::Blur {
            image = image.blur(BLUR_SIGMA);
        }
        // The cache is an optimisation: failing to write it must not lose the image.
        if let Some(path) = cached {
            let _ = store(&image, path);
        }
        Ok(image)
    })
    .await?
}

/// An image at the size covers are kept, for something other than the screen, like an icon.
pub async fn download(url: String) -> Result<DynamicImage> {
    fetch(url, ImageSize::Cover).await
}

fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    reader.limits(limits);
    Ok(reader.decode()?)
}

fn store(image: &DynamicImage, path: PathBuf) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut bytes = Cursor::new(Vec::new());
    // JPEG has no alpha, so only opaque images can use it.
    if image.color().has_alpha() {
        image.write_to(&mut bytes, ImageFormat::Png)?;
    } else {
        image.write_to(&mut bytes, ImageFormat::Jpeg)?;
    }
    // Write then rename, so a crash cannot leave half an image behind.
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes.into_inner())?;
    fs::rename(temporary, path)?;
    Ok(())
}

fn cache_path(url: &str, size: ImageSize) -> Option<PathBuf> {
    // FNV-1a: file names must stay the same across Rust versions, unlike `DefaultHasher`.
    let hash = url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    Some(config::image_cache_dir()?.join(format!("{hash:016x}-{}", size as u32)))
}

/// GPUI textures are BGRA.
fn to_render_image(image: DynamicImage) -> RenderImage {
    let mut pixels = image.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    RenderImage::new(vec![Frame::new(pixels)])
}

#[cfg(test)]
mod tests {
    use image::RgbaImage;

    use super::*;

    fn ready() -> Loadable {
        let pixels = RgbaImage::new(1, 1);
        Loadable::Ready(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
    }

    /// A store with `count` loaded images, the first drawn in an earlier frame and the rest in
    /// the current one.
    fn store(count: usize, earlier: usize) -> ImageStore {
        let mut store = ImageStore::default();
        for index in 0..count {
            store.clock += 1;
            if index == earlier {
                store.frame_start = store.clock;
            }
            let entry = Entry {
                image: ready(),
                last_used: store.clock,
            };
            store
                .entries
                .insert((format!("https://img/{index}"), ImageSize::Cover), entry);
        }
        store
    }

    #[test]
    fn keeps_every_image_of_the_current_frame() {
        let store = store(MAX_IN_MEMORY + 50, 0);
        assert!(evictable(&store).is_empty());
    }

    #[test]
    fn evicts_the_oldest_images_off_screen() {
        let store = store(MAX_IN_MEMORY + 1, 10);
        let evicted = evictable(&store);
        assert_eq!(evicted.len(), 10);
        assert!(evicted.iter().all(|(url, _)| {
            let index: usize = url.trim_start_matches("https://img/").parse().unwrap_or(99);
            index < 10
        }));
    }

    #[test]
    fn evicts_nothing_under_the_limit() {
        let store = store(MAX_IN_MEMORY, MAX_IN_MEMORY);
        assert!(evictable(&store).is_empty());
    }

    #[test]
    fn trims_the_disk_cache_from_the_least_used() {
        let dir = std::env::temp_dir().join(format!("uroboros-trim-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let now = SystemTime::now();
        for (index, days) in [3, 1, 2, 0].into_iter().enumerate() {
            let path = dir.join(format!("image-{index}"));
            fs::write(&path, [0; 100]).unwrap();
            let used = now - Duration::from_secs(days * 24 * 60 * 60);
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(used)
                .unwrap();
        }
        fs::write(dir.join("half.tmp"), [0; 10]).unwrap();

        trim_disk_cache(&dir, 300).unwrap();
        let mut left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        fs::remove_dir_all(&dir).unwrap();
        // 400 bytes over a limit of 300: down to 240, so the two oldest go.
        assert_eq!(left, ["image-1", "image-3"]);
    }

    #[test]
    fn a_missing_disk_cache_is_not_an_error() {
        let dir = std::env::temp_dir().join("uroboros-no-such-cache");
        assert!(trim_disk_cache(&dir, 1).is_ok());
    }
}
