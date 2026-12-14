//! The right-click menu of a tile: the quick changes that do not need the page of the game.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{AddPlatformGame, GameStatus, Platform};

use crate::{
    format,
    playing::{self, Played},
    state::{AppState, add_to_catalogue, change, set_hidden},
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

    pub fn account(platform: Platform, external_id: String, game: Option<i64>) -> Self {
        Self {
            game,
            account: Some((platform, external_id)),
            ..Self::default()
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
        WithMenu {
            id,
            menu: self,
            build: Box::new(build),
        }
        .into_any_element()
    }

    pub fn build(
        &self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let state = AppState::get(cx);
        let game = self.game.and_then(|id| state.game(id)).cloned();
        let entry = self
            .playthrough
            .and_then(|id| state.library.finished.iter().find(|entry| entry.id == id))
            .cloned();
        let account = self.account.as_ref().and_then(|(platform, id)| {
            state
                .library
                .platform_games
                .iter()
                .find(|game| game.platform == *platform && game.external_id == *id)
                .cloned()
        });

        let mut menu = menu.min_w(px(200.));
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
            menu = menu.submenu_with_icon(
                Some(IconName::Layers.into()),
                "Situação",
                window,
                cx,
                move |menu, _, _| {
                    let item = |status: Option<GameStatus>| {
                        let label = status.map_or("Sem situação", format::status);
                        let id = game.id;
                        let mut input = game.data.clone();
                        input.status = status;
                        PopupMenuItem::new(label)
                            .checked(current == status)
                            .on_click(move |_, window, cx| {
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
                },
            );
        } else if let Some(account) = account.clone() {
            // Not in the catalogue yet: a status is what it enters with.
            menu = menu.submenu_with_icon(
                Some(IconName::Plus.into()),
                "Adicionar ao catálogo",
                window,
                cx,
                move |menu, _, _| {
                    GameStatus::ALL.into_iter().fold(menu, |menu, status| {
                        let request = AddPlatformGame {
                            platform: account.platform,
                            external_id: account.external_id.clone(),
                            game_id: None,
                            status: Some(status),
                        };
                        menu.item(PopupMenuItem::new(format::status(status)).on_click(
                            move |_, window, cx| {
                                add_to_catalogue(request.clone(), window, cx);
                            },
                        ))
                    })
                },
            );
        }

        // A rating belongs to a playthrough, so only the tile of one offers it. It changes that
        // playthrough because the user asked; no other entry is made or touched.
        if let Some(entry) = entry {
            let current = entry.data.rating;
            menu = menu.submenu_with_icon(
                Some(IconName::Star.into()),
                "Nota",
                window,
                cx,
                move |menu, _, _| {
                    let item = |rating: Option<u8>| {
                        let label = rating.map_or("Sem nota".to_owned(), |r| format!("{r} de 10"));
                        let id = entry.id;
                        let mut input = entry.data.clone();
                        input.rating = rating;
                        PopupMenuItem::new(label)
                            .checked(current == rating)
                            .on_click(move |_, window, cx| {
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
                },
            );
        }

        if let Some(game) = managed {
            menu = menu.submenu_with_icon(
                Some(IconName::Settings.into()),
                "Gerenciar",
                window,
                cx,
                move |menu, _, cx| manage::game_items(menu, &game, cx),
            );
        } else if let Some(account) = &account {
            menu = menu.when_some(manage::artwork_item(account), PopupMenu::item);
            menu = manage::installed_items(menu, account, cx);
        }

        if let Some(account) = account {
            let label = format!("Ocultar da conta {}", format::platform(account.platform));
            menu = menu.separator().item(
                PopupMenuItem::new(label)
                    .icon(IconName::EyeOff)
                    .on_click(move |_, window, cx| set_hidden(&account, true, window, cx)),
            );
        }
        menu
    }
}

#[derive(IntoElement)]
struct WithMenu {
    id: ElementId,
    menu: TileMenu,
    build: Box<dyn FnOnce(bool) -> Stateful<Div>>,
}

impl RenderOnce for WithMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The menu on screen, since one may replace another before that one says it closed.
        let key = SharedString::from(format!("menu-of-{:?}", self.id));
        let shown = window.use_keyed_state(key, cx, |_, _| None::<EntityId>);
        let is_open = shown.read(cx).is_some();
        let menu = self.menu;
        (self.build)(is_open).context_menu(move |popup, window, cx| {
            let popup = menu.build(popup, window, cx);
            if popup.is_empty() {
                return popup;
            }
            let id = cx.entity_id();
            shown.update(cx, |shown, cx| {
                *shown = Some(id);
                cx.notify();
            });
            let shown = shown.downgrade();
            cx.subscribe_self(move |_, _: &DismissEvent, cx| {
                shown
                    .update(cx, |shown, cx| {
                        if *shown == Some(id) {
                            *shown = None;
                            cx.notify();
                        }
                    })
                    .ok();
            })
            .detach();
            popup
        })
    }
}
