//! The games this computer can start, and the way to start them.
//!
//! Steam keeps a manifest (`appmanifest_<id>.acf`) for each game in each of its libraries, and
//! lists the libraries in `libraryfolders.vdf`. Reading them takes no request to anyone. Starting
//! or installing a game goes through a `steam://` address, so Steam's own client does the work:
//! it updates the game first, asks where to install it, and so on.
//!
//! Any other game starts from what the user set for it here: a program, a shortcut, or the file of
//! a game that the emulator of its system opens.

use std::{
    collections::HashMap,
    fs, io,
    os::windows::process::CommandExt as _,
    path::{Component, Path, PathBuf, Prefix},
    process::Command,
};

use chrono::{DateTime, Utc};
use windows::Win32::Storage::FileSystem::GetLogicalDrives;
use windows_registry::CURRENT_USER;

use crate::config::Emulator;

const STEAM_KEY: &str = r"Software\Valve\Steam";
/// `StateFlags` of a game ready to play; anything else is downloading, updating or broken.
const FULLY_INSTALLED: u32 = 4;

/// A game Steam has on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub app_id: i64,
    pub name: String,
    /// Bytes.
    pub size: u64,
    /// Steam has something to do before it can be played: an update or a download.
    pub is_pending: bool,
    pub last_played: Option<DateTime<Utc>>,
    /// Where its files are, so that its processes can be told apart from any other.
    pub dir: PathBuf,
}

pub type InstalledGames = HashMap<i64, Installed>;

/// Files Windows starts by itself. Anything else is the file of a game, for an emulator.
const PROGRAMS: [&str; 6] = ["exe", "bat", "cmd", "lnk", "url", "appref-ms"];
/// Of [`PROGRAMS`], those only the shell can open: a process started for them would not be the game.
const SHORTCUTS: [&str; 3] = ["lnk", "url", "appref-ms"];

/// What Windows adds to the name of a shortcut.
const SHORTCUT_SUFFIXES: [&str; 2] = [" - Atalho", " - Shortcut"];
/// Folders inside that of a game, where its program may be.
const INNER_FOLDERS: [&str; 12] = [
    "bin", "bin32", "bin64", "binaries", "build", "game", "release", "win32", "win64", "windows",
    "x64", "x86",
];
/// Folders that hold many games, or anything at all.
const SHARED_FOLDERS: [&str; 10] = [
    "desktop",
    "documents",
    "downloads",
    "games",
    "jogos",
    "program files",
    "program files (x86)",
    "programs",
    "área de trabalho",
    "onedrive",
];

/// How a game starts on this computer.
#[derive(Debug, Clone, PartialEq)]
pub enum Start {
    Steam(Installed),
    /// A program or a shortcut the user chose.
    Program(PathBuf),
    /// A file the emulator of the game's system opens.
    Emulated {
        emulator: Emulator,
        file: PathBuf,
    },
}

pub fn is_program(path: &Path) -> bool {
    has_extension(path, &PROGRAMS)
}

pub fn is_shortcut(path: &Path) -> bool {
    has_extension(path, &SHORTCUTS)
}

/// A file Windows draws as an icon by itself: an icon, or a program with one inside.
pub fn is_icon(path: &Path) -> bool {
    has_extension(path, &["ico", "exe"])
}

/// What the file of a game says it is called, to search for it. A program is often "game.exe" or
/// "launcher.exe", and the folder it was put in has the name.
pub fn title_of(path: &Path) -> String {
    let stem = (path.file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_in_own_folder = is_program(path) && !is_shortcut(path);
    let folder = is_in_own_folder.then(|| folder_of_game(path)).flatten();
    let name = folder.as_deref().unwrap_or(&stem);
    let name = (SHORTCUT_SUFFIXES.iter())
        .find_map(|suffix| name.strip_suffix(suffix))
        .unwrap_or(name);
    // "Okami (USA) [v1.1]": the region and the version of a dump are no part of the name.
    let mut depth = 0_usize;
    let plain: String = name
        .chars()
        .filter_map(|c| match c {
            '(' | '[' => {
                depth += 1;
                None
            }
            ')' | ']' => {
                depth = depth.saturating_sub(1);
                None
            }
            _ if depth > 0 => None,
            '_' => Some(' '),
            _ => Some(c),
        })
        .collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if plain.is_empty() { stem } else { plain }
}

/// The closest folder around a program that is named after the game.
fn folder_of_game(path: &Path) -> Option<String> {
    for folder in path.ancestors().skip(1) {
        let name = folder.file_name()?.to_string_lossy().into_owned();
        let plain = name.to_lowercase();
        if SHARED_FOLDERS.contains(&plain.as_str()) {
            return None;
        }
        if !INNER_FOLDERS.contains(&plain.as_str()) {
            return Some(name);
        }
    }
    None
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|extension| {
        extensions
            .iter()
            .any(|known| known.eq_ignore_ascii_case(extension))
    })
}

/// A program to start: what it is given, where it starts, and with which rights.
#[derive(Debug, Clone, Default)]
pub struct Run {
    pub program: PathBuf,
    /// Passed as typed: the user wrote them for the program's own parser, quotes included.
    pub arguments: Option<String>,
    /// `None`: the folder of the program, where most games look for their files.
    pub folder: Option<PathBuf>,
    pub as_admin: bool,
}

/// Starts a program or an emulator, from its own folder as its shortcuts would. Answers the id of
/// the process. Blocks: run it off the main thread. Steam and shortcuts are opened by the shell.
pub fn run(run: &Run) -> io::Result<u32> {
    if !run.program.is_file() {
        return Err(missing(&run.program));
    }
    let folder = (run.folder.clone()).or_else(|| run.program.parent().map(Path::to_path_buf));
    if let Some(folder) = folder.as_ref().filter(|folder| !folder.is_dir()) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("a pasta {} não existe", folder.display()),
        ));
    }
    if run.as_admin {
        return run_as_admin(&run.program, run.arguments.as_deref(), folder.as_deref());
    }
    let mut command = Command::new(&run.program);
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    if let Some(arguments) = &run.arguments {
        command.raw_arg(arguments);
    }
    Ok(command.spawn()?.id())
}

/// What to tell of a file that is no longer where the user said.
pub fn missing(path: &Path) -> io::Error {
    let problem = format!("{} não existe mais", path.display());
    io::Error::new(io::ErrorKind::NotFound, problem)
}

/// Only the shell starts a program with more rights, after Windows asks the user.
fn run_as_admin(program: &Path, arguments: Option<&str>, folder: Option<&Path>) -> io::Result<u32> {
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            System::Threading::GetProcessId,
            UI::{
                Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
        core::{HRESULT, HSTRING, PCWSTR, w},
    };
    /// What Windows answers when the user says no.
    const CANCELLED: HRESULT = HRESULT(0x8007_04C7_u32 as i32);
    let pointer =
        |text: &Option<HSTRING>| text.as_ref().map_or(PCWSTR::null(), |t| PCWSTR(t.as_ptr()));
    let file = HSTRING::from(program.as_os_str());
    let parameters = arguments.map(HSTRING::from);
    let directory = folder.map(|folder| HSTRING::from(folder.as_os_str()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: pointer(&parameters),
        lpDirectory: pointer(&directory),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call, and the handle of the process it gives back is closed
    // once its id is read.
    unsafe {
        ShellExecuteExW(&mut info).map_err(|error| match error.code() {
            CANCELLED => io::Error::new(
                io::ErrorKind::PermissionDenied,
                "o Windows não recebeu permissão para abrir como administrador",
            ),
            _ => io::Error::other(error),
        })?;
        if info.hProcess.is_invalid() {
            return Ok(0);
        }
        let pid = GetProcessId(info.hProcess);
        let _ = CloseHandle(info.hProcess);
        Ok(pid)
    }
}

/// Opens an installer as the shell would, which asks the user for the rights its manifest wants,
/// and waits for it to close. Blocks: run it off the main thread.
pub fn install_and_wait(installer: &Path) -> io::Result<()> {
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            System::Threading::{INFINITE, WaitForSingleObject},
            UI::{
                Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
        core::{HRESULT, HSTRING, PCWSTR, w},
    };
    /// What Windows answers when the user says no.
    const CANCELLED: HRESULT = HRESULT(0x8007_04C7_u32 as i32);
    if !installer.is_file() {
        return Err(missing(installer));
    }
    let file = HSTRING::from(installer.as_os_str());
    let directory = installer
        .parent()
        .map(|folder| HSTRING::from(folder.as_os_str()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: directory
            .as_ref()
            .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call, and the handle of the process it gives back is closed
    // once the process ends.
    unsafe {
        ShellExecuteExW(&mut info).map_err(|error| match error.code() {
            CANCELLED => io::Error::new(
                io::ErrorKind::PermissionDenied,
                "o Windows não recebeu permissão para instalar",
            ),
            _ => io::Error::other(error),
        })?;
        if info.hProcess.is_invalid() {
            return Ok(());
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = CloseHandle(info.hProcess);
    }
    Ok(())
}

/// Where `path` is now: an external disk gets another letter from one day to the next, so a file that
/// is gone is looked for at the same place of the others. `path` itself when it is nowhere. Blocks.
pub fn anywhere(path: &Path) -> PathBuf {
    if path.exists() {
        return path.to_path_buf();
    }
    let mut parts = path.components();
    let is_on_a_disk = matches!(parts.next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)));
    if !is_on_a_disk {
        return path.to_path_buf();
    }
    // SAFETY: takes nothing and only reads which letters are in use.
    let in_use = unsafe { GetLogicalDrives() };
    let inner = parts.as_path();
    ('A'..='Z')
        .enumerate()
        .filter(|(at, _)| in_use & (1 << at) != 0)
        .map(|(_, letter)| PathBuf::from(format!("{letter}:")).join(inner))
        .find(|path| path.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

/// What the emulator is given to open `file`: `{rom}` is the file, `{folder}` the name of the folder
/// it is in, which is how an emulator with its games installed calls each. Without any, the file goes
/// last.
pub fn arguments(template: &str, file: &Path) -> String {
    let quoted = format!("\"{}\"", file.display());
    let folder = (file.parent().and_then(Path::file_name)).map(|name| name.to_string_lossy());
    let has_folder = template.contains("{folder}");
    let template = &template.replace("{folder}", folder.as_deref().unwrap_or_default());
    if has_folder || template.contains("{rom}") {
        // Quotes the user put around it already would be doubled.
        return template
            .replace("\"{rom}\"", &quoted)
            .replace("{rom}", &quoted);
    }
    format!("{template} {quoted}").trim().to_owned()
}

/// Reads every library of Steam. Blocks: run it off the main thread. No Steam means no games.
pub fn scan() -> InstalledGames {
    let Some(steam) = steam_dir() else {
        return InstalledGames::new();
    };
    libraries(&steam)
        .iter()
        .flat_map(|library| manifests(library).unwrap_or_default())
        .map(|game| (game.app_id, game))
        .collect()
}

pub fn play_url(app_id: i64) -> String {
    format!("steam://rungameid/{app_id}")
}

pub fn install_url(app_id: i64) -> String {
    format!("steam://install/{app_id}")
}

/// Steam asks before it removes anything.
pub fn uninstall_url(app_id: i64) -> String {
    format!("steam://uninstall/{app_id}")
}

fn steam_dir() -> Option<PathBuf> {
    let path = CURRENT_USER
        .open(STEAM_KEY)
        .and_then(|key| key.get_string("SteamPath"))
        .ok()?;
    Some(PathBuf::from(path))
}

/// The libraries `libraryfolders.vdf` lists, starting with Steam's own folder, which a fresh
/// install may leave out of the file.
fn libraries(steam: &Path) -> Vec<PathBuf> {
    let mut found = vec![steam.join("steamapps")];
    let listed = fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf"))
        .map(|text| values(&text, "path"))
        .unwrap_or_default();
    for path in listed {
        let library = PathBuf::from(path).join("steamapps");
        if !found.iter().any(|known| same_dir(known, &library)) {
            found.push(library);
        }
    }
    found
}

/// Windows paths differ in case and in the slashes Steam writes.
fn same_dir(a: &Path, b: &Path) -> bool {
    let plain = |path: &Path| path.to_string_lossy().replace('/', "\\").to_lowercase();
    plain(a) == plain(b)
}

fn manifests(library: &Path) -> io::Result<Vec<Installed>> {
    let mut games = Vec::new();
    for entry in fs::read_dir(library)? {
        let path = entry?.path();
        let is_manifest = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("appmanifest_") && name.ends_with(".acf"));
        // A manifest being written or cut short is skipped; the next scan reads it.
        if is_manifest
            && let Some(game) = fs::read_to_string(&path)
                .ok()
                .and_then(|text| manifest(&text, library))
        {
            games.push(game);
        }
    }
    Ok(games)
}

/// `library` is the `steamapps` folder the manifest is in.
fn manifest(text: &str, library: &Path) -> Option<Installed> {
    let first = |key: &str| values(text, key).into_iter().next();
    let flags: u32 = first("StateFlags")?.parse().ok()?;
    let last_played = first("LastPlayed")
        .and_then(|seconds| seconds.parse::<i64>().ok())
        .filter(|seconds| *seconds > 0)
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0));
    Some(Installed {
        app_id: first("appid")?.parse().ok()?,
        name: first("name")?,
        size: first("SizeOnDisk")
            .and_then(|size| size.parse().ok())
            .unwrap_or(0),
        is_pending: flags != FULLY_INSTALLED,
        last_played,
        dir: library.join("common").join(first("installdir")?),
    })
}

/// Every value of `key` in Valve's KeyValues text, in order. Each pair sits on a line of its own
/// as `"key"  "value"`, which is all these files need; nesting does not matter for the keys read.
fn values(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let mut strings = quoted(line.trim());
            let found = strings.next()?;
            found
                .eq_ignore_ascii_case(key)
                .then(|| strings.next())
                .flatten()
        })
        .collect()
}

/// The quoted strings of a line, with `\\` and `\"` read back.
fn quoted(line: &str) -> impl Iterator<Item = String> + '_ {
    let mut chars = line.chars();
    std::iter::from_fn(move || {
        chars.by_ref().find(|&c| c == '"')?;
        let mut text = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(text),
                '\\' => text.extend(chars.next()),
                c => text.push(c),
            }
        }
        // An unclosed string is no value.
        None
    })
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::{
        anywhere, arguments, is_program, is_shortcut, libraries, manifest, manifests, title_of,
        values,
    };

    const MANIFEST: &str = r#""AppState"
{
	"appid"		"12210"
	"universe"		"1"
	"name"		"Grand Theft Auto IV: The Complete Edition"
	"StateFlags"		"4"
	"installdir"		"Grand Theft Auto IV"
	"LastPlayed"		"1796674244"
	"SizeOnDisk"		"23972777816"
	"UserConfig"
	{
		"language"		"english"
	}
}
"#;

    #[test]
    fn reads_a_manifest() {
        let game = manifest(MANIFEST, Path::new("D:/SteamLibrary/steamapps")).unwrap();
        assert_eq!(game.app_id, 12210);
        assert_eq!(game.name, "Grand Theft Auto IV: The Complete Edition");
        assert_eq!(game.size, 23_972_777_816);
        assert!(!game.is_pending);
        assert_eq!(game.last_played.unwrap().timestamp(), 1_796_674_244);
        assert_eq!(
            game.dir,
            Path::new("D:/SteamLibrary/steamapps/common/Grand Theft Auto IV")
        );
    }

    #[test]
    fn a_game_with_an_update_to_do_is_pending() {
        let updating = MANIFEST.replace(r#""StateFlags"		"4""#, r#""StateFlags"		"6""#);
        assert!(manifest(&updating, Path::new("lib")).unwrap().is_pending);
        let never_played = MANIFEST.replace("1796674244", "0");
        assert_eq!(
            manifest(&never_played, Path::new("lib"))
                .unwrap()
                .last_played,
            None
        );
    }

    #[test]
    fn tells_programs_from_files_of_games() {
        assert!(is_program(Path::new(r"C:\Games\Max Payne\MaxPayne.EXE")));
        assert!(is_program(Path::new(r"C:\Users\me\Desktop\GTA V.lnk")));
        assert!(is_shortcut(Path::new(r"C:\Users\me\Desktop\GTA V.lnk")));
        assert!(!is_shortcut(Path::new(r"C:\Games\Max Payne\MaxPayne.exe")));
        assert!(!is_program(Path::new(r"D:\ROMs\PS2\Okami.iso")));
        assert!(!is_program(Path::new(r"D:\ROMs\no extension")));
    }

    #[test]
    fn names_a_game_after_its_folder_or_its_file() {
        let title = |path: &str| title_of(Path::new(path));
        assert_eq!(
            title(r"C:\Jogos\Hollow Knight\hollow_knight.exe"),
            "Hollow Knight"
        );
        assert_eq!(
            title(r"D:\Dark Souls III\Game\DarkSoulsIII.exe"),
            "Dark Souls III"
        );
        assert_eq!(title(r"C:\Jogos\undertale.exe"), "undertale");
        assert_eq!(title(r"D:\celeste.exe"), "celeste");
        assert_eq!(title(r"C:\Users\a\Desktop\OMORI - Atalho.lnk"), "OMORI");
        assert_eq!(title(r"D:\Roms\PS2\Okami (USA) [v1.1].iso"), "Okami");
        assert_eq!(title(r"D:\Roms\Shadow_Hearts.chd"), "Shadow Hearts");
        assert_eq!(title(r"D:\Roms\(demo).iso"), "(demo)");
    }

    #[test]
    fn gives_the_emulator_the_file_of_the_game() {
        let file = Path::new(r"D:\ROMs\PS2\Okami (USA).iso");
        let quoted = r#""D:\ROMs\PS2\Okami (USA).iso""#;
        assert_eq!(arguments("", file), quoted);
        assert_eq!(
            arguments("-fullscreen", file),
            format!("-fullscreen {quoted}")
        );
        assert_eq!(
            arguments("-batch {rom} -fullscreen", file),
            format!("-batch {quoted} -fullscreen")
        );
        assert_eq!(arguments(r#"-e "{rom}""#, file), format!("-e {quoted}"));
        let installed = Path::new(r"D:\Vita3K\ux0\app\PCSA00150\eboot.bin");
        assert_eq!(
            arguments("--installed-path {folder} --fullscreen", installed),
            "--installed-path PCSA00150 --fullscreen"
        );
    }

    #[test]
    fn a_file_is_found_under_another_letter() {
        let here = std::env::current_exe().unwrap();
        assert_eq!(anywhere(&here), here);
        let moved = here.to_string_lossy().replacen(|c: char| c != ':', "Q", 1);
        // The letter of a disk that is not there, unless this computer has it.
        if !Path::new("Q:\\").exists() {
            let found = anywhere(Path::new(&moved));
            assert!(found.is_file(), "{}", found.display());
        }
        let nowhere = Path::new(r"Q:\nenhum\jogo.iso");
        assert_eq!(anywhere(nowhere), nowhere);
        let share = Path::new(r"\\nas\jogos\jogo.iso");
        assert_eq!(anywhere(share), share);
    }

    #[test]
    fn a_cut_manifest_is_no_game() {
        assert_eq!(
            manifest(r#""AppState" { "appid" "12210""#, Path::new("lib")),
            None
        );
    }

    #[test]
    fn reads_escaped_paths() {
        let text = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}\n";
        assert_eq!(
            values(text, "path"),
            [r"C:\Program Files (x86)\Steam", r"D:\SteamLibrary"]
        );
    }

    #[test]
    fn finds_the_games_of_every_library() {
        let root = std::env::temp_dir().join(format!("uroboros-steam-{}", std::process::id()));
        let (steam, other) = (root.join("Steam"), root.join("Other"));
        for dir in [&steam, &other] {
            fs::create_dir_all(dir.join("steamapps")).unwrap();
        }
        let listed = other.display().to_string().replace('\\', "\\\\");
        let folders = format!("\"libraryfolders\"\n{{\n\"1\"\n{{\n\"path\" \"{listed}\"\n}}\n}}\n");
        fs::write(steam.join("steamapps/libraryfolders.vdf"), folders).unwrap();
        fs::write(other.join("steamapps/appmanifest_12210.acf"), MANIFEST).unwrap();
        fs::write(other.join("steamapps/notes.txt"), "not a manifest").unwrap();

        let found: Vec<_> = libraries(Path::new(&steam))
            .iter()
            .flat_map(|library| manifests(library).unwrap())
            .collect();
        fs::remove_dir_all(&root).ok();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].app_id, 12210);
    }
}
