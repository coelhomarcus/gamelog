//! The right-click menu of a tile: the quick changes that do not need the page of the game.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{AddPlatformGame, GameStatus, Platform};

use crate::{
    format,
    state::{
        AppState, add_to_catalogue, change, install_on_steam, play, play_on_steam, set_hidden,
    },
    views::download_dialog::Offer,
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

    pub fn is_empty(&self) -> bool {
        self.game.is_none() && self.account.is_none()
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
        // The Steam app the tile stands for, through the catalogue or straight from the account.
        let steam = game
            .as_ref()
            .and_then(|game| Some((state.steam_app_of(game.id)?, game.data.title.clone())))
            .or_else(|| {
                let account = account.as_ref().filter(|a| a.platform == Platform::Steam)?;
                Some((account.external_id.parse().ok()?, account.name.clone()))
            });
        let store = match &game {
            Some(game) => state.jast_game_of(game.id).cloned(),
            None => account.clone(),
        };
        let offer = store.and_then(|store| Some((Offer::of(&store, state)?, store)));
        if let Some(id) = game
            .as_ref()
            .map(|game| game.id)
            .filter(|id| state.can_play(*id))
        {
            menu = menu
                .item(
                    PopupMenuItem::new("Jogar")
                        .icon(IconName::Play)
                        .on_click(move |_, window, cx| play(id, window, cx)),
                )
                .separator();
        } else if let Some((offer, store)) = offer {
            menu = menu
                .item(
                    PopupMenuItem::new(offer.label())
                        .icon(offer.icon())
                        .on_click(move |_, window, cx| offer.act(&store, window, cx)),
                )
                .separator();
        } else if let Some((app_id, name)) = steam {
            if state.installed.contains_key(&app_id) {
                menu = menu
                    .item(
                        PopupMenuItem::new("Jogar").icon(IconName::Play).on_click(
                            move |_, window, cx| play_on_steam(app_id, &name, window, cx),
                        ),
                    )
                    .separator();
            } else if state.can_install(app_id) {
                menu = menu
                    .item(
                        PopupMenuItem::new("Instalar na Steam")
                            .icon(IconName::Download)
                            .on_click(move |_, window, cx| {
                                install_on_steam(app_id, &name, window, cx);
                            }),
                    )
                    .separator();
            }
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
