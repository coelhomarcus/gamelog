//! Starting the app when the user signs in to Windows, through the per-user `Run` key.
//!
//! The registry is the only record of the choice: the user can also turn it off in Windows
//! settings, and the app has to show that instead of a copy of its own.

use std::env;

use anyhow::{Context, Result, bail};
use windows_registry::CURRENT_USER;

use crate::config;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows settings ("Startup apps") and Task Manager record that an entry is turned off.
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE: &str = "Uroboros";

pub fn is_enabled() -> bool {
    if config::is_overridden() {
        return false;
    }
    let registered = CURRENT_USER
        .open(RUN_KEY)
        .and_then(|key| key.get_string(VALUE))
        .is_ok_and(|command| !command.trim().is_empty());
    registered && !turned_off_in_windows()
}

pub fn set_enabled(enabled: bool) -> Result<()> {
    if config::is_overridden() {
        bail!("autostart is left alone while UROBOROS_CONFIG_DIR is set");
    }
    let key = CURRENT_USER
        .create(RUN_KEY)
        .context("cannot open the Windows startup key")?;
    if enabled {
        let exe = env::current_exe().context("cannot find the app's executable")?;
        key.set_string(VALUE, format!("\"{}\"", exe.display()))
            .context("cannot write the Windows startup key")?;
    } else if key.get_string(VALUE).is_ok() {
        key.remove_value(VALUE)
            .context("cannot write the Windows startup key")?;
    }
    // A switch turned off in Windows settings would otherwise keep winning over this one.
    if let Ok(approved) = CURRENT_USER.open(APPROVED_KEY)
        && approved.get_value(VALUE).is_ok()
    {
        approved.remove_value(VALUE).ok();
    }
    Ok(())
}

/// The first byte of the entry is even when enabled and odd when turned off. No entry means
/// enabled.
fn turned_off_in_windows() -> bool {
    CURRENT_USER
        .open(APPROVED_KEY)
        .and_then(|key| key.get_value(VALUE))
        .is_ok_and(|value| value.first().is_some_and(|byte| byte % 2 == 1))
}
