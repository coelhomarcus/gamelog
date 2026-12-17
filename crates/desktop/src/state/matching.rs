//! Finding the metadata of games without a cover, a few at a time.

use gpui_kit::Context;

use super::{AppState, flatten};

impl AppState {
    /// Looks up metadata for every game without a cover.
    pub fn match_missing_covers(&mut self, cx: &mut Context<Self>) {
        if self.matching.is_some() {
            return;
        }
        let ids: Vec<i64> = self
            .library
            .games
            .iter()
            .filter(|game| game.data.cover_url.is_none())
            .map(|game| game.id)
            .collect();
        self.match_games(ids, cx);
    }

    /// Looks up metadata for some games, after those already waiting for it: one at a time, to stay
    /// within the rate limits of the providers.
    pub fn match_games(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone().filter(|_| !ids.is_empty()) else {
            return;
        };
        let is_running = self.matching.is_some();
        self.matching.get_or_insert_default().total += ids.len();
        self.to_match.extend(ids);
        cx.notify();
        if is_running {
            return;
        }
        cx.spawn(async move |this, cx| {
            while let Ok(Some(id)) = this.update(cx, |this, _| this.to_match.pop_front()) {
                let request = api.spawn(move |api| async move { api.match_game(id).await });
                let found = flatten(request.await).ok().and_then(|report| report.game);
                let keep_going = this
                    .update(cx, |this, cx| {
                        let Some(progress) = this.matching.as_mut() else {
                            return false;
                        };
                        progress.done += 1;
                        if let Some(found) = found {
                            progress.matched += 1;
                            // Not one removed in the meantime.
                            if let Some(game) = this.library.games.iter_mut().find(|g| g.id == id) {
                                *game = found;
                                this.revision += 1;
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    return;
                }
            }
            this.update(cx, |this, cx| {
                if this.matching.is_some_and(|progress| progress.matched > 0) {
                    this.load_box_previews(cx);
                }
                this.matching = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn stop_matching(&mut self, cx: &mut Context<Self>) {
        self.to_match.clear();
        self.matching = None;
        cx.notify();
    }
}
