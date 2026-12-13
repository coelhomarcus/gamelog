//! Local settings. The API token is kept in Windows Credential Manager, not in the file.

use std::{collections::BTreeMap, env, fs, path::PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const APP_DIR: &str = "GameLog";
const CONFIG_DIR_VAR: &str = "GAMELOG_CONFIG_DIR";
const TOKEN_VAR: &str = "GAMELOG_API_TOKEN";

/// How every screen shows its games.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    #[default]
    Grid,
    List,
}

/// A program that opens the games of a system, set once for all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Emulator {
    pub program: PathBuf,
    /// What it is given. `{rom}` stands for the file of the game; without it, the file goes last.
    pub arguments: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub server_url: String,
    pub layout: Layout,
    /// The bar of friends is closed.
    pub friends_collapsed: bool,
    /// Show covers their source flagged as sexual or violent.
    pub show_explicit_covers: bool,
    /// Closing the window quits instead of leaving the app in the notification area.
    pub quit_on_close: bool,
    /// How each game Steam does not start opens here, by its id: a program, a shortcut, or the file
    /// an emulator reads. Paths of this computer, so they stay out of the server.
    pub launches: BTreeMap<i64, PathBuf>,
    /// By the code of the system.
    pub emulators: BTreeMap<String, Emulator>,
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

pub fn load_token() -> Option<String> {
    if is_overridden() {
        return env::var(TOKEN_VAR).ok();
    }
    credential().ok()?.get_password().ok()
}

pub fn save_token(token: &str) -> Result<()> {
    if is_overridden() {
        return Ok(());
    }
    credential()?
        .set_password(token)
        .context("cannot write to Windows Credential Manager")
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
    Ok(keyring::Entry::new(APP_DIR, "api-token")?)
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

fn config_dir() -> Result<PathBuf> {
    if let Some(dir) = env::var_os(CONFIG_DIR_VAR) {
        return Ok(dir.into());
    }
    let base = env::var_os("APPDATA").context("APPDATA is not set")?;
    Ok(PathBuf::from(base).join(APP_DIR))
}
