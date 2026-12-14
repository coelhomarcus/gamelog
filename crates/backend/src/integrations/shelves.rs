//! What the pages of the stores have in common, whichever store it is.

use std::{
    future::Future,
    time::{Duration, Instant},
};

use tokio::sync::Mutex;
use uroboros_shared::StoreShelf;

use crate::error::Result;

/// Deals change by the day, and the lists of best sellers by the hour at most.
const LIFETIME: Duration = Duration::from_secs(30 * 60);

/// The shelves of a store as last read, and when. Whole: what the user has is taken out later.
#[derive(Default)]
pub(super) struct Shelves(Mutex<Option<(Instant, Vec<StoreShelf>)>>);

impl Shelves {
    /// `read` also says whether it read everything. A page with a part missing is shown, but asked
    /// for again next time.
    pub(super) async fn get_or_read<F>(&self, read: impl FnOnce() -> F) -> Result<Vec<StoreShelf>>
    where
        F: Future<Output = Result<(Vec<StoreShelf>, bool)>>,
    {
        // Held while the store answers, so that two requests do not ask it for the same.
        let mut kept = self.0.lock().await;
        if let Some((since, shelves)) = kept.as_ref()
            && since.elapsed() < LIFETIME
        {
            return Ok(shelves.clone());
        }
        let (shelves, is_whole) = read().await?;
        *kept = is_whole.then(|| (Instant::now(), shelves.clone()));
        Ok(shelves)
    }
}

/// The shelves that were read, and whether that is all of them. One that failed is left out, and
/// only a store that gave none is an error.
pub(super) fn gather(
    provider: &'static str,
    shelves: impl IntoIterator<Item = Result<StoreShelf>>,
) -> Result<(Vec<StoreShelf>, bool)> {
    let mut read = Vec::new();
    let mut failure = None;
    for shelf in shelves {
        match shelf {
            Ok(shelf) => read.push(shelf),
            Err(error) => {
                tracing::warn!(%error, provider, "a shelf of the store was not read");
                failure = Some(error);
            }
        }
    }
    match failure {
        Some(error) if read.is_empty() => Err(error),
        failure => Ok((read, failure.is_none())),
    }
}
