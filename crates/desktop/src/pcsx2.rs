//! What the app knows of PCSX2 on this computer, as Hydra Launcher finds it: where its program is,
//! its version, the BIOS it boots with and the folders of games it already searches. Nothing here
//! changes PCSX2: its settings are read, never written, and no BIOS is ever brought or copied.

use std::{
    fs,
    io::Read as _,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

/// What its program is called, in the order looked for: the build of 2.x, the build for AVX2
/// processors, and the name of older versions.
pub const PROGRAMS: [&str; 3] = ["pcsx2-qt.exe", "pcsx2-qtx64-avx2.exe", "pcsx2.exe"];

/// The files of games it reads.
pub const ROM_FILES: [&str; 11] = [
    "iso", "chd", "cso", "zso", "gz", "nrg", "cue", "bin", "mds", "mdf", "m3u",
];

/// What it is given to open a game: without a window of its own, in full screen, and closing with
/// the game, so that the session ends with it. All after `--` is the name of the file.
pub const ARGUMENTS: &str = "-batch -fullscreen -- {rom}";

/// How long its version may take to answer.
const VERSION_WAIT: Duration = Duration::from_secs(5);

/// Looks for the program where installers and people put it: the folders of programs, then the
/// usual folders of portable copies, then the root of each disk. One level of folders deep.
pub fn detect() -> Option<PathBuf> {
    let installed = installed_roots().into_iter().find_map(|dir| in_dir(&dir));
    installed
        .or_else(|| portable_roots().iter().find_map(|dir| in_subfolders(dir)))
        .or_else(|| drive_roots().iter().find_map(|dir| in_subfolders(dir)))
}

/// The program in `dir` or in a folder of its name (`dir\pcsx2\pcsx2-qt.exe`).
fn in_dir(dir: &Path) -> Option<PathBuf> {
    PROGRAMS.iter().find_map(|name| {
        [dir.join(name), dir.join("pcsx2").join(name)]
            .into_iter()
            .find(|path| path.is_file())
    })
}

/// The program in any folder right under `dir`, as a portable copy is unpacked.
fn in_subfolders(dir: &Path) -> Option<PathBuf> {
    let mut folders: Vec<PathBuf> = (fs::read_dir(dir).ok()?.flatten())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    folders.iter().find_map(|folder| {
        (PROGRAMS.iter())
            .map(|name| folder.join(name))
            .find(|path| path.is_file())
    })
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn installed_roots() -> Vec<PathBuf> {
    let roots = [
        env_dir("ProgramFiles").unwrap_or_else(|| PathBuf::from(r"C:\Program Files")),
        env_dir("ProgramFiles(x86)").unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)")),
        env_dir("LOCALAPPDATA").unwrap_or_default(),
    ];
    (roots.into_iter())
        .filter(|root| !root.as_os_str().is_empty())
        .flat_map(|root| [root.join("Programs"), root])
        .collect()
}

fn portable_roots() -> Vec<PathBuf> {
    let home = env_dir("USERPROFILE").unwrap_or_default();
    vec![
        home.join("Downloads"),
        crate::shortcut::desktop().unwrap_or_else(|| home.join("Desktop")),
        home.join("Emulators"),
        PathBuf::from(r"D:\Emulators"),
        PathBuf::from(r"C:\Emulators"),
        home.join("emudeck")
            .join("EmulationStation-DE")
            .join("Emulators"),
    ]
}

/// Every disk, the one of Windows first.
fn drive_roots() -> Vec<PathBuf> {
    let system = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".into())
        .to_uppercase();
    let others = ('C'..='Z').map(|letter| format!("{letter}:"));
    std::iter::once(system.clone())
        .chain(others.filter(|drive| *drive != system))
        .map(|drive| PathBuf::from(format!("{drive}\\")))
        .filter(|root| root.is_dir())
        .collect()
}

/// Whether `program` is PCSX2, by its name.
pub fn is_program(program: &Path) -> bool {
    let name = (program.file_name())
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    PROGRAMS.contains(&name.as_str()) || (name.starts_with("pcsx2-qt") && name.ends_with(".exe"))
}

/// The version `program` says it is, asked with `-version`. Nothing when it does not answer in a
/// few seconds.
pub fn version(program: &Path) -> Option<String> {
    let mut command = Command::new(program);
    command
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(mut out) = stdout {
            out.read_to_end(&mut text).ok();
        }
        text.push(b'\n');
        if let Some(mut err) = stderr {
            err.read_to_end(&mut text).ok();
        }
        sender
            .send(String::from_utf8_lossy(&text).into_owned())
            .ok();
    });
    let output = receiver.recv_timeout(VERSION_WAIT).ok();
    if output.is_none() {
        child.kill().ok();
    }
    child.wait().ok();
    find_version(&output?)
}

/// The first version in `text`: a number, a dot, a number, and what follows of letters, numbers,
/// dots and dashes.
fn find_version(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let digits_from = |mut at: usize| {
        while at < bytes.len() && bytes[at].is_ascii_digit() {
            at += 1;
        }
        at
    };
    let mut at = 0;
    while at < bytes.len() {
        if !bytes[at].is_ascii_digit() {
            at += 1;
            continue;
        }
        let major = digits_from(at);
        if bytes.get(major) == Some(&b'.') {
            let minor = digits_from(major + 1);
            if minor > major + 1 {
                let mut end = minor;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'.' | b'-'))
                {
                    end += 1;
                }
                return Some(text[at..end].to_owned());
            }
        }
        at = major;
    }
    None
}

/// Where its settings may be: in Documents, in the local data of the user, and beside the program,
/// where a portable copy keeps them.
pub fn settings_files(program: Option<&Path>) -> Vec<PathBuf> {
    let file = |root: PathBuf| root.join("PCSX2").join("inis").join("PCSX2.ini");
    let mut files: Vec<PathBuf> = documents().into_iter().map(file).collect();
    files.extend(env_dir("LOCALAPPDATA").map(file));
    files.extend(
        program
            .and_then(Path::parent)
            .map(|dir| dir.join("inis").join("PCSX2.ini")),
    );
    files.dedup();
    files
}

/// The Documents of the user, wherever Windows keeps them, as when OneDrive holds them, and the
/// folder of that name in the user's folder.
fn documents() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = known_documents().into_iter().collect();
    if let Some(home) = env_dir("USERPROFILE") {
        let plain = home.join("Documents");
        if !found.contains(&plain) {
            found.push(plain);
        }
    }
    found
}

fn known_documents() -> Option<PathBuf> {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    };
    // SAFETY: the path Windows returns is freed once copied.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let documents = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.0 as *const _));
        documents
    }
}

/// The value of `key` in `[section]` of an ini, both in any case.
fn ini_value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = name.eq_ignore_ascii_case(section);
            continue;
        }
        let Some((name, value)) = line.split_once('=').filter(|_| inside) else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case(key) {
            return Some(value.trim()).filter(|value| !value.is_empty());
        }
    }
    None
}

/// Every value of `key` in `[section]`, each once.
fn ini_values<'a>(text: &'a str, section: &str, key: &str) -> Vec<&'a str> {
    let mut values: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = name.eq_ignore_ascii_case(section);
            continue;
        }
        if let Some((name, value)) = line.split_once('=').filter(|_| inside) {
            let value = value.trim();
            if name.trim().eq_ignore_ascii_case(key)
                && !value.is_empty()
                && !values.contains(&value)
            {
                values.push(value);
            }
        }
    }
    values
}

/// A folder of its settings: relative ones are in the folder of its data, the one above `inis`.
fn resolve(value: &str, data: &Path) -> PathBuf {
    let path = Path::new(value);
    let path = match path.is_absolute() {
        true => path.to_path_buf(),
        false => data.join(path),
    };
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other),
        }
    }
    clean
}

fn data_dir(settings: &Path) -> PathBuf {
    (settings.parent().and_then(Path::parent))
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// The folders the BIOS may be in, the one the user chose first: then the folder its settings
/// name, then the `bios` beside each place of its settings.
pub fn bios_dirs(program: Option<&Path>, chosen: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = chosen.map(Path::to_path_buf).into_iter().collect();
    let files = settings_files(program);
    for file in files.iter().rev() {
        let Ok(text) = fs::read_to_string(file) else {
            continue;
        };
        if let Some(value) = ini_value(&text, "Folders", "Bios") {
            dirs.push(resolve(value, &data_dir(file)));
        }
    }
    dirs.extend(files.iter().map(|file| data_dir(file).join("bios")));
    let mut unique: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        if !unique.contains(&dir) && dir.is_dir() {
            unique.push(dir);
        }
    }
    unique
}

/// The first folder of [`bios_dirs`] with a BIOS in it.
pub fn bios_dir(program: Option<&Path>, chosen: Option<&Path>) -> Option<PathBuf> {
    (bios_dirs(program, chosen).into_iter()).find(|dir| has_bios(dir))
}

/// A file of the size of a BIOS of the PS2 with its marks in its start.
pub fn has_bios(dir: &Path) -> bool {
    const SIZES: std::ops::RangeInclusive<u64> = (4 << 20)..=(8 << 20);
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        let fits =
            fs::metadata(&path).is_ok_and(|meta| meta.is_file() && SIZES.contains(&meta.len()));
        fits && fs::File::open(&path).is_ok_and(|file| {
            let mut head = Vec::new();
            file.take(0x80000).read_to_end(&mut head).is_ok() && looks_like_bios(&head)
        })
    })
}

fn looks_like_bios(head: &[u8]) -> bool {
    let has = |mark: &[u8]| head.windows(mark.len()).any(|part| part == mark);
    has(b"RESET") && has(b"ROMVER")
}

/// The folders of games PCSX2 already searches with their subfolders (`[GameList]`), in the first
/// place of its settings that exists.
pub fn game_folders(program: Option<&Path>) -> Vec<PathBuf> {
    (settings_files(program).iter())
        .find_map(|file| fs::read_to_string(file).ok())
        .map(|text| {
            (ini_values(&text, "GameList", "RecursivePaths").into_iter())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default()
}

/// The file it is given for `rom`: an image of Alcohol is opened by its data, beside it.
pub fn boot_file(rom: &Path) -> PathBuf {
    let is_mds = (rom.extension()).is_some_and(|ext| ext.eq_ignore_ascii_case("mds"));
    if is_mds {
        for ext in ["mdf", "MDF"] {
            let data = rom.with_extension(ext);
            if data.is_file() {
                return data;
            }
        }
    }
    rom.to_path_buf()
}

/// How many files of games `folder` has and their size, in its subfolders too when `deep`.
pub fn count_roms(folder: &Path, deep: bool) -> (usize, u64) {
    let mut found = (0, 0);
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                if deep {
                    pending.push(path);
                }
            } else if is_rom(&path) {
                found.0 += 1;
                found.1 += meta.len();
            }
        }
    }
    found
}

pub fn is_rom(path: &Path) -> bool {
    (path.extension()).is_some_and(|ext| {
        let ext = ext.to_string_lossy().to_lowercase();
        ROM_FILES.contains(&ext.as_str())
    })
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::{
        boot_file, count_roms, find_version, has_bios, ini_value, ini_values, is_program,
        looks_like_bios, resolve,
    };

    #[test]
    fn reads_the_version_it_prints() {
        assert_eq!(find_version("PCSX2 v2.9.210").as_deref(), Some("2.9.210"));
        assert_eq!(
            find_version("PCSX2 Nightly - v1.7.5900-dirty\n").as_deref(),
            Some("1.7.5900-dirty")
        );
        assert_eq!(find_version("build 42, nothing else"), None);
    }

    #[test]
    fn knows_its_program_by_name() {
        assert!(is_program(Path::new(r"C:\PCSX2\pcsx2-qt.exe")));
        assert!(is_program(Path::new(r"C:\PCSX2\PCSX2-QTX64-AVX2.EXE")));
        assert!(is_program(Path::new(r"C:\PCSX2\pcsx2.exe")));
        assert!(!is_program(Path::new(r"C:\Dolphin\Dolphin.exe")));
    }

    #[test]
    fn reads_its_settings() {
        let ini = "[UI]\nBios = no\n[Folders]\r\nbios = ..\\shared\\bios \r\n\n[GameList]\n\
                   RecursivePaths = D:\\PS2\nRecursivePaths = E:\\Jogos\nRecursivePaths = D:\\PS2\n";
        assert_eq!(ini_value(ini, "folders", "Bios"), Some("..\\shared\\bios"));
        assert_eq!(
            ini_values(ini, "GameList", "RecursivePaths"),
            [r"D:\PS2", r"E:\Jogos"]
        );
        assert_eq!(
            resolve("..\\shared\\bios", Path::new(r"C:\Users\a\Documents\PCSX2")),
            Path::new(r"C:\Users\a\Documents\shared\bios")
        );
        assert_eq!(
            resolve("bios", Path::new(r"C:\PCSX2")),
            Path::new(r"C:\PCSX2\bios")
        );
    }

    #[test]
    fn knows_a_bios_by_its_size_and_marks() {
        assert!(looks_like_bios(b"..RESET....ROMVER 0230EC20080220.."));
        assert!(!looks_like_bios(b"..RESET.."));
        let dir = std::env::temp_dir().join(format!("uroboros-bios-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("small.bin"), b"RESET ROMVER").unwrap();
        let without = has_bios(&dir);
        let mut bios = vec![0u8; 4 << 20];
        bios[0x100..0x105].copy_from_slice(b"RESET");
        bios[0x200..0x206].copy_from_slice(b"ROMVER");
        fs::write(dir.join("scph39001.bin"), bios).unwrap();
        let with = has_bios(&dir);
        fs::remove_dir_all(&dir).ok();
        assert!(!without && with);
    }

    #[test]
    fn finds_the_games_and_their_data() {
        let dir = std::env::temp_dir().join(format!("uroboros-ps2-{}", std::process::id()));
        fs::create_dir_all(dir.join("God of War")).unwrap();
        fs::write(dir.join("a.iso"), [0u8; 10]).unwrap();
        fs::write(dir.join("notes.txt"), "x").unwrap();
        fs::write(dir.join("God of War").join("gow.mds"), "x").unwrap();
        fs::write(dir.join("God of War").join("gow.mdf"), [0u8; 5]).unwrap();
        let shallow = count_roms(&dir, false);
        let deep = count_roms(&dir, true);
        let boot = boot_file(&dir.join("God of War").join("gow.mds"));
        fs::remove_dir_all(&dir).ok();
        assert_eq!(shallow, (1, 10));
        assert_eq!(deep, (3, 16));
        assert!(boot.ends_with("gow.mdf"));
        assert!(boot_file(Path::new(r"C:\x\a.iso")).ends_with("a.iso"));
    }
}
