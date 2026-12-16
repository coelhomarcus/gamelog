//! The prices of the games on Steam, for the wishes and the sales.

use gpui_kit::Context;
use uroboros_shared::{AccountList, Game, Platform, StorePrice};

use super::{AppState, flatten};

impl AppState {
    /// Asks for the Steam prices of the catalogue, then of the Steam wishlist. Prices are a bonus, so
    /// a failure leaves the ones already known and says nothing.
    pub(super) fn load_prices(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else { return };
        let catalogue: Vec<i64> = self
            .library
            .games
            .iter()
            .filter_map(|game| game.data.steam_app_id)
            .collect();
        let wished: Vec<i64> = self
            .library
            .platform_games
            .iter()
            .filter(|game| game.platform == Platform::Steam && game.list == AccountList::Wishlist)
            .filter_map(|game| game.external_id.parse().ok())
            .filter(|id| !catalogue.contains(id))
            // As many as the server takes at once.
            .take(2000)
            .collect();
        self.prices_pending = !catalogue.is_empty();
        cx.spawn(async move |this, cx| {
            // Apart, so that a long wishlist the store refuses to price does not cost the rest.
            for app_ids in [catalogue, wished] {
                if app_ids.is_empty() {
                    continue;
                }
                let asked = app_ids.clone();
                let request = api.spawn(move |api| api.steam_prices(app_ids));
                let result = flatten(request.await);
                let shown = this.update(cx, |this, cx| {
                    this.prices_pending = false;
                    if let Ok(found) = result {
                        // The answer leaves out what the store no longer sells.
                        this.prices.retain(|id, _| !asked.contains(id));
                        let found = found.into_iter();
                        this.prices
                            .extend(found.map(|price| (price.steam_app_id, price)));
                        this.revision += 1;
                    }
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Asks for the price of a Steam game outside the catalogue and the wishlist, such as one the
    /// friends are playing. A failure only leaves it without a price.
    pub fn load_price(&mut self, app_id: i64, cx: &mut Context<Self>) {
        if self.prices.contains_key(&app_id) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        let request = api.spawn(move |api| api.steam_prices(vec![app_id]));
        cx.spawn(async move |this, cx| {
            let Ok(found) = flatten(request.await) else {
                return;
            };
            this.update(cx, |this, cx| {
                this.prices
                    .extend(found.into_iter().map(|price| (price.steam_app_id, price)));
                this.revision += 1;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn price_of(&self, game: &Game) -> Option<&StorePrice> {
        self.prices.get(&game.data.steam_app_id?)
    }

    /// A game being sold for less than usual.
    pub fn on_sale(&self, game: &Game) -> Option<&StorePrice> {
        self.price_of(game)
            .filter(|price| price.discount_percent > 0)
    }

    /// Percent off right now.
    pub fn discount(&self, game: &Game) -> Option<u8> {
        self.on_sale(game).map(|price| price.discount_percent)
    }
}
