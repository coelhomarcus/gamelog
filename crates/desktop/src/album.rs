//! The user's own screenshots and images of their games, kept in `gallery\` beside the catalogue.
//!
//! Each file is named by the SHA-256 of its bytes and never changes once written, so the same image is
//! kept once however many games have it, and every automatic copy of the catalogue still finds the
//! files it names: those copies are JSON only. A file goes only when neither the catalogue nor any
//! kept copy names it ([`prune`]). A backup the user saves to take elsewhere is a zip of the JSON and
//! the files it names ([`write_zip`]), and restoring one brings them back ([`read_zip`]).

use std::{
    collections::HashSet,
    fs,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context as _, Result, bail, ensure};
use sha2::{Digest as _, Sha256};
use uroboros_shared::{GalleryImage, GalleryInput};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::config;

/// Larger than any screenshot, smaller than a mistake.
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;
/// As much as a restore takes.
const MAX_JSON_BYTES: u64 = 64 * 1024 * 1024;
/// A file written this lately may be one whose image the catalogue has not recorded yet.
const GRACE: Duration = Duration::from_secs(60 * 60);
/// What a zip backup holds: the JSON, and the files under a folder of their own.
pub const ZIP_JSON: &str = "backup.json";
const ZIP_FOLDER: &str = "gallery/";

/// Where the file of `image` is, or would be.
pub fn path(image: &GalleryImage) -> Result<PathBuf> {
    Ok(path_in(&config::gallery_dir()?, &image.file_name()))
}

/// Files go in folders by the first two digits of their name, so that none holds thousands.
fn path_in(dir: &Path, name: &str) -> PathBuf {
    dir.join(name.get(..2).unwrap_or("00")).join(name)
}

/// Keeps a copy of the image at `source` and says how to name it. Any image the gallery takes, of
/// any name: what it is comes from its bytes.
pub fn import(source: &Path) -> Result<GalleryInput> {
    let size = fs::metadata(source)?.len();
    ensure!(size <= MAX_BYTES, "a imagem passa de 50 MB");
    let bytes = fs::read(source).with_context(|| format!("cannot read {}", source.display()))?;
    let format = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Png) => "png",
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::WebP) => "webp",
        Ok(image::ImageFormat::Gif) => "gif",
        _ => bail!("não é uma imagem PNG, JPEG, WebP ou GIF"),
    };
    let input = GalleryInput {
        hash: digest(&bytes),
        format: format.to_owned(),
    };
    store(&config::gallery_dir()?, &input, &bytes)?;
    Ok(input)
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Writes the file unless it is there already, whole or not at all.
fn store(dir: &Path, input: &GalleryInput, bytes: &[u8]) -> Result<()> {
    let name = format!("{}.{}", input.hash, input.format);
    let path = path_in(dir, &name);
    if path.is_file() {
        return Ok(());
    }
    let folder = path.parent().context("no folder for the image")?;
    fs::create_dir_all(folder)?;
    let partial = folder.join(format!("{name}.tmp"));
    fs::write(&partial, bytes)?;
    fs::rename(&partial, &path)?;
    Ok(())
}

/// The input a file of the store, or of a zip, is named after.
fn named(name: &str) -> Option<GalleryInput> {
    let (hash, format) = name.split_once('.')?;
    let input = GalleryInput {
        hash: hash.to_owned(),
        format: format.to_owned(),
    };
    input.is_valid().then_some(input)
}

/// Deletes the files that no hash of `keep` names, but for those written within [`GRACE`]. Answers
/// how many went.
pub fn prune(keep: &HashSet<String>) -> Result<usize> {
    prune_in(&config::gallery_dir()?, keep, SystemTime::now())
}

fn prune_in(dir: &Path, keep: &HashSet<String>, now: SystemTime) -> Result<usize> {
    let folders = match fs::read_dir(dir) {
        Ok(folders) => folders,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    let mut removed = 0;
    for folder in folders {
        let folder = folder?;
        // Only the folders the store made, never one the user linked in.
        if !folder.file_type()?.is_dir() {
            continue;
        }
        for file in fs::read_dir(folder.path())? {
            let file = file?;
            let metadata = file.metadata()?;
            if !metadata.is_file() {
                continue;
            }
            let is_recent = (metadata.modified())
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .is_none_or(|age| age < GRACE);
            let name = file.file_name().to_string_lossy().into_owned();
            let is_kept = named(&name).is_some_and(|input| keep.contains(&input.hash));
            if !is_kept && !is_recent && fs::remove_file(file.path()).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}

/// Writes a backup at `target` with the files it names. Images are compressed already, so they go in
/// as they are. Answers how many of them were missing from this computer, and left out.
pub fn write_zip(target: &Path, json: &str, images: &[GalleryImage]) -> Result<usize> {
    write_zip_from(&config::gallery_dir()?, target, json, images)
}

fn write_zip_from(dir: &Path, target: &Path, json: &str, images: &[GalleryImage]) -> Result<usize> {
    let mut zip = ZipWriter::new(fs::File::create(target)?);
    zip.start_file(ZIP_JSON, SimpleFileOptions::default())?;
    zip.write_all(json.as_bytes())?;
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(false);
    let mut written = HashSet::new();
    let mut missing = 0;
    for image in images {
        let name = image.file_name();
        if !written.insert(name.clone()) {
            continue;
        }
        match fs::read(path_in(dir, &name)) {
            Ok(bytes) => {
                zip.start_file(format!("{ZIP_FOLDER}{name}"), stored)?;
                zip.write_all(&bytes)?;
            }
            Err(_) => missing += 1,
        }
    }
    zip.finish()?;
    Ok(missing)
}

/// Whether `path` is a zip, whatever it is called.
pub fn is_zip(path: &Path) -> bool {
    let mut start = [0; 4];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut start))
        .is_ok_and(|()| start == *b"PK\x03\x04")
}

/// Reads a zip backup: its JSON, after its images are in the store. An image whose bytes are not what
/// its name says is refused, and so is the whole backup: it is damaged.
pub fn read_zip(source: &Path) -> Result<String> {
    read_zip_into(&config::gallery_dir()?, source)
}

fn read_zip_into(dir: &Path, source: &Path) -> Result<String> {
    let mut zip = ZipArchive::new(fs::File::open(source)?).context("o arquivo não é um zip")?;
    let mut json = None;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        let name = entry.name().to_owned();
        if name == ZIP_JSON {
            let mut text = String::new();
            entry
                .by_ref()
                .take(MAX_JSON_BYTES)
                .read_to_string(&mut text)?;
            json = Some(text);
            continue;
        }
        // Anything else, a path that climbs out included, is not ours and is left alone.
        let Some(input) = name.strip_prefix(ZIP_FOLDER).and_then(named) else {
            continue;
        };
        let mut bytes = Vec::new();
        entry.by_ref().take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "uma imagem do backup passa de 50 MB"
        );
        ensure!(
            digest(&bytes) == input.hash,
            "a imagem {name} do backup está danificada"
        );
        store(dir, &input, &bytes)?;
    }
    json.context("o zip não tem o backup.json do Uroboros")
}

/// How many of `images` have no file on this computer.
pub fn missing(images: &[GalleryImage]) -> usize {
    let Ok(dir) = config::gallery_dir() else {
        return images.len();
    };
    let names: HashSet<String> = images.iter().map(GalleryImage::file_name).collect();
    names
        .iter()
        .filter(|name| !path_in(&dir, name).is_file())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("uroboros-album-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn image(bytes: &[u8], game_id: i64) -> GalleryImage {
        GalleryImage {
            id: game_id,
            game_id,
            hash: digest(bytes),
            format: "png".into(),
            added_at: chrono::DateTime::UNIX_EPOCH,
            note: String::new(),
        }
    }

    fn input(bytes: &[u8]) -> GalleryInput {
        GalleryInput {
            hash: digest(bytes),
            format: "png".into(),
        }
    }

    #[test]
    fn the_same_image_is_kept_once() {
        let dir = scratch("once");
        store(&dir, &input(b"one"), b"one").unwrap();
        store(&dir, &input(b"one"), b"one").unwrap();
        let path = path_in(&dir, &image(b"one", 1).file_name());
        assert_eq!(fs::read(&path).unwrap(), b"one");
        let folder = path.parent().unwrap();
        assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prunes_only_what_nobody_names_and_spares_what_just_came() {
        let dir = scratch("prune");
        for bytes in [&b"kept"[..], b"gone"] {
            store(&dir, &input(bytes), bytes).unwrap();
        }
        let keep = HashSet::from([digest(b"kept")]);
        // Just written: the catalogue may not have it yet.
        assert_eq!(prune_in(&dir, &keep, SystemTime::now()).unwrap(), 0);
        let later = SystemTime::now() + GRACE * 2;
        assert_eq!(prune_in(&dir, &keep, later).unwrap(), 1);
        assert!(path_in(&dir, &image(b"kept", 1).file_name()).is_file());
        assert!(!path_in(&dir, &image(b"gone", 1).file_name()).is_file());
        assert_eq!(
            prune_in(&scratch("none").join("missing"), &keep, later).unwrap(),
            0
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_zip_carries_each_image_once_and_brings_it_back() {
        let (here, there) = (scratch("zip-here"), scratch("zip-there"));
        store(&here, &input(b"shot"), b"shot").unwrap();
        let images = [image(b"shot", 1), image(b"shot", 2), image(b"lost", 3)];
        let target = here.join("backup.zip");
        let missing = write_zip_from(&here, &target, "{\"games\":[]}", &images).unwrap();
        assert_eq!(missing, 1);
        assert!(is_zip(&target));
        assert_eq!(
            ZipArchive::new(fs::File::open(&target).unwrap())
                .unwrap()
                .len(),
            2
        );

        let json = read_zip_into(&there, &target).unwrap();
        assert_eq!(json, "{\"games\":[]}");
        assert_eq!(
            fs::read(path_in(&there, &images[0].file_name())).unwrap(),
            b"shot"
        );
        fs::remove_dir_all(here).unwrap();
        fs::remove_dir_all(there).unwrap();
    }

    #[test]
    fn a_zip_with_a_damaged_image_or_no_backup_is_refused() {
        let dir = scratch("damaged");
        let write = |entries: &[(&str, &[u8])]| {
            let target = dir.join("bad.zip");
            let mut zip = ZipWriter::new(fs::File::create(&target).unwrap());
            for (name, bytes) in entries {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
            target
        };
        let wrong = format!("{ZIP_FOLDER}{}", image(b"other", 1).file_name());
        let damaged = write(&[(ZIP_JSON, b"{}"), (&wrong, b"not other")]);
        assert!(read_zip_into(&dir.join("store"), &damaged).is_err());
        let without_json = write(&[("notes.txt", b"hello")]);
        assert!(read_zip_into(&dir.join("store"), &without_json).is_err());
        // What is not ours is left out, a path that climbs out of the store above all.
        let climbing = write(&[(ZIP_JSON, b"{}"), ("gallery/../../evil.png", b"x")]);
        assert_eq!(read_zip_into(&dir.join("store"), &climbing).unwrap(), "{}");
        assert!(!is_zip(&dir.join("store")));
        fs::remove_dir_all(dir).unwrap();
    }
}
