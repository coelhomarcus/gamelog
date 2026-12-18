//! Who uses the app: a name and a picture over the accounts connected to it, so that what mixes
//! accounts, such as the friends, says who the user is once and not as each store knows them.
//!
//! There is one profile. They are kept as a list in the config, and read through [`current`], so
//! that more can come without moving what is saved: each would then keep its own accounts.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uroboros_shared::{AccountProfile, Platform};

use crate::config::{self, Config};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Stays when the name changes, for what will be kept per profile.
    pub id: u32,
    /// Empty: the name of the first account that has one.
    pub name: String,
    pub bio: String,
    pub picture: Picture,
    pub goals: std::collections::BTreeMap<i32, u32>,
    /// Pair ids with creation dates so a replacement catalogue cannot inherit unrelated pins.
    pub favorites: Vec<(i64, chrono::DateTime<Utc>)>,
}

/// Where the picture of a profile comes from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Picture {
    /// That of the first account that has one.
    #[default]
    Automatic,
    /// That of one account, as it changes there.
    Account(Platform),
    /// An image the user chose, copied beside the config so it stays when the original moves.
    File(PathBuf),
}

/// What is shown of a profile, worked out from it and the accounts.
pub struct Shown {
    pub name: String,
    pub picture: Shows,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shows {
    Url(String),
    File(PathBuf),
    /// The first letter of the name.
    Initial,
}

/// Last known display names and avatar URLs only, separate from credentials
/// and the catalogue. An offline launch can still show an account picture.
pub fn cached_accounts() -> Vec<AccountProfile> {
    config::data_dir()
        .and_then(|dir| std::fs::read(dir.join("profile/accounts.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn cache_accounts(accounts: &[AccountProfile]) -> Result<()> {
    let dir = config::data_dir()
        .context("the folder of the app is unknown")?
        .join("profile");
    let path = dir.join("accounts.json");
    if accounts.is_empty() {
        if path.exists() {
            std::fs::remove_file(path)?;
        }
    } else {
        std::fs::create_dir_all(dir)?;
        std::fs::write(path, serde_json::to_vec(accounts)?)?;
    }
    Ok(())
}

/// The profile in use.
pub fn current(config: &Config) -> Profile {
    config.profiles.first().cloned().unwrap_or_default()
}

/// Changes the profile in use, making it if there was none.
pub fn update(config: &mut Config, change: impl FnOnce(&mut Profile)) {
    if config.profiles.is_empty() {
        config.profiles.push(Profile::default());
    }
    if let Some(profile) = config.profiles.first_mut() {
        change(profile);
    }
}

/// The accounts of the profile. With one profile, all of them.
pub fn accounts<'a>(_: &Profile, accounts: &'a [AccountProfile]) -> &'a [AccountProfile] {
    accounts
}

/// The first account that has one, Steam before the others, as the friends window did.
fn first_account(accounts: &[AccountProfile]) -> Option<&AccountProfile> {
    let order = [Platform::Steam, Platform::Playstation, Platform::Vndb];
    order.iter().find_map(|platform| {
        accounts
            .iter()
            .find(|account| account.platform == *platform)
    })
}

pub fn shown(profile: &Profile, accounts: &[AccountProfile]) -> Shown {
    let accounts = self::accounts(profile, accounts);
    let first = first_account(accounts);
    let name = match profile.name.trim() {
        "" => first.map_or_else(|| "Você".to_owned(), |account| account.name.clone()),
        name => name.to_owned(),
    };
    let avatar_of = |account: Option<&AccountProfile>| {
        account
            .and_then(|account| account.avatar_url.clone())
            .map_or(Shows::Initial, Shows::Url)
    };
    let picture = match &profile.picture {
        Picture::File(path) => Shows::File(path.clone()),
        Picture::Account(platform) => avatar_of(
            accounts
                .iter()
                .find(|account| account.platform == *platform)
                .or(first),
        ),
        Picture::Automatic => avatar_of(
            (accounts.iter())
                .find(|account| account.avatar_url.is_some())
                .or(first),
        ),
    };
    Shown { name, picture }
}

/// Copies an image the user chose beside the config, under a new name each time: the images
/// shown are kept by path, and the old one would stay on screen. The one it replaces goes.
pub fn keep_picture(source: &Path, previous: Option<&Path>) -> Result<PathBuf> {
    let dir = config::data_dir()
        .context("the folder of the app is unknown")?
        .join("profile");
    std::fs::create_dir_all(&dir)?;
    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("png")
        .to_lowercase();
    let target = dir.join(format!(
        "picture-{}.{extension}",
        Utc::now().timestamp_millis()
    ));
    std::fs::copy(source, &target).context("cannot copy the image")?;
    if let Some(previous) = previous.filter(|previous| previous.starts_with(&dir)) {
        std::fs::remove_file(previous).ok();
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_profiles_acquire_independent_goals_and_ordered_pins() {
        let mut me: Profile = serde_json::from_str(r#"{"name":"Test"}"#).unwrap();
        assert!(me.bio.is_empty());
        me.bio = "Test bio".into();
        assert!(me.favorites.is_empty() && me.goals.is_empty());
        me.goals.insert(2026, 12);
        me.goals.insert(2027, 15);
        let created = Utc::now();
        me.favorites = vec![(9, created), (4, created)];
        let saved = serde_json::to_string(&me).unwrap();
        assert_eq!(serde_json::from_str::<Profile>(&saved).unwrap(), me);
    }

    fn account(platform: Platform, name: &str, avatar: Option<&str>) -> AccountProfile {
        AccountProfile {
            platform,
            name: name.into(),
            avatar_url: avatar.map(str::to_owned),
        }
    }

    #[test]
    fn falls_back_to_the_accounts_until_the_user_says_otherwise() {
        let accounts = [
            account(Platform::Playstation, "psn", Some("https://psn/face.png")),
            account(Platform::Steam, "steam", None),
        ];
        let shown = shown(&Profile::default(), &accounts);
        assert_eq!(shown.name, "steam");
        assert!(matches!(shown.picture, Shows::Url(url) if url == "https://psn/face.png"));

        let chosen = Profile {
            name: "Alex".into(),
            picture: Picture::Account(Platform::Steam),
            ..Profile::default()
        };
        let shown = super::shown(&chosen, &accounts);
        assert_eq!(shown.name, "Alex");
        assert!(matches!(shown.picture, Shows::Initial));
    }

    #[test]
    fn a_custom_name_and_picture_do_not_depend_on_the_catalogue_or_accounts() {
        let mut config = Config::default();
        update(&mut config, |profile| {
            profile.name = " Alex ".into();
            profile.picture = Picture::File("profile/avatar.png".into());
        });
        let saved = serde_json::to_string(&config).unwrap();
        let me = current(&serde_json::from_str(&saved).unwrap());
        let first = shown(&me, &[]);
        let later = shown(
            &me,
            &[account(
                Platform::Steam,
                "steam",
                Some("https://steam/avatar"),
            )],
        );
        assert_eq!(first.name, "Alex");
        assert_eq!(first.picture, Shows::File("profile/avatar.png".into()));
        assert_eq!(later.name, first.name);
        assert_eq!(later.picture, first.picture);
    }

    #[test]
    fn has_a_name_without_accounts() {
        assert_eq!(shown(&Profile::default(), &[]).name, "Você");
    }
}
