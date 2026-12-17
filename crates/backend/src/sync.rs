//! Reads the accounts into `platform_games`, when the user asks and on a schedule.

use std::{sync::Arc, time::Duration};

use chrono::{TimeDelta, Utc};
use tokio::{
    sync::Mutex,
    time::{MissedTickBehavior, interval, sleep},
};
use uroboros_shared::{AccountList, Platform, SyncReport};

use crate::{error::Result, integrations::AccountGames, matching, routes::AppState};

const SYNC_EVERY: Duration = Duration::from_secs(2 * 60 * 60);

/// One sync per account at a time. The scheduled sync and the buttons of the app can start one
/// together, which would ask the provider twice for the same thing.
#[derive(Clone, Default)]
pub struct Running(Arc<[Mutex<()>; Platform::ALL.len()]>);

impl Running {
    fn of(&self, platform: Platform) -> &Mutex<()> {
        let slot = match platform {
            Platform::Steam => 0,
            Platform::Playstation => 1,
            Platform::Vndb => 2,
        };
        &self.0[slot]
    }
}

/// Syncs every configured account now and then every [`SYNC_EVERY`], forever.
pub async fn run(state: AppState) {
    let mut ticks = interval(SYNC_EVERY);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        all(&state).await;
    }
}

/// Reads the boxes of LaunchBox when those known are old, forever. The app shows its first screens
/// before it starts.
pub async fn run_boxes(state: AppState) {
    const AFTER: Duration = Duration::from_secs(20);
    sleep(AFTER).await;
    let mut ticks = interval(SYNC_EVERY);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        match boxes(&state).await {
            Ok(Some(total)) => tracing::info!(total, "boxes of LaunchBox read"),
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "the boxes of LaunchBox could not be read"),
        }
    }
}

/// Reads the boxes of LaunchBox and says how many games have one, or `None` when those known are
/// still good: the file has over 100 MB and changes little.
pub async fn boxes(state: &AppState) -> Result<Option<usize>> {
    const GOOD_FOR: TimeDelta = TimeDelta::days(30);
    let read_at = state.db.launchbox_read_at().await?;
    if read_at.is_some_and(|read_at| read_at > Utc::now() - GOOD_FOR) {
        return Ok(None);
    }
    let games = state.integrations().boxed_games().await?;
    state.db.replace_boxed_games(&games).await?;
    Ok(Some(games.len()))
}

/// Syncs every configured account. Nobody is waiting for the answer, so one that fails is only
/// logged, keeps what it had and is tried again next time.
pub async fn all(state: &AppState) {
    let status = state.integrations().status();
    let accounts = [
        (Platform::Steam, status.steam),
        (Platform::Playstation, status.playstation),
        (Platform::Vndb, status.vndb),
    ];
    for (platform, configured) in accounts {
        if !configured {
            continue;
        }
        match scheduled(state, platform).await {
            Ok(Some(report)) => tracing::info!(?platform, ?report, "account synced"),
            Ok(None) => tracing::warn!(?platform, "empty account ignored by the scheduled sync"),
            Err(error) => tracing::warn!(?platform, %error, "scheduled sync failed"),
        }
    }
}

/// An empty account is far more likely a hiccup of the provider than the truth, and storing it
/// would drop the links the user made. Only a sync the user asked for may do that.
async fn scheduled(state: &AppState, platform: Platform) -> Result<Option<SyncReport>> {
    let _running = state.syncs.of(platform).lock().await;
    let found = state.integrations().account_games(platform).await?;
    if found.games.is_empty() {
        return Ok(None);
    }
    // The same goes for an empty wishlist: Steam does not tell it from a private one.
    let no_wishes = !found
        .games
        .iter()
        .any(|game| game.list == AccountList::Wishlist);
    store(state, platform, found, no_wishes).await.map(Some)
}

/// Syncs one account because the user asked.
pub async fn account(state: &AppState, platform: Platform) -> Result<SyncReport> {
    let _running = state.syncs.of(platform).lock().await;
    let found = state.integrations().account_games(platform).await?;
    store(state, platform, found, false).await
}

async fn store(
    state: &AppState,
    platform: Platform,
    found: AccountGames,
    keep_wishlist: bool,
) -> Result<SyncReport> {
    let AccountGames {
        games,
        unread_wishes,
        wishlist_error,
        family_error,
    } = found;
    let dropped = state
        .db
        .replace_platform_games(
            platform,
            &games,
            &unread_wishes,
            keep_wishlist || wishlist_error.is_some(),
            family_error.is_some(),
        )
        .await?;
    let links = matching::recognize(platform, &state.db.library().await?);
    state.db.link_recognized(&links).await?;
    // After linking: a store may give a wished game a new id, which is not the user dropping it.
    state.db.drop_wishes(&dropped).await?;
    Ok(SyncReport {
        total: games.len(),
        wishlist_error,
        family_error,
    })
}
