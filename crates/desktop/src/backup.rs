//! Copies of the catalogue the app makes by itself, once a day and around a restore. The catalogue
//! lives only on this computer now, so a damaged disk or a wrong restore must not take it along.
//!
//! They are the same JSON as the backups the user saves, so **Restaurar** reads them back.
//!
//! They never hold the images of the gallery, only their names: the store keeps each file while the
//! catalogue or any of these copies names it, so that every copy restores whole.
//!
//! An empty catalogue is never copied. There is nothing in it to lose, and its copies would count as
//! the one of the day and push out those that hold something.

use std::{collections::HashSet, path::Path, time::Duration};

use anyhow::{Context as _, Result};
use chrono::Local;
use serde::Deserialize;
use uroboros_shared::{Backup, GalleryImage};

use crate::{api::Api, config};

/// How many copies stay. Older ones are deleted as new ones are made.
pub const KEPT: usize = 14;
/// How often an open app checks whether today's copy was made.
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
const PREFIX: &str = "uroboros-";

/// Makes the copy of the day when it is missing, and then checks again every hour, for as long as
/// the app runs: it may stay in the tray for days.
pub async fn run_daily(api: Api) {
    // Once at the start too: images removed while the app was closed, or a copy deleted by hand.
    if let Err(error) = sweep(&api, None).await {
        eprintln!("cannot clean the gallery: {error:#}");
    }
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
    if has_copy_of(&dir, &today).await? {
        return Ok(());
    }
    write(api, None).await
}

/// Whether the copy of `day` was made. An empty one, as earlier versions left, is not a copy.
async fn has_copy_of(dir: &Path, day: &str) -> Result<bool> {
    for name in names(dir).await? {
        if is_of_day(&name, day) && !is_empty(&tokio::fs::read(dir.join(name)).await?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `content` is the backup of an empty catalogue. What cannot be read is not: when in
/// doubt, a copy is made or kept.
fn is_empty(content: &[u8]) -> bool {
    serde_json::from_slice::<Backup>(content).is_ok_and(|backup| backup.is_empty())
}

/// Saves a copy now, unless the catalogue is empty. `reason` ends the name of the file, to tell it from the daily ones.
pub async fn write(api: &Api, reason: Option<&str>) -> Result<()> {
    let content = api
        .clone()
        .backup()
        .await
        .context("cannot read the catalogue")?;
    if is_empty(content.as_bytes()) {
        return Ok(());
    }
    let dir = config::backup_dir()?;
    tokio::fs::create_dir_all(&dir).await?;
    let mut name = format!("{PREFIX}{}", Local::now().format("%Y-%m-%d-%H%M%S"));
    if let Some(reason) = reason {
        name.push('-');
        name.push_str(reason);
    }
    let path = dir.join(format!("{name}.json"));
    tokio::fs::write(&path, &content).await?;
    prune(&dir).await?;
    if let Err(error) = sweep(api, Some(&content)).await {
        eprintln!("cannot clean the gallery: {error:#}");
    }
    Ok(())
}

/// Only what the gallery needs of a copy, so that reading every copy does not cost a catalogue each.
#[derive(Deserialize)]
struct Named {
    #[serde(default)]
    gallery: Vec<GalleryImage>,
}

/// Deletes the images of the gallery that neither the catalogue, `current` when it was just read, nor
/// any kept copy names. A copy that cannot be read stops it: it may name any of them.
async fn sweep(api: &Api, current: Option<&str>) -> Result<()> {
    let current = match current {
        Some(content) => content.to_owned(),
        None => api
            .clone()
            .backup()
            .await
            .context("cannot read the catalogue")?,
    };
    let mut keep = HashSet::new();
    let mut add = |content: &[u8]| -> Result<()> {
        let named: Named = serde_json::from_slice(content)?;
        keep.extend(named.gallery.into_iter().map(|image| image.hash));
        Ok(())
    };
    add(current.as_bytes()).context("cannot read the catalogue")?;
    let dir = config::backup_dir()?;
    for name in names(&dir).await? {
        let content = tokio::fs::read(dir.join(&name)).await?;
        add(&content).with_context(|| format!("cannot read the copy {name}"))?;
    }
    let removed = tokio::task::spawn_blocking(move || crate::album::prune(&keep)).await??;
    if removed > 0 {
        eprintln!("removed {removed} images nothing names any more");
    }
    Ok(())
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

    #[tokio::test]
    async fn an_empty_copy_is_not_the_one_of_the_day() {
        let dir = std::env::temp_dir().join(format!("uroboros-backups-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let empty = r#"{"version":2,"created_at":"2026-12-14T06:08:34Z","games":[],"finished":[],
            "platform_games":[],"hidden_platform_games":[]}"#;
        let copy = |time: &str, content: &str| {
            std::fs::write(
                dir.join(format!("uroboros-2026-12-14-{time}.json")),
                content,
            )
            .unwrap();
        };
        copy("030834", empty);
        assert!(!has_copy_of(&dir, "2026-12-14").await.unwrap());

        let hidden = r#""hidden_platform_games":[{"platform":"steam","external_id":"10",
            "hidden_at":"2026-12-14T06:08:34Z"}]"#;
        let filled = empty.replace(r#""hidden_platform_games":[]"#, hidden);
        assert!(serde_json::from_str::<Backup>(&filled).is_ok());
        copy("040000", &filled);
        let found = has_copy_of(&dir, "2026-12-14").await.unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(found);
    }

    #[test]
    fn a_copy_that_cannot_be_read_is_not_taken_for_empty() {
        assert!(!is_empty(b"{}"));
        assert!(!is_empty(b""));
    }
}
