//! Opens the archive of a game and finds what starts it.

use std::{
    borrow::Cow,
    fs::{self, File},
    io::{self, BufReader, Read as _, Write as _},
    os::windows::process::CommandExt as _,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use zip::{ZipArchive, result::ZipError};

use super::{
    disk,
    transfer::{Progress, Stop},
};
use crate::format;

/// What Windows' own `tar`, which is libarchive, opens besides zip.
const OTHER_ARCHIVES: [&str; 5] = ["rar", "7z", "tar", "gz", "xz"];
const COPY_BUFFER: usize = 256 * 1024;
/// Deeper than this there are only parts of the game.
const MAX_DEPTH: usize = 4;
/// How much of a program is searched for the name of who made its installer.
const SNIFFED: u64 = 4 * 1024 * 1024;

/// What a finished download left, for the user to go on from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The program that starts the game.
    Program(PathBuf),
    /// Programs that may start it: only the user knows which.
    Choice(Vec<PathBuf>),
    /// It has to be installed first, which only the user starts.
    Installer(PathBuf),
    /// Anything else, such as a soundtrack.
    Files,
    /// An archive nothing here opens, left as it came.
    Archive(PathBuf),
}

#[derive(Debug, thiserror::Error)]
pub enum UnpackError {
    #[error("stopped")]
    Stopped,
    #[error("Falta espaço no disco para extrair: são mais {}.", format::bytes(*.0))]
    NoSpace(u64),
    /// Not damaged, only of a kind this cannot read.
    #[error("unsupported archive")]
    Unsupported,
    #[error("O arquivo veio danificado ou não pôde ser extraído: {0}")]
    Damaged(String),
    #[error("Não foi possível gravar os arquivos: {0}")]
    Disk(#[from] io::Error),
}

impl From<ZipError> for UnpackError {
    fn from(error: ZipError) -> Self {
        match error {
            ZipError::Io(error) if is_damage(&error) => Self::Damaged(error.to_string()),
            ZipError::Io(error) => Self::Disk(error),
            ZipError::UnsupportedArchive(_) | ZipError::CompressionMethodNotSupported(_) => {
                Self::Unsupported
            }
            error => Self::Damaged(error.to_string()),
        }
    }
}

/// The bytes make no sense, as opposed to a disk that does not take them.
fn is_damage(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput | io::ErrorKind::UnexpectedEof
    )
}

pub fn is_archive(path: &Path) -> bool {
    let extension = extension(path);
    if extension == "001" {
        // The first part of an archive split by 7-Zip, which opens the others with it.
        return path
            .file_stem()
            .is_some_and(|stem| is_archive(Path::new(stem)));
    }
    extension == "zip" || OTHER_ARCHIVES.contains(&extension.as_str())
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Extracts `archive` into a folder of its own, `into`. Blocks: run it off the main thread.
/// What an attempt cut short left there is written over.
pub fn extract(
    archive: &Path,
    into: &Path,
    progress: &Progress,
    stop: &Stop,
) -> Result<(), UnpackError> {
    fs::create_dir_all(into)?;
    if extension(archive) == "zip" {
        match extract_zip(archive, into, progress, stop) {
            // A rare compression, which libarchive may know.
            Err(UnpackError::Unsupported) => {}
            done => return done,
        }
    }
    progress.set(0, None);
    extract_with_tools(archive, into, stop)
}

fn extract_zip(
    archive: &Path,
    into: &Path,
    progress: &Progress,
    stop: &Stop,
) -> Result<(), UnpackError> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(archive)?))?;
    let mut total = 0;
    for index in 0..archive.len() {
        total += archive.by_index_raw(index)?.size();
    }
    let missing = disk::free_space(into).map_or(0, |free| total.saturating_sub(free));
    if missing > 0 {
        return Err(UnpackError::NoSpace(missing));
    }
    progress.set(0, Some(total));
    let mut buffer = vec![0; COPY_BUFFER];
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        // A name that points out of the folder is not the game's.
        let Some(path) = safe_path(&decode_name(entry.name_raw())) else {
            continue;
        };
        let target = into.join(path);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if entry.is_symlink() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = File::create(&target)?;
        loop {
            if *stop.borrow() {
                return Err(UnpackError::Stopped);
            }
            let read = entry
                .read(&mut buffer)
                // Reading only fails on a damaged file: the disk gave it whole a moment ago.
                .map_err(|error| UnpackError::Damaged(error.to_string()))?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])?;
            progress.advance(read as u64);
        }
    }
    Ok(())
}

/// Windows 11 reads RAR and 7-Zip by itself; older ones refuse the file, and it stays as it is.
/// 7-Zip, when the computer has it, comes first: it also reads archives in parts and every kind
/// of RAR.
fn extract_with_tools(archive: &Path, into: &Path, stop: &Stop) -> Result<(), UnpackError> {
    if let Some(seven) = seven_zip() {
        let mut command = Command::new(seven);
        // `-y` answers yes to writing over what a cut attempt left; `-bso0` and `-bsp0` keep it
        // quiet, with no window to write to.
        command
            .arg("x")
            .arg("-y")
            .arg("-bso0")
            .arg("-bsp0")
            .arg(format!("-o{}", into.display()))
            .arg(archive);
        match wait_for(command, stop) {
            Err(UnpackError::Unsupported) => {}
            done => return done,
        }
    }
    let windows = std::env::var_os("SystemRoot").ok_or(UnpackError::Unsupported)?;
    // By its full path: another `tar` on the computer may not know these formats.
    let mut command = Command::new(PathBuf::from(windows).join(r"System32\tar.exe"));
    command.arg("-xf").arg(archive).arg("-C").arg(into);
    wait_for(command, stop)
}

/// The `7z.exe` of the 7-Zip installed on this computer, as its installer records it.
fn seven_zip() -> Option<PathBuf> {
    let key = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\7-Zip")
        .ok()?;
    ["Path64", "Path"]
        .iter()
        .filter_map(|name| key.get_string(name).ok())
        .map(|dir| PathBuf::from(dir).join("7z.exe"))
        .find(|program| program.is_file())
}

/// Runs a tool that extracts, without a window, until it ends or is asked to stop.
fn wait_for(mut command: Command, stop: &Stop) -> Result<(), UnpackError> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut tool = command
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|_| UnpackError::Unsupported)?;
    loop {
        if *stop.borrow() {
            tool.kill().ok();
            tool.wait().ok();
            return Err(UnpackError::Stopped);
        }
        match tool.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(_) => return Err(UnpackError::Unsupported),
            None => thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Old zips do not say how they write names, and those from Japan write them in Shift JIS.
fn decode_name(raw: &[u8]) -> Cow<'_, str> {
    if let Ok(name) = std::str::from_utf8(raw) {
        return name.into();
    }
    encoding_rs::SHIFT_JIS.decode_without_bom_handling(raw).0
}

/// Where a file of an archive goes inside its folder. `None` for a name that would leave it.
fn safe_path(name: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            // A drive, or a second stream of a file.
            part if part.contains(':') => return None,
            part => path.push(
                part.replace(['<', '>', '"', '|', '?', '*'], "_")
                    .trim_end_matches([' ', '.']),
            ),
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

/// Programs that come with games and do not start them.
const NOT_THE_GAME: [&str; 18] = [
    "setup", "install", "unins", "config", "setting", "crash", "redist", "directx", "dxsetup",
    "dxweb", "dotnet", "ndp4", "oalinst", "update", "report", "helper", "python", "readme",
];
const INSTALLERS: [&str; 2] = ["setup", "install"];
/// What the tools that make installers leave inside them.
const INSTALLER_MARKS: [&[u8]; 4] = [
    b"Inno Setup",
    b"Nullsoft.NSIS",
    b"InstallShield",
    b"Wise Installation",
];

/// What to do with a file that is no archive.
pub fn outcome_of_file(path: &Path) -> Outcome {
    match extension(path).as_str() {
        "exe" if is_installer(path) => Outcome::Installer(path.to_path_buf()),
        "exe" => Outcome::Program(path.to_path_buf()),
        "msi" => Outcome::Installer(path.to_path_buf()),
        _ => Outcome::Files,
    }
}

/// What starts the game extracted into `dir`. Blocks.
pub fn outcome_of_folder(dir: &Path) -> Outcome {
    let mut found = Vec::new();
    programs(dir, 0, &mut found);
    let is_game = |path: &Path| !has_word(path, &NOT_THE_GAME);
    // The closest to the top: the others are tools of the game.
    let closest = |paths: Vec<(usize, PathBuf)>| -> Vec<PathBuf> {
        let top = paths.iter().map(|(depth, _)| *depth).min();
        (paths.into_iter())
            .filter(|(depth, _)| Some(*depth) == top)
            .map(|(_, path)| path)
            .collect()
    };
    let (games, others): (Vec<_>, Vec<_>) =
        (found.into_iter()).partition(|(_, path)| extension(path) == "exe" && is_game(path));
    let mut games = without_32_bit_twins(closest(games));
    if games.len() > 1 {
        games.sort();
        return Outcome::Choice(games);
    }
    if let Some(game) = games.pop() {
        return outcome_of_file(&game);
    }
    let installers = (others.into_iter())
        .filter(|(_, path)| extension(path) == "msi" || has_word(path, &INSTALLERS))
        .filter(|(_, path)| !has_word(path, &["unins", "redist", "directx", "dxsetup"]));
    match closest(installers.collect()).into_iter().min() {
        Some(installer) => Outcome::Installer(installer),
        None => Outcome::Files,
    }
}

fn programs(dir: &Path, depth: usize, found: &mut Vec<(usize, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && depth < MAX_DEPTH => programs(&path, depth + 1, found),
            Ok(kind) if kind.is_file() && matches!(extension(&path).as_str(), "exe" | "msi") => {
                found.push((depth, path));
            }
            _ => {}
        }
    }
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn has_word(path: &Path, words: &[&str]) -> bool {
    let stem = stem(path);
    words.iter().any(|word| stem.contains(word))
}

/// Ren'Py and others ship `game.exe` beside `game-32.exe`, for computers nobody has any more.
fn without_32_bit_twins(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let names: Vec<String> = paths.iter().map(|path| stem(path)).collect();
    let has_twin = |path: &PathBuf| {
        let own = stem(path);
        ["-32", "_32", "32", "-x86", "_x86"]
            .iter()
            .filter_map(|mark| own.strip_suffix(mark))
            .any(|name| {
                let twins = ["", "64", "-64", "_64"].map(|mark| format!("{name}{mark}"));
                twins.iter().any(|twin| names.contains(twin))
            })
    };
    let kept: Vec<PathBuf> = paths.iter().filter(|p| !has_twin(p)).cloned().collect();
    if kept.is_empty() { paths } else { kept }
}

/// By its name, or by what the tool that made it wrote inside.
fn is_installer(path: &Path) -> bool {
    if has_word(path, &INSTALLERS) {
        return true;
    }
    let mut start = Vec::new();
    let read = File::open(path).and_then(|file| file.take(SNIFFED).read_to_end(&mut start));
    read.is_ok()
        && INSTALLER_MARKS
            .iter()
            .any(|mark| start.windows(mark.len()).any(|bytes| bytes == *mark))
}

#[cfg(test)]
mod tests {
    use tokio::sync::watch;
    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("uroboros-{name}-{}", std::process::id()));
            fs::remove_dir_all(&dir).ok();
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// A folder with these files, each as long as its name.
        fn with(name: &str, files: &[&str]) -> Self {
            let scratch = Self::new(name);
            for file in files {
                let path = scratch.0.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, file).unwrap();
            }
            scratch
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, content) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn extracts_a_zip_and_counts_its_bytes() {
        let dir = Scratch::new("zip");
        let archive = dir.0.join("game.zip");
        zip_of(
            &archive,
            &[
                ("Game/game.exe", b"program"),
                ("Game/データ/静寂.txt", b"text"),
                ("../evil.exe", b"out"),
            ],
        );
        let (_keep, stop) = watch::channel(false);
        let progress = Progress::default();
        let into = dir.0.join("out").join("game");
        extract(&archive, &into, &progress, &stop).unwrap();
        assert_eq!(fs::read(into.join("Game/game.exe")).unwrap(), b"program");
        assert_eq!(
            fs::read(into.join("Game/データ/静寂.txt")).unwrap(),
            b"text"
        );
        assert!(!dir.0.join("out/evil.exe").exists());
        assert_eq!((progress.done(), progress.total()), (11, Some(14)));
        assert_eq!(
            outcome_of_folder(&into),
            Outcome::Program(into.join("Game").join("game.exe"))
        );
    }

    #[test]
    fn stops_and_refuses_what_is_no_archive() {
        let dir = Scratch::new("nozip");
        let archive = dir.0.join("game.zip");
        zip_of(&archive, &[("game.exe", b"program")]);
        let (_keep, stop) = watch::channel(true);
        let result = extract(&archive, &dir.0.join("a"), &Progress::default(), &stop);
        assert!(matches!(result, Err(UnpackError::Stopped)), "{result:?}");

        let (_keep, stop) = watch::channel(false);
        fs::write(&archive, b"not a zip").unwrap();
        let result = extract(&archive, &dir.0.join("b"), &Progress::default(), &stop);
        assert!(matches!(result, Err(UnpackError::Damaged(_))), "{result:?}");
        let other = dir.0.join("game.7z");
        fs::write(&other, b"not a 7z").unwrap();
        let result = extract(&other, &dir.0.join("c"), &Progress::default(), &stop);
        assert!(
            matches!(result, Err(UnpackError::Unsupported)),
            "{result:?}"
        );
    }

    #[test]
    fn reads_names_from_japan() {
        let (raw, _, _) = encoding_rs::SHIFT_JIS.encode("データ/静寂.txt");
        assert_eq!(decode_name(&raw), "データ/静寂.txt");
        assert_eq!(decode_name("日本.txt".as_bytes()), "日本.txt");
    }

    #[test]
    fn keeps_every_file_inside_the_folder() {
        assert_eq!(safe_path("a/b.txt"), Some(PathBuf::from("a").join("b.txt")));
        assert_eq!(
            safe_path("/a\\what?.txt"),
            Some(PathBuf::from("a").join("what_.txt"))
        );
        for name in ["../a", "a/../../b", "C:/Windows/a", "a.txt:stream", "/"] {
            assert_eq!(safe_path(name), None, "{name}");
        }
    }

    #[test]
    fn finds_the_program_of_the_game() {
        let dir = Scratch::with(
            "renpy",
            &[
                "Yumi/Yumi.exe",
                "Yumi/Yumi-32.exe",
                "Yumi/config.exe",
                "Yumi/lib/windows/python.exe",
                "Yumi/lib/tool.exe",
            ],
        );
        assert_eq!(
            outcome_of_folder(&dir.0),
            Outcome::Program(dir.0.join("Yumi").join("Yumi.exe"))
        );
    }

    #[test]
    fn asks_when_more_than_one_may_be_the_game() {
        let dir = Scratch::with("choice", &["one.exe", "two.exe"]);
        assert_eq!(
            outcome_of_folder(&dir.0),
            Outcome::Choice(vec![dir.0.join("one.exe"), dir.0.join("two.exe")])
        );
    }

    #[test]
    fn tells_installers_and_plain_files() {
        let dir = Scratch::with("setup", &["Disc/Setup.exe", "Disc/redist/vcredist.exe"]);
        let setup = dir.0.join("Disc").join("Setup.exe");
        assert_eq!(outcome_of_folder(&dir.0), Outcome::Installer(setup));

        let dir = Scratch::with("music", &["01.flac", "cover.png"]);
        assert_eq!(outcome_of_folder(&dir.0), Outcome::Files);

        let dir = Scratch::new("inno");
        let program = dir.0.join("Yumi_full.exe");
        fs::write(&program, b"MZ...Inno Setup Setup Data (6.0)").unwrap();
        assert_eq!(
            outcome_of_file(&program),
            Outcome::Installer(program.clone())
        );
        fs::write(&program, b"MZ...").unwrap();
        assert_eq!(outcome_of_file(&program), Outcome::Program(program));
    }
}
