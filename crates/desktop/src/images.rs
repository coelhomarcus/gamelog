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
/// Pixels kept in memory, about 280 covers. GPUI keeps as much again on the graphics card. By size and
/// not by number, for a screenshot takes as much as four covers.
const MAX_IN_MEMORY: usize = 256 * 1024 * 1024;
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
    /// What the loaded images take.
    bytes: usize,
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

/// The cache is flat. Never descend into a subdirectory or follow a redirected cache folder.
fn visit_cache(
    dir: &Path,
    mut visit: impl FnMut(PathBuf, fs::Metadata) -> Result<()>,
) -> Result<()> {
    let root = match fs::symlink_metadata(dir) {
        Ok(root) => root,
        // Nothing was cached yet.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    ensure!(root.is_dir(), "invalid image cache directory");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        ensure!(
            root.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "redirected image cache directory"
        );
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        if metadata.is_file() {
            visit(entry.path(), metadata)?;
        }
    }
    Ok(())
}

pub fn cache_size() -> Result<u64> {
    config::image_cache_dir()
        .as_deref()
        .map_or(Ok(0), disk_size)
}

fn disk_size(dir: &Path) -> Result<u64> {
    let mut bytes = 0;
    visit_cache(dir, |_, metadata| {
        bytes += metadata.len();
        Ok(())
    })?;
    Ok(bytes)
}

pub fn clear_cache() -> Result<()> {
    if let Some(dir) = config::image_cache_dir() {
        clear_files(&dir)?;
    }
    Ok(())
}

fn clear_files(dir: &Path) -> Result<()> {
    let mut failed = None;
    visit_cache(dir, |path, _| {
        if let Err(error) = fs::remove_file(path)
            && error.kind() != ErrorKind::NotFound
        {
            failed = Some(error);
        }
        Ok(())
    })?;
    if let Some(error) = failed {
        return Err(error.into());
    }
    Ok(())
}

/// Removes the images used least lately until the cache is well under `limit`, so that it is not
/// trimmed again on every start. Leftovers of an interrupted write go first.
fn trim_disk_cache(dir: &Path, limit: u64) -> Result<()> {
    let mut files = Vec::new();
    let mut total = 0;
    visit_cache(dir, |path, metadata| {
        if path.extension().is_some_and(|extension| extension == "tmp") {
            // An image being written right now is only missed until the next start.
            let _ = fs::remove_file(path);
            return Ok(());
        }
        total += metadata.len();
        files.push((metadata.modified()?, metadata.len(), path));
        Ok(())
    })?;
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
    request(url, size, true, cx)
}

/// Like [`load`], but the image never reaches the disk: for pictures seen once and rarely again,
/// which would only push the covers and banners out of the cache.
pub fn load_transient(url: &str, size: ImageSize, cx: &mut App) -> Option<Arc<RenderImage>> {
    match picture_transient(url, size, cx) {
        Picture::Ready(image) => Some(image),
        Picture::Loading | Picture::Missing => None,
    }
}

/// Like [`picture`], but kept in memory only. See [`load_transient`].
pub fn picture_transient(url: &str, size: ImageSize, cx: &mut App) -> Picture {
    request(url, size, false, cx)
}

fn request(url: &str, size: ImageSize, persist: bool, cx: &mut App) -> Picture {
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

    let request = runtime().spawn(fetch(url.to_owned(), size, persist));
    cx.spawn(async move |cx| {
        let image = match request.await {
            Ok(Ok(image)) => Loadable::Ready(Arc::new(to_render_image(image))),
            _ => Loadable::Failed,
        };
        cx.update(|cx| {
            let store = cx.global_mut::<ImageStore>();
            if store.arrived(&key, image) {
                // Evicting in the middle of a frame could drop an image the rest of it is about
                // to draw. It would load again, redraw the window and be evicted again, forever.
                cx.defer(evict);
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

/// Lets go of every image, for a window nobody sees. What is still on screen somewhere loads again
/// from the disk.
pub fn release_all(cx: &mut App) {
    let store = cx.global_mut::<ImageStore>();
    store.bytes = 0;
    let entries = std::mem::take(&mut store.entries);
    drop_images(entries.into_values().map(|entry| entry.image), cx);
    // The last frame drawn points to images that are gone.
    cx.refresh_windows();
}

fn evict(cx: &mut App) {
    let store = cx.global_mut::<ImageStore>();
    store.eviction_pending = false;
    let dropped: Vec<_> = (store.evictable(MAX_IN_MEMORY).into_iter())
        .filter_map(|key| store.remove(&key))
        .collect();
    drop_images(dropped, cx);
}

/// Frees the copies in GPU memory too.
fn drop_images(images: impl IntoIterator<Item = Loadable>, cx: &mut App) {
    for image in images {
        if let Loadable::Ready(image) = image {
            cx.drop_image(image, None);
        }
    }
}

impl Loadable {
    /// Four bytes for each pixel.
    fn bytes(&self) -> usize {
        match self {
            Self::Ready(image) => {
                let size = image.size(0);
                size.width.0.max(0) as usize * size.height.0.max(0) as usize * 4
            }
            Self::Loading | Self::Failed => 0,
        }
    }
}

impl ImageStore {
    /// Keeps an image that was on its way, unless nobody waits for it any more. Answers whether an
    /// eviction has to follow.
    fn arrived(&mut self, key: &Key, image: Loadable) -> bool {
        let Some(entry) = self.entries.get_mut(key) else {
            return false;
        };
        // Released and asked for again meanwhile, it arrives twice.
        if matches!(entry.image, Loadable::Ready(_)) {
            return false;
        }
        self.bytes += image.bytes();
        entry.image = image;
        let is_due = self.bytes > MAX_IN_MEMORY && !self.eviction_pending;
        self.eviction_pending |= is_due;
        is_due
    }

    fn remove(&mut self, key: &Key) -> Option<Loadable> {
        let image = self.entries.remove(key)?.image;
        self.bytes -= image.bytes();
        Some(image)
    }

    /// The oldest loaded images, down to three quarters of `limit`, when the store takes more than
    /// that. Those drawn in the current frame are never among them: a screen that shows more than
    /// the limit keeps them all until it shows fewer.
    fn evictable(&self, limit: usize) -> Vec<Key> {
        if self.bytes <= limit {
            return vec![];
        }
        let mut by_age: Vec<_> = (self.entries.iter())
            .filter(|(_, entry)| {
                matches!(entry.image, Loadable::Ready(_)) && entry.last_used < self.frame_start
            })
            .collect();
        by_age.sort_by_key(|(_, entry)| entry.last_used);
        let mut left = self.bytes;
        by_age
            .into_iter()
            .take_while(|(_, entry)| {
                let is_over = left > limit / 4 * 3;
                left -= entry.image.bytes();
                is_over
            })
            .map(|(key, _)| key.clone())
            .collect()
    }
}

async fn fetch(url: String, size: ImageSize, persist: bool) -> Result<DynamicImage> {
    static DOWNLOADS: Semaphore = Semaphore::const_new(MAX_PARALLEL_DOWNLOADS);
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();

    // Not even read: what an older version left is never touched again, so trimming takes it first.
    let cached = if persist {
        cache_path(&url, size)
    } else {
        None
    };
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
    fetch(url, ImageSize::Cover, true).await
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

    /// What each image of these tests takes.
    const PIXEL: usize = 4;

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
            store.bytes += entry.image.bytes();
            store
                .entries
                .insert((format!("https://img/{index}"), ImageSize::Cover), entry);
        }
        store
    }

    #[test]
    fn keeps_every_image_of_the_current_frame() {
        assert!(store(50, 0).evictable(40 * PIXEL).is_empty());
    }

    #[test]
    fn evicts_the_oldest_images_off_screen() {
        let evicted = |store: ImageStore| {
            let mut indices: Vec<usize> = (store.evictable(40 * PIXEL).iter())
                .filter_map(|(url, _)| url.trim_start_matches("https://img/").parse().ok())
                .collect();
            indices.sort_unstable();
            indices
        };
        // Down to 30 of them, however many are off screen.
        assert_eq!(evicted(store(41, 40)), (0..11).collect::<Vec<_>>());
        assert_eq!(evicted(store(41, 5)), (0..5).collect::<Vec<_>>());
    }

    #[test]
    fn evicts_nothing_under_the_limit() {
        assert!(store(40, 40).evictable(40 * PIXEL).is_empty());
    }

    #[test]
    fn counts_what_comes_and_goes() {
        let mut store = ImageStore::default();
        let key = ("https://img/1".to_owned(), ImageSize::Cover);
        // Released while it was on its way: there is nowhere to keep it.
        assert!(!store.arrived(&key, ready()));
        assert_eq!(store.bytes, 0);
        let entry = Entry {
            image: Loadable::Loading,
            last_used: 1,
        };
        store.entries.insert(key.clone(), entry);
        store.arrived(&key, ready());
        assert_eq!(store.bytes, PIXEL);
        store.remove(&key);
        assert_eq!(store.bytes, 0);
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
        assert_eq!(disk_size(&dir).unwrap(), 0);
        clear_files(&dir).unwrap();
    }

    #[test]
    fn only_files_inside_the_image_cache_are_counted_and_cleared() {
        let root = std::env::temp_dir().join(format!("uroboros-clear-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dir = root.join("images");
        let protected = ["icons", "profile", "backups", "images/nested"];
        for folder in protected {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join("keep"), b"keep").unwrap();
        }
        fs::write(dir.join("cover"), [0; 17]).unwrap();
        fs::write(dir.join("partial.tmp"), [0; 5]).unwrap();
        fs::write(dir.join("empty"), []).unwrap();
        assert_eq!(disk_size(&dir).unwrap(), 22);
        clear_files(&dir).unwrap();
        assert_eq!(disk_size(&dir).unwrap(), 0);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        for folder in protected {
            assert_eq!(fs::read(root.join(folder).join("keep")).unwrap(), b"keep");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
