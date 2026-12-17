//! A separate namespace per use, even when the URL and resized width coincide.
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::Result;
use uroboros_shared::ArtworkKind;

use super::{ImageSize, visit_cache};
use crate::{api::Api, config};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Cache {
    Covers,
    Boxes,
    Banners,
    Logos,
    Screenshots,
    Other,
    All,
}

impl Cache {
    pub const GROUPS: [Self; Self::All as usize] = [
        Self::Covers,
        Self::Boxes,
        Self::Banners,
        Self::Logos,
        Self::Screenshots,
        Self::Other,
    ];

    fn prefix(self) -> &'static str {
        match self {
            Self::Covers => "cover",
            Self::Boxes => "box",
            Self::Banners => "banner",
            Self::Logos => "logo",
            Self::Screenshots => "shot",
            Self::Other => "other",
            Self::All => unreachable!("only a category can own a file"),
        }
    }

    fn of(path: &Path) -> Self {
        let prefix = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.split_once('-'));
        Self::GROUPS
            .into_iter()
            .find(|group| prefix.is_some_and(|(p, _)| p == group.prefix()))
            .unwrap_or(Self::Other)
    }

    pub(super) fn includes(self, group: Self) -> bool {
        self == Self::All || self == group
    }

    pub(super) fn path(self, url: &str, size: ImageSize) -> Option<Paths> {
        Some(self.paths_in(&config::image_cache_dir()?, url, size))
    }

    fn paths_in(self, dir: &Path, url: &str, size: ImageSize) -> Paths {
        let name = format!("{:016x}-{}", hash(url), size as u32);
        Paths {
            current: dir.join(format!("{}-{name}", self.prefix())),
            old: dir.join(&name),
            unclassified: dir.join(format!("old-{name}")),
        }
    }

    pub(super) fn ticket(self) -> Ticket {
        Ticket {
            cache: self,
            generation: GENERATIONS[self as usize].load(Ordering::Acquire),
        }
    }
}

// FNV-1a, unchanged so the previous cache stays usable.
fn hash(url: &str) -> u64 {
    url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[derive(Clone)]
pub(super) struct Paths {
    pub current: PathBuf,
    old: PathBuf,
    unclassified: PathBuf,
}

impl Paths {
    /// A request knows the use of the file even if the catalogue no longer does.
    pub(super) fn existing(self) -> PathBuf {
        if !self.current.exists() {
            for source in [self.old, self.unclassified] {
                if source.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
                    if !self.current.exists() && fs::rename(&source, &self.current).is_err() {
                        return source;
                    }
                    break;
                }
            }
        }
        self.current
    }
}

// Only worker threads take this lock. A download or compression started before
// a clear must not put the corresponding file back after the clear finishes.
static FILES: Mutex<()> = Mutex::new(());
static GENERATIONS: [AtomicU64; Cache::GROUPS.len()] =
    [const { AtomicU64::new(0) }; Cache::GROUPS.len()];

#[derive(Clone, Copy)]
pub(super) struct Ticket {
    pub cache: Cache,
    generation: u64,
}

impl Ticket {
    pub(super) fn current(self) -> bool {
        self.generation == self.cache.ticket().generation
    }

    pub(super) fn write(self, path: &Path, bytes: Vec<u8>) -> Result<()> {
        let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
        if self.current() {
            let temporary = path.with_extension("tmp");
            fs::write(&temporary, bytes)?;
            fs::rename(temporary, path)?;
        }
        Ok(())
    }
}

#[derive(Default, Clone, Copy)]
pub struct CacheSizes([u64; Cache::GROUPS.len()]);

impl CacheSizes {
    pub fn bytes(&self, cache: Cache) -> u64 {
        match cache {
            Cache::All => self.0.iter().sum(),
            group => self.0[group as usize],
        }
    }
}

pub(super) fn disk_sizes(dir: &Path) -> Result<CacheSizes> {
    let mut sizes = CacheSizes::default();
    visit_cache(dir, |path, metadata| {
        sizes.0[Cache::of(&path) as usize] += metadata.len();
        Ok(())
    })?;
    Ok(sizes)
}

/// Old filenames contain only a URL hash and width. Consult local metadata
/// once, when settings opens, never the network or the startup path.
pub async fn cache_sizes(api: Option<Api>) -> Result<CacheSizes> {
    let Some(dir) = config::image_cache_dir() else {
        return Ok(CacheSizes::default());
    };
    let root = dir.clone();
    let mut old = tokio::task::spawn_blocking(move || legacy_files(&root)).await??;
    if !old.is_empty()
        && let Some(api) = api
    {
        let mut art = HashMap::new();
        let mut scans = HashSet::new();
        let result = api
            .backend()
            .state()
            .db
            .visit_cached_art(
                |kind, url| {
                    let key = hash(url);
                    if old.contains_key(&key) {
                        art.insert(
                            key,
                            match kind {
                                ArtworkKind::Cover => Cache::Covers,
                                ArtworkKind::Hero => Cache::Banners,
                                ArtworkKind::Logo => Cache::Logos,
                            },
                        );
                    }
                },
                |edition| {
                    for side in [
                        Some(&edition.front),
                        edition.back.as_ref(),
                        edition.spine.as_ref(),
                        edition.disc.as_ref(),
                        edition.cart_front.as_ref(),
                        edition.cart_back.as_ref(),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        let key = hash(&side.url);
                        if old.contains_key(&key) {
                            scans.insert(key);
                        }
                    }
                },
            )
            .await;
        if result.is_ok() {
            tokio::task::spawn_blocking(move || {
                for (hash, files) in old.drain() {
                    for (path, width) in files {
                        let group =
                            legacy_group(width, art.get(&hash).copied(), scans.contains(&hash));
                        let prefix = group.map_or("old", Cache::prefix);
                        let dest = path.with_file_name(format!("{prefix}-{hash:016x}-{width}"));
                        let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
                        if !dest.exists() {
                            let _ = fs::rename(path, dest);
                        }
                    }
                }
            })
            .await?;
        }
    }
    tokio::task::spawn_blocking(move || disk_sizes(&dir)).await?
}

fn legacy_group(width: u32, art: Option<Cache>, scan: bool) -> Option<Cache> {
    // A catalogue cover can also be the front scan of a box.
    if width == ImageSize::Hero as u32 {
        Some(Cache::Banners)
    } else if scan && (art.is_none() || width == ImageSize::Large as u32) {
        Some(Cache::Boxes)
    } else {
        art
    }
}

type LegacyFiles = HashMap<u64, Vec<(PathBuf, u32)>>;
fn legacy_files(dir: &Path) -> Result<LegacyFiles> {
    let mut files = LegacyFiles::new();
    visit_cache(dir, |path, _| {
        if let Some((key, width)) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.split_once('-'))
            && key.len() == 16
            && let (Ok(key), Ok(width)) = (u64::from_str_radix(key, 16), width.parse::<u32>())
        {
            files.entry(key).or_default().push((path, width));
        }
        Ok(())
    })?;
    Ok(files)
}

pub fn clear_cache(cache: Cache) -> Result<()> {
    clear_in(config::image_cache_dir().as_deref(), cache)
}

fn clear_in(dir: Option<&Path>, cache: Cache) -> Result<()> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    for group in Cache::GROUPS {
        if cache.includes(group) {
            GENERATIONS[group as usize].fetch_add(1, Ordering::AcqRel);
        }
    }
    if let Some(dir) = dir {
        clear_files(dir, cache)?;
    }
    Ok(())
}

pub(super) fn clear_files(dir: &Path, cache: Cache) -> Result<()> {
    let mut failed = None;
    visit_cache(dir, |path, _| {
        if cache.includes(Cache::of(&path))
            && let Err(error) = fs::remove_file(path)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_boxes_keeps_the_same_url_in_every_other_category_and_rejects_late_writes() {
        let dir =
            std::env::temp_dir().join(format!("uroboros-cache-groups-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = |group: Cache| {
            group
                .paths_in(&dir, "https://example.com/shared", ImageSize::Cover)
                .current
        };
        for group in Cache::GROUPS {
            fs::write(path(group), [1; 10]).unwrap();
        }
        let pending = Cache::Boxes.ticket();
        let cover = Cache::Covers.ticket();
        assert_eq!(disk_sizes(&dir).unwrap().bytes(Cache::All), 60);
        clear_in(Some(&dir), Cache::Boxes).unwrap();
        pending.write(&path(Cache::Boxes), vec![2; 12]).unwrap();
        assert!(!path(Cache::Boxes).exists());
        assert!(cover.current());
        let sizes = disk_sizes(&dir).unwrap();
        for group in Cache::GROUPS {
            assert_eq!(
                sizes.bytes(group),
                if group == Cache::Boxes { 0 } else { 10 }
            );
        }
        assert_eq!(sizes.bytes(Cache::All), 50);
        Cache::Boxes
            .ticket()
            .write(&path(Cache::Boxes), vec![3; 12])
            .unwrap();
        assert_eq!(disk_sizes(&dir).unwrap().bytes(Cache::Boxes), 12);
        clear_in(Some(&dir), Cache::All).unwrap();
        assert!(!cover.current());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn adopts_an_old_thumbnail_without_redownloading_or_losing_the_cover() {
        let dir =
            std::env::temp_dir().join(format!("uroboros-cache-legacy-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let paths = Cache::Covers.paths_in(&dir, "https://example.com/cover", ImageSize::Cover);
        fs::write(&paths.old, b"old").unwrap();
        assert_eq!(legacy_files(&dir).unwrap().len(), 1);
        let file = paths.existing();
        assert_eq!(Cache::of(&file), Cache::Covers);
        assert_eq!(fs::read(file).unwrap(), b"old");
        assert!(legacy_files(&dir).unwrap().is_empty());
        assert_eq!(
            legacy_group(420, Some(Cache::Covers), true),
            Some(Cache::Covers)
        );
        assert_eq!(
            legacy_group(1280, Some(Cache::Covers), true),
            Some(Cache::Boxes)
        );
        assert_eq!(legacy_group(420, None, false), None);
        assert_eq!(legacy_group(1920, None, false), Some(Cache::Banners));
        fs::remove_dir_all(dir).unwrap();
    }
}
