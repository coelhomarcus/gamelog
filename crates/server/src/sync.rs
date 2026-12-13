//! Reads the accounts into `platform_games`, when the user asks and on a schedule.

use std::time::Duration;

use gamelog_shared::{Platform, SyncReport};
use tokio::time::{MissedTickBehavior, interval};

use crate::{error::Result, integrations::AccountGames, matching, routes::AppState};

const SYNC_EVERY: Duration = Duration::from_secs(2 * 60 * 60);

/// Syncs every configured account now and then every [`SYNC_EVERY`], forever.
pub async fn run(state: AppState) {
    let mut ticks = interval(SYNC_EVERY);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        all(&state).await;
    }
}

/// Syncs every configured account. Nobody is waiting for the answer, so one that fails is only
/// logged, keeps what it had and is tried again next time.
pub async fn all(state: &AppState) {
    let status = state.integrations.status();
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
    let found = state.integrations.account_games(platform).await?;
    if found.games.is_empty() {
        return Ok(None);
    }
    store(state, platform, found).await.map(Some)
}

/// Syncs one account because the user asked.
pub async fn account(state: &AppState, platform: Platform) -> Result<SyncReport> {
    let found = state.integrations.account_games(platform).await?;
    store(state, platform, found).await
}

async fn store(state: &AppState, platform: Platform, found: AccountGames) -> Result<SyncReport> {
    let AccountGames {
        games,
        wishlist_error,
        family_error,
    } = found;
    state
        .db
        .replace_platform_games(
            platform,
            &games,
            wishlist_error.is_some(),
            family_error.is_some(),
        )
        .await?;
    let links = matching::recognize(platform, &state.db.library().await?);
    state.db.link_recognized(&links).await?;
    Ok(SyncReport {
        total: games.len(),
        wishlist_error,
        family_error,
    })
}
