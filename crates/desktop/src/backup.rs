//! Copies of the catalogue the app makes by itself, once a day and before a restore. The catalogue
//! lives only on this computer now, so a damaged disk or a wrong restore must not take it along.
//!
//! They are the same JSON as the backups the user saves, so **Restaurar** reads them back.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context as _, Result};
use chrono::Local;

use crate::{api::Api, config};

/// How many copies stay. Older ones are deleted as new ones are made.
pub const KEPT: usize = 14;
/// How often an open app checks whether today's copy was made.
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
const PREFIX: &str = "uroboros-";

/// Makes the copy of the day when it is missing, and then checks again every hour, for as long as
/// the app runs: it may stay in the tray for days.
pub async fn run_daily(api: Api) {
    loop {
        if let Err(error) = daily(&api).await {
            eprintln!("cannot make the daily backup: {error:#}");
        }
        tokio::time::sleep(CHECK_EVERY).await;
    }
}

async fn daily(api: &Api) -> Result<()> {
    let dir = config::backup_dir()?;
    let today = Local::now().format("%Y-%m-%d").to_string();
    if names(&dir)
        .await?
        .iter()
        .any(|name| is_of_day(name, &today))
    {
        return Ok(());
    }
    write(api, None).await.map(drop)
}

/// Saves a copy now. `reason` ends the name of the file, to tell it from the daily ones.
pub async fn write(api: &Api, reason: Option<&str>) -> Result<PathBuf> {
    let content = api
        .clone()
        .backup()
        .await
        .context("cannot read the catalogue")?;
    let dir = config::backup_dir()?;
    tokio::fs::create_dir_all(&dir).await?;
    let mut name = format!("{PREFIX}{}", Local::now().format("%Y-%m-%d-%H%M%S"));
    if let Some(reason) = reason {
        name.push('-');
        name.push_str(reason);
    }
    let path = dir.join(format!("{name}.json"));
    tokio::fs::write(&path, content).await?;
    prune(&dir).await?;
    Ok(path)
}

/// Deletes all but the newest [`KEPT`]. The names start with the time, so they sort by it.
async fn prune(dir: &Path) -> Result<()> {
    let mut names = names(dir).await?;
    names.sort();
    let surplus = names.len().saturating_sub(KEPT);
    for name in &names[..surplus] {
        tokio::fs::remove_file(dir.join(name)).await?;
    }
    Ok(())
}

/// The copies in `dir`, and nothing else the user put there.
async fn names(dir: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(names),
        Err(error) => return Err(error.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
        if let Ok(name) = entry.file_name().into_string()
            && name.starts_with(PREFIX)
            && name.ends_with(".json")
        {
            names.push(name);
        }
    }
    Ok(names)
}

/// Whether `name` is the daily copy of `day`, written as `2026-12-14`. One made before a restore
/// does not count: the daily copy is of the catalogue as it was used.
fn is_of_day(name: &str, day: &str) -> bool {
    name.strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_suffix(".json"))
        .is_some_and(|stem| stem.starts_with(day) && stem.len() == "2026-12-14-101010".len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_daily_copy_from_the_others() {
        assert!(is_of_day("uroboros-2026-12-14-101010.json", "2026-12-14"));
        assert!(!is_of_day("uroboros-2026-12-13-235959.json", "2026-12-14"));
        assert!(!is_of_day(
            "uroboros-2026-12-14-101010-antes-de-restaurar.json",
            "2026-12-14"
        ));
        assert!(!is_of_day("meu-backup-2026-12-14.json", "2026-12-14"));
    }
}
