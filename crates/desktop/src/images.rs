//! Remote images: downloaded once, scaled down, cached on disk and in memory.

use std::{
    collections::HashMap,
    fs,
    io::Cursor,
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};

use anyhow::{Result, ensure};
use gpui_kit::{App, Global, RenderImage};
use image::{DynamicImage, Frame, ImageFormat, ImageReader, Limits, imageops::FilterType};
use tokio::sync::Semaphore;

use crate::{api::runtime, config};

const MAX_DOWNLOAD_BYTES: usize = 25 * 1024 * 1024;
const MAX_PARALLEL_DOWNLOADS: usize = 8;
const MAX_IN_MEMORY: usize = 600;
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

#[derive(Default)]
struct ImageStore {
    entries: HashMap<(String, ImageSize), Entry>,
    clock: u64,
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
    evict(cx);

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
    if store.entries.len() <= MAX_IN_MEMORY {
        return;
    }
    let mut by_age: Vec<_> = store
        .entries
        .iter()
        .filter(|(_, entry)| matches!(entry.image, Loadable::Ready(_)))
        .map(|(key, entry)| (entry.last_used, key.clone()))
        .collect();
    by_age.sort_by_key(|(age, _)| *age);
    let dropped: Vec<_> = by_age
        .into_iter()
        .take(MAX_IN_MEMORY / 4)
        .filter_map(|(_, key)| match store.entries.remove(&key)?.image {
            Loadable::Ready(image) => Some(image),
            _ => None,
        })
        .collect();
    // Frees the copy in GPU memory too.
    for image in dropped {
        cx.drop_image(image, None);
    }
}

async fn fetch(url: String, size: ImageSize) -> Result<DynamicImage> {
    static DOWNLOADS: Semaphore = Semaphore::const_new(MAX_PARALLEL_DOWNLOADS);
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();

    let cached = cache_path(&url, size);
    if let Some(path) = cached.clone() {
        let hit = tokio::task::spawn_blocking(move || decode(&fs::read(path)?)).await?;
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
