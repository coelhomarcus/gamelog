//! Local settings. The keys and accounts of the integrations are kept in Windows Credential
//! Manager, not in the file.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Deserializer, Serialize};
use uroboros_backend::config::ProviderSettings;

const APP_DIR: &str = "Uroboros";
/// The folder of the app when it was called GameLog, taken over the first time it opens.
const LEGACY_DIR: &str = "GameLog";
const CONFIG_DIR_VAR: &str = "UROBOROS_CONFIG_DIR";
/// Where tests keep the settings of the integrations, in the folder they chose.
const PROVIDERS_FILE: &str = "providers.json";
/// The most a Windows credential holds.
const MAX_CREDENTIAL_BYTES: usize = 2560;

/// How every screen shows its games.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    #[default]
    Grid,
    List,
}

/// The colours of the app. Each is a palette of `theme.rs`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scheme {
    #[default]
    Carbon,
    Purple,
}

impl Scheme {
    pub const ALL: [Self; 2] = [Self::Carbon, Self::Purple];
}

/// A program that opens the games of a system, set once for all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Emulator {
    pub program: PathBuf,
    /// The folder of the BIOS the user chose. `None`: the one its own settings name.
    pub bios: Option<PathBuf>,
}

/// A folder of ROMs the user imported, read again from time to time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RomFolder {
    pub path: PathBuf,
    /// The code of the system of its games.
    pub system: String,
    /// The files the user left out when importing it (`roms::key`), never added by themselves.
    pub ignored: BTreeSet<String>,
    /// Its folders are read too, as when each game has its own.
    #[serde(default = "yes")]
    pub subfolders: bool,
    /// When it was last read.
    pub scanned_at: Option<chrono::DateTime<chrono::Utc>>,
}

fn yes() -> bool {
    true
}

/// How this computer opens one game, as the user set it. Paths of this computer, so they stay out
/// of the server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Launch {
    /// A program, a shortcut, or the file an emulator reads. `None`: Steam starts it.
    pub path: Option<PathBuf>,
    /// Given to the program. An emulator is given only what opens the game.
    pub arguments: String,
    /// Where it starts. `None`: the folder of the program.
    pub folder: Option<PathBuf>,
    /// Windows asks before it starts, every time.
    pub as_admin: bool,
    /// Uroboros leaves the screen to the game.
    pub minimize: bool,
    /// What the shortcut on the desktop shows. `None`: the first icon of SteamGridDB, or the cover.
    pub icon: Option<IconSource>,
}

impl Launch {
    /// Says nothing Steam would not do by itself.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconSource {
    /// An image, an icon or a program of this computer.
    File(PathBuf),
    /// An image on SteamGridDB.
    Url(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub layout: Layout,
    pub theme: Scheme,
    /// Only the logo in the title bar, without the name of the app.
    pub hide_app_name: bool,
    /// Tabs the user turned off, of those that can be: the store and the library. Their pages are not
    /// opened, and the diary takes their place.
    pub tabs_off: Vec<crate::nav::Tab>,
    /// Where the window of the friends was left: its corner, width and height.
    pub friends_window: Option<[f32; 4]>,
    /// Do not look for new versions of the app.
    pub manual_updates: bool,
    /// Show covers their source flagged as sexual or violent.
    pub show_explicit_covers: bool,
    /// Closing the window quits instead of leaving the app in the notification area.
    pub quit_on_close: bool,
    /// How each game opens here, by its id.
    #[serde(deserialize_with = "launches")]
    pub launches: BTreeMap<i64, Launch>,
    /// By the code of the system.
    pub emulators: BTreeMap<String, Emulator>,
    /// Where downloaded games go, each in its own folder. `None`: "Games", in the user's folder.
    pub downloads_dir: Option<PathBuf>,
    /// Where the DLC and patches of JAST Store go, apart from the games. `None`: "DLC", in the folder
    /// of the games.
    pub additions_dir: Option<PathBuf>,
    /// Keep the archive of a game after opening it, which takes its space twice.
    pub keep_archives: bool,
    /// Folders of ROMs read again from time to time, whose new games enter the library by themselves.
    pub rom_folders: Vec<RomFolder>,
    /// Who uses the app. One for now: see [`crate::profile`].
    pub profiles: Vec<crate::profile::Profile>,
    /// Games the user took out of the library list. Only the list: they still start, are measured
    /// and stay in their accounts, unlike a game hidden from an account.
    pub hidden_from_library: Vec<crate::nav::Owned>,
}

impl Config {
    /// A missing or damaged file falls back to the defaults, which open the setup screen.
    pub fn load() -> Self {
        config_dir()
            .and_then(|dir| Ok(fs::read_to_string(dir.join("config.json"))?))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let dir = config_dir()?;
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("config.json"), serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

/// A launch was once only its path; those files still read.
fn launches<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<i64, Launch>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Path(PathBuf),
        Launch(Launch),
    }
    let stored = BTreeMap::<i64, Stored>::deserialize(deserializer)?;
    Ok(stored
        .into_iter()
        .map(|(id, stored)| {
            let launch = match stored {
                Stored::Path(path) => Launch {
                    path: Some(path),
                    ..Launch::default()
                },
                Stored::Launch(launch) => launch,
            };
            (id, launch)
        })
        .collect())
}

/// The keys and accounts of the integrations. Missing or unreadable, every one is off.
pub fn load_providers() -> ProviderSettings {
    let stored = if is_overridden() {
        config_dir()
            .and_then(|dir| Ok(fs::read(dir.join(PROVIDERS_FILE))?))
            .ok()
    } else {
        credential().ok().and_then(|entry| entry.get_secret().ok())
    };
    stored
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_providers(settings: &ProviderSettings) -> Result<()> {
    let bytes = serde_json::to_vec(settings)?;
    if is_overridden() {
        let dir = config_dir()?;
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(PROVIDERS_FILE), bytes)?;
        return Ok(());
    }
    if bytes.len() > MAX_CREDENTIAL_BYTES {
        bail!("the settings of the integrations are too long to keep in Credential Manager");
    }
    credential()?
        .set_secret(&bytes)
        .context("cannot write to Windows Credential Manager")
}

/// The catalogue: games, playthroughs, accounts and sessions.
pub fn database_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(DATABASE))
}

/// The copies of the catalogue the app makes by itself.
pub fn backup_dir() -> Result<PathBuf> {
    Ok(config_dir()?.join("backups"))
}

pub fn image_cache_dir() -> Option<PathBuf> {
    let base = match env::var_os(CONFIG_DIR_VAR) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(env::var_os("LOCALAPPDATA")?).join(APP_DIR),
    };
    Some(base.join("images"))
}

/// The icons of the shortcuts on the desktop. Out of the image cache, which is trimmed.
pub fn icon_dir() -> Option<PathBuf> {
    Some(image_cache_dir()?.parent()?.join("icons"))
}

fn credential() -> Result<keyring::Entry> {
    Ok(keyring::Entry::new(APP_DIR, "providers")?)
}

/// Tests point the app at a scratch directory and must not touch the real credentials or the
/// Windows startup entry.
pub fn is_overridden() -> bool {
    env::var_os(CONFIG_DIR_VAR).is_some()
}

/// Where the app keeps its own files, beside the config.
pub fn data_dir() -> Option<PathBuf> {
    config_dir().ok()
}

/// Brings over what the app kept as GameLog: how each game opens, the emulators, the sessions not
/// recorded yet and the queue of downloads, beside the covers and icons. Only while the new folders
/// do not exist, so it happens once; whatever cannot be moved stays, and the app starts without it.
pub fn adopt_legacy_folders() {
    if is_overridden() {
        return;
    }
    for var in ["APPDATA", "LOCALAPPDATA"] {
        let Some(base) = env::var_os(var).map(PathBuf::from) else {
            continue;
        };
        let (old, new) = (base.join(LEGACY_DIR), base.join(APP_DIR));
        if old.is_dir() && !new.exists() {
            fs::rename(&old, &new).ok();
        }
    }
}

/// Brings what the app kept in `%APPDATA%` beside its images in `%LOCALAPPDATA%`, so that all of
/// it is in one folder. Once, while that folder has no catalogue. The catalogue goes first: when it
/// cannot, as when an older Uroboros still has it open, nothing moves and the app reads it where it
/// is. What a file of the config says about the old folder, such as the picture of the profile,
/// follows it.
pub fn adopt_roaming_folder() {
    if is_overridden() {
        return;
    }
    let (Some(roaming), Some(local)) = (env::var_os("APPDATA"), env::var_os("LOCALAPPDATA")) else {
        return;
    };
    let (old, new) = (
        PathBuf::from(roaming).join(APP_DIR),
        PathBuf::from(local).join(APP_DIR),
    );
    if !old.is_dir() || new.join(DATABASE).exists() || fs::create_dir_all(&new).is_err() {
        return;
    }
    if let Err(error) = move_into(&old, &new) {
        eprintln!("cannot bring the folder of the app over: {error:#}");
    }
}

const DATABASE: &str = "uroboros.db";

fn move_into(old: &Path, new: &Path) -> Result<()> {
    // SQLite keeps what is not in the file yet beside it: the three go together or none does.
    let database = [DATABASE, "uroboros.db-wal", "uroboros.db-shm"];
    let mut moved = Vec::new();
    for name in database {
        if !old.join(name).exists() {
            continue;
        }
        if let Err(error) = fs::rename(old.join(name), new.join(name)) {
            for name in moved {
                fs::rename(new.join(name), old.join(name)).ok();
            }
            return Err(error).context("the catalogue is in use");
        }
        moved.push(name);
    }
    for entry in fs::read_dir(old)?.flatten() {
        let target = new.join(entry.file_name());
        if !target.exists() {
            fs::rename(entry.path(), &target).ok();
        }
    }
    let config = new.join("config.json");
    if let Ok(text) = fs::read_to_string(&config) {
        let quoted = |path: &Path| serde_json::to_string(&path.display().to_string());
        if let (Ok(from), Ok(to)) = (quoted(old), quoted(new)) {
            let (from, to) = (from.trim_matches('"'), to.trim_matches('"'));
            if text.contains(from) {
                fs::write(&config, text.replace(from, to))?;
            }
        }
    }
    // Only goes when everything left it.
    fs::remove_dir(old).ok();
    Ok(())
}

fn config_dir() -> Result<PathBuf> {
    if let Some(dir) = env::var_os(CONFIG_DIR_VAR) {
        return Ok(dir.into());
    }
    let local = env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
    let local = PathBuf::from(local).join(APP_DIR);
    // Until the catalogue could be brought over, it is read where it was.
    let roaming = env::var_os("APPDATA").map(|base| PathBuf::from(base).join(APP_DIR));
    match roaming {
        Some(roaming) if roaming.join(DATABASE).exists() && !local.join(DATABASE).exists() => {
            Ok(roaming)
        }
        _ => Ok(local),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::Owned;

    #[test]
    fn keeps_the_games_hidden_from_the_library_by_what_they_are() {
        let config = Config {
            hidden_from_library: vec![Owned::Game(3), Owned::Steam(440), Owned::Jast(79)],
            ..Config::default()
        };
        let text = serde_json::to_value(&config).unwrap();
        assert_eq!(
            text["hidden_from_library"],
            serde_json::json!([{ "game": 3 }, { "steam": 440 }, { "jast": 79 }])
        );
        let back: Config = serde_json::from_value(text).unwrap();
        assert_eq!(back.hidden_from_library, config.hidden_from_library);
        // A config of an older version has none.
        let old: Config = serde_json::from_str(r#"{ "quit_on_close": true }"#).unwrap();
        assert!(old.hidden_from_library.is_empty());
    }

    #[test]
    fn the_folder_comes_over_whole_and_the_config_follows_it() {
        let root = env::temp_dir().join(format!("uroboros-move-{}", std::process::id()));
        let (old, new) = (root.join("Roaming"), root.join("Local"));
        fs::create_dir_all(old.join("backups")).unwrap();
        fs::create_dir_all(new.join("images")).unwrap();
        fs::write(old.join(DATABASE), "db").unwrap();
        fs::write(old.join("uroboros.db-wal"), "wal").unwrap();
        let picture = old.join("profile").join("me.png");
        let config = serde_json::json!({ "picture": picture }).to_string();
        fs::write(old.join("config.json"), config).unwrap();
        move_into(&old, &new).unwrap();
        assert!(!old.exists());
        assert_eq!(
            fs::read_to_string(new.join("uroboros.db-wal")).unwrap(),
            "wal"
        );
        assert!(new.join("backups").is_dir() && new.join("images").is_dir());
        let config: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(new.join("config.json")).unwrap()).unwrap();
        assert_eq!(
            config["picture"].as_str(),
            Some(new.join("profile").join("me.png").to_str().unwrap())
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn reads_launches_saved_as_paths_and_as_settings() {
        let config: Config = serde_json::from_str(
            r#"{ "launches": {
                "7": "C:\\Jogos\\GTA\\gta.exe",
                "8": { "path": "D:\\Roms\\okami.iso", "arguments": "-fullscreen", "minimize": true },
                "9": { "icon": { "url": "https://cdn.example/icon.png" } }
            } }"#,
        )
        .unwrap();
        assert_eq!(
            config.launches[&7].path.as_deref(),
            Some(std::path::Path::new(r"C:\Jogos\GTA\gta.exe"))
        );
        assert_eq!(config.launches[&8].arguments, "-fullscreen");
        assert!(config.launches[&8].minimize && !config.launches[&8].as_admin);
        assert_eq!(config.launches[&9].path, None);
        assert_eq!(
            config.launches[&9].icon,
            Some(IconSource::Url("https://cdn.example/icon.png".into()))
        );
        // What is saved now reads back the same.
        let again: Config = serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(again.launches, config.launches);
    }
}
