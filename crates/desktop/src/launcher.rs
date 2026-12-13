//! The Steam games installed on this computer, and the way to start them.
//!
//! Steam keeps a manifest (`appmanifest_<id>.acf`) for each game in each of its libraries, and
//! lists the libraries in `libraryfolders.vdf`. Reading them takes no request to anyone. Starting
//! or installing a game goes through a `steam://` address, so Steam's own client does the work:
//! it updates the game first, asks where to install it, and so on.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use windows_registry::CURRENT_USER;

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
}

pub type InstalledGames = HashMap<i64, Installed>;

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
        if is_manifest && let Some(game) = fs::read_to_string(&path).ok().and_then(|t| manifest(&t))
        {
            games.push(game);
        }
    }
    Ok(games)
}

fn manifest(text: &str) -> Option<Installed> {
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

    use super::{libraries, manifest, manifests, values};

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
        let game = manifest(MANIFEST).unwrap();
        assert_eq!(game.app_id, 12210);
        assert_eq!(game.name, "Grand Theft Auto IV: The Complete Edition");
        assert_eq!(game.size, 23_972_777_816);
        assert!(!game.is_pending);
        assert_eq!(game.last_played.unwrap().timestamp(), 1_796_674_244);
    }

    #[test]
    fn a_game_with_an_update_to_do_is_pending() {
        let updating = MANIFEST.replace(r#""StateFlags"		"4""#, r#""StateFlags"		"6""#);
        assert!(manifest(&updating).unwrap().is_pending);
        let never_played = MANIFEST.replace("1796674244", "0");
        assert_eq!(manifest(&never_played).unwrap().last_played, None);
    }

    #[test]
    fn a_cut_manifest_is_no_game() {
        assert_eq!(manifest(r#""AppState" { "appid" "12210""#), None);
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
        let root = std::env::temp_dir().join(format!("gamelog-steam-{}", std::process::id()));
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
