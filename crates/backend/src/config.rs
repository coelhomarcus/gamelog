//! What the providers need to be reached: the keys and accounts the user typed in the settings
//! of the app.

use serde::{Deserialize, Serialize};

/// The settings of every provider as the user typed them, one section each. An empty field is
/// unset. The desktop keeps this in Windows Credential Manager, since most of it is secret.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderSettings {
    pub igdb: IgdbSettings,
    pub vndb: VndbSettings,
    pub steam: SteamSettings,
    pub playstation: PlayStationSettings,
    pub jast: JastSettings,
    pub steamgriddb: KeySettings,
    pub rawg: KeySettings,
    pub deepl: KeySettings,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IgdbSettings {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VndbSettings {
    pub user: String,
    pub token: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteamSettings {
    pub api_key: String,
    pub steam_id: String,
    /// Two letters, such as `br`.
    pub country: String,
    /// The session of the QR sign-in, which the app keeps by itself: no field of the settings
    /// shows it.
    pub refresh_token: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayStationSettings {
    pub npsso: String,
    /// Such as `pt-BR`.
    pub locale: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct JastSettings {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeySettings {
    pub api_key: String,
}

impl ProviderSettings {
    /// What each provider can use. One with a required field missing stays off.
    pub fn credentials(&self) -> Credentials {
        Credentials {
            igdb: value(&self.igdb.client_id)
                .zip(value(&self.igdb.client_secret))
                .map(|(client_id, client_secret)| IgdbCredentials {
                    client_id,
                    client_secret,
                }),
            vndb: value(&self.vndb.user).map(|user| VndbAccount {
                user,
                token: value(&self.vndb.token),
            }),
            steam: steam_credentials(&self.steam),
            playstation: value(&self.playstation.npsso).map(|npsso| PlayStationCredentials {
                npsso,
                locale: value(&self.playstation.locale).unwrap_or_else(|| "pt-BR".into()),
            }),
            jast: value(&self.jast.email)
                .zip(value(&self.jast.password))
                .map(|(email, password)| JastAccount { email, password }),
            steamgriddb_key: value(&self.steamgriddb.api_key),
            rawg_key: value(&self.rawg.api_key),
            deepl_key: value(&self.deepl.api_key),
            steam_country: value(&self.steam.country).map(|country| country.to_lowercase()),
        }
    }

    /// Every field the user types, by a name of its own (that of the variable the old server read).
    pub fn fields_mut(&mut self) -> [(&'static str, &mut String); 14] {
        [
            ("IGDB_CLIENT_ID", &mut self.igdb.client_id),
            ("IGDB_CLIENT_SECRET", &mut self.igdb.client_secret),
            ("VNDB_USER", &mut self.vndb.user),
            ("VNDB_TOKEN", &mut self.vndb.token),
            ("STEAM_API_KEY", &mut self.steam.api_key),
            ("STEAM_ID", &mut self.steam.steam_id),
            ("STEAM_COUNTRY", &mut self.steam.country),
            ("PSN_NPSSO", &mut self.playstation.npsso),
            ("PSN_LOCALE", &mut self.playstation.locale),
            ("JAST_EMAIL", &mut self.jast.email),
            ("JAST_PASSWORD", &mut self.jast.password),
            ("STEAMGRIDDB_API_KEY", &mut self.steamgriddb.api_key),
            ("RAWG_API_KEY", &mut self.rawg.api_key),
            ("DEEPL_API_KEY", &mut self.deepl.api_key),
        ]
    }

    /// The field named as in [`Self::fields_mut`].
    pub fn field_mut(&mut self, name: &str) -> Option<&mut String> {
        self.fields_mut()
            .into_iter()
            .find_map(|(field, value)| (field == name).then_some(value))
    }
}

/// The session signs in by itself; the key needs the id of the account beside it. Both may be
/// there, the key then serving what the session cannot read.
fn steam_credentials(settings: &SteamSettings) -> Option<SteamCredentials> {
    let refresh_token = value(&settings.refresh_token);
    // The session names its own account, which wins over an id typed by hand.
    let steam_id = (refresh_token.as_deref())
        .and_then(crate::integrations::steam_id_of)
        .or_else(|| value(&settings.steam_id))?;
    let api_key = value(&settings.api_key);
    (api_key.is_some() || refresh_token.is_some()).then_some(SteamCredentials {
        steam_id,
        api_key,
        refresh_token,
    })
}

/// Surrounding spaces are a slip of the paste, and an empty field counts as unset.
fn value(text: &str) -> Option<String> {
    Some(text.trim().to_owned()).filter(|value| !value.is_empty())
}

#[derive(Clone, Default)]
pub struct Credentials {
    pub igdb: Option<IgdbCredentials>,
    pub vndb: Option<VndbAccount>,
    pub steam: Option<SteamCredentials>,
    pub playstation: Option<PlayStationCredentials>,
    pub jast: Option<JastAccount>,
    pub steamgriddb_key: Option<String>,
    pub rawg_key: Option<String>,
    pub deepl_key: Option<String>,
    /// Store country for Steam prices, such as `br`. Not a secret, but it travels with the rest
    /// of the provider settings.
    pub steam_country: Option<String>,
}

#[derive(Clone)]
pub struct IgdbCredentials {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Clone)]
pub struct VndbAccount {
    /// User name or id, such as `u2`.
    pub user: String,
    /// Only needed to read private entries.
    pub token: Option<String>,
}

#[derive(Clone)]
pub struct PlayStationCredentials {
    pub npsso: String,
    /// Store of the account, such as `pt-BR`. Each region has its own product ids.
    pub locale: String,
}

/// JAST Store has no keys for programs: only the sign-in of the user.
#[derive(Clone)]
pub struct JastAccount {
    pub email: String,
    pub password: String,
}

#[derive(Clone)]
pub struct SteamCredentials {
    pub steam_id: String,
    /// Needed for the achievements the user unlocked, which no session reads.
    pub api_key: Option<String>,
    /// The session of the QR sign-in.
    pub refresh_token: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_off_a_provider_with_a_missing_field() {
        let mut settings = ProviderSettings::default();
        settings.igdb.client_id = "id".into();
        settings.steam.api_key = " key ".into();
        settings.steam.steam_id = "7656".into();
        settings.playstation.npsso = "npsso".into();
        let credentials = settings.credentials();
        assert!(credentials.igdb.is_none());
        assert_eq!(
            credentials.steam.and_then(|s| s.api_key).as_deref(),
            Some("key")
        );
        assert_eq!(
            credentials.playstation.map(|p| p.locale).as_deref(),
            Some("pt-BR")
        );
    }
}
