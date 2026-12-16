//! What the friends are doing, read again every minute while someone looks.

use gpui_kit::{Context, Task};

use super::{AppState, FRIENDS_INTERVAL, Friends, flatten};

impl AppState {
    /// Keeps the friends up to date for as long as the app runs.
    pub(super) fn watch_friends(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FRIENDS_INTERVAL).await;
                let Ok(request) = this.update(cx, |this, cx| this.load_friends(cx)) else {
                    return;
                };
                request.await;
            }
        })
        .detach();
    }

    pub(super) fn load_friends(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let Some(api) = self.api.clone() else {
            return Task::ready(());
        };
        let request = api.spawn(|api| api.friends());
        cx.spawn(async move |this, cx| {
            let friends = match flatten(request.await) {
                Ok(accounts) => Friends::Ready(accounts),
                Err(error) => Friends::Failed(error),
            };
            this.update(cx, |this, cx| {
                // Every change draws the whole window again.
                if this.friends != friends {
                    this.friends = friends;
                    cx.notify();
                }
            })
            .ok();
        })
    }
}
