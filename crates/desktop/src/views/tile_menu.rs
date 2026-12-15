//! The right-click menu of a tile: the quick changes that do not need the page of the game.

use gpui_kit::assets::IconName;
use gpui_kit::{prelude::*, *};
use uroboros_shared::{AddPlatformGame, GameStatus, Platform, PlatformGame};

use crate::{
    format,
    menu::{Menu, MenuItem, context_menu},
    nav::Owned,
    playing::{self, Played},
    state::{AppState, add_to_catalogue, change, hide_from_library, set_hidden},
    views::{manage, sources::Sources},
};

/// What a tile stands for, by id. The menu reads the rest from the state when it opens, so that
/// tiles stay cheap to build and the menu never acts on an old copy.
#[derive(Clone, Default)]
pub struct TileMenu {
    /// The catalogue game, whose status the menu changes.
    game: Option<i64>,
    /// The playthrough of "Zerados" the tile shows, whose rating the menu changes.
    playthrough: Option<i64>,
    /// The account game the tile shows, which the menu hides.
    account: Option<(Platform, String)>,
    /// The same game in other accounts, to hide there too.
    others: Vec<(Platform, String)>,
    /// What the tile is in the library list, which the menu takes out of it or puts back.
    library: Option<Owned>,
}

impl TileMenu {
    pub fn game(id: i64) -> Self {
        Self {
            game: Some(id),
            ..Self::default()
        }
    }

    pub fn playthrough(game: i64, entry: i64) -> Self {
        Self {
            playthrough: Some(entry),
            ..Self::game(game)
        }
    }

    pub fn account(platform: Platform, external_id: String) -> Self {
        Self {
            account: Some((platform, external_id)),
            ..Self::default()
        }
    }

    /// A wished game and what it is on each wishlist.
    pub fn wished(game: Option<i64>, copies: &[&PlatformGame]) -> Self {
        let mut copies = (copies.iter()).map(|copy| (copy.platform, copy.external_id.clone()));
        Self {
            game,
            account: copies.next(),
            others: copies.collect(),
            ..Self::default()
        }
    }

    /// The menu of a line of the library list, which can also take it out of the list.
    pub fn in_library(owned: Owned) -> Self {
        let menu = match owned {
            Owned::Game(id) => Self::game(id),
            Owned::Steam(id) => Self::account(Platform::Steam, id.to_string()),
            Owned::Jast(id) => Self::account(Platform::Jast, id.to_string()),
        };
        Self {
            library: Some(owned),
            ..menu
        }
    }

    fn is_empty(&self) -> bool {
        self.game.is_none() && self.account.is_none()
    }

    /// Gives the menu to an element, if there is anything to offer. `build` is told whether the menu
    /// is open, to light the element as the pointer does: that is what the menu is about, once the
    /// pointer is on the menu and no longer on it.
    pub fn on(
        self,
        id: ElementId,
        build: impl FnOnce(bool) -> Stateful<Div> + 'static,
    ) -> AnyElement {
        if self.is_empty() {
            return build(false).into_any_element();
        }
        context_menu(id, build, move |_, cx| self.build(cx))
    }

    pub fn build(&self, cx: &App) -> Menu {
        let state = AppState::get(cx);
        let game = self.game.and_then(|id| state.game(id)).cloned();
        let entry = self
            .playthrough
            .and_then(|id| state.library.finished.iter().find(|entry| entry.id == id))
            .cloned();
        let in_account = |(platform, id): &(Platform, String)| {
            (state.library.platform_games.iter())
                .find(|game| game.platform == *platform && game.external_id == *id)
                .cloned()
        };
        let account = self.account.as_ref().and_then(in_account);
        let others = self.others.iter().filter_map(in_account);
        let hideable: Vec<_> = account.clone().into_iter().chain(others).collect();
        let name = (game.as_ref().map(|game| game.data.title.clone()))
            .or_else(|| account.as_ref().map(|account| account.name.clone()))
            .unwrap_or_default();

        let mut menu = Menu::new().min_w(px(220.));
        // What the tile starts: the game, or the Steam app of an account that is not in the catalogue.
        let played = match (&game, &account) {
            (Some(game), _) => state.can_play(game.id).then_some(Played::Game(game.id)),
            (None, Some(account)) if account.platform == Platform::Steam => {
                (account.external_id.parse().ok())
                    .filter(|app| state.installed.contains_key(app))
                    .map(Played::App)
            }
            (None, _) => None,
        };
        let managed = game.clone();
        let sources = match (&game, &account) {
            (Some(game), _) => Some(Sources::of_game(game, state)),
            (None, Some(account)) => Some(Sources::of_account(account, state)),
            (None, None) => None,
        };
        if let Some(played) = played {
            menu = menu.item(playing::menu_item(played, state)).separator();
        } else if let Some(sources) = sources {
            menu = sources.add_to(menu);
        }
        if let Some(game) = game {
            let current = game.data.status;
            menu = menu.submenu(IconName::Layers, "Situação", {
                let menu = Menu::new();
                let item = |status: Option<GameStatus>| {
                    let label = status.map_or("Sem situação", format::status);
                    let id = game.id;
                    let mut input = game.data.clone();
                    input.status = status;
                    MenuItem::new(label)
                        .checked(current == status)
                        .on_click(move |window, cx| {
                            let input = input.clone();
                            change(window, cx, "Situação atualizada", move |api| async move {
                                api.update_game(id, input).await
                            });
                        })
                };
                GameStatus::ALL
                    .into_iter()
                    .fold(menu, |menu, status| menu.item(item(Some(status))))
                    .separator()
                    .item(item(None))
            });
        } else if let Some(account) = account.clone() {
            // Not in the catalogue yet: a status is what it enters with.
            menu =
                menu.submenu(IconName::Plus, "Adicionar ao catálogo", {
                    let menu = Menu::new();
                    GameStatus::ALL.into_iter().fold(menu, |menu, status| {
                        let request = AddPlatformGame {
                            platform: account.platform,
                            external_id: account.external_id.clone(),
                            game_id: None,
                            status: Some(status),
                        };
                        menu.item(MenuItem::new(format::status(status)).on_click(
                            move |window, cx| add_to_catalogue(request.clone(), window, cx),
                        ))
                    })
                });
        }

        // A rating belongs to a playthrough, so only the tile of one offers it. It changes that
        // playthrough because the user asked; no other entry is made or touched.
        if let Some(entry) = entry {
            let current = entry.data.rating;
            menu = menu.submenu(IconName::Star, "Nota", {
                let menu = Menu::new();
                let item = |rating: Option<u8>| {
                    let label = rating.map_or("Sem nota".to_owned(), |r| format!("{r} de 10"));
                    let id = entry.id;
                    let mut input = entry.data.clone();
                    input.rating = rating;
                    MenuItem::new(label)
                        .checked(current == rating)
                        .on_click(move |window, cx| {
                            let input = input.clone();
                            change(window, cx, "Nota atualizada", move |api| async move {
                                api.update_finished(id, input).await
                            });
                        })
                };
                (1..=10)
                    .rev()
                    .fold(menu, |menu, rating| menu.item(item(Some(rating))))
                    .separator()
                    .item(item(None))
            });
        }

        if let Some(game) = managed {
            menu = menu.submenu(
                IconName::Settings,
                "Gerenciar",
                manage::game_items(Menu::new().min_w(px(240.)), &game, cx),
            );
        } else if let Some(account) = &account {
            menu = menu.when_some(manage::artwork_item(account), Menu::item);
            menu = manage::installed_items(menu, account, cx);
        }

        let in_library = self.library.map(|owned| {
            let hidden = state.is_hidden_from_library(owned);
            let (label, icon) = match hidden {
                true => ("Mostrar na biblioteca", IconName::Eye),
                false => ("Ocultar da biblioteca", IconName::EyeOff),
            };
            MenuItem::new(label).icon(icon).on_click(move |window, cx| {
                hide_from_library(owned, name.clone(), !hidden, window, cx);
            })
        });
        if in_library.is_some() || !hideable.is_empty() {
            menu = menu.separator();
        }
        menu = menu.when_some(in_library, Menu::item);
        // Unlike the library, an account forgets the game: it leaves every list of that account.
        hideable.into_iter().fold(menu, |menu, account| {
            let label = format!("Ocultar da conta {}", format::platform(account.platform));
            menu.item(
                MenuItem::new(label)
                    .icon(IconName::EyeOff)
                    .on_click(move |window, cx| set_hidden(&account, true, window, cx)),
            )
        })
    }
}
