//! The stores a game comes to this computer from. One game may be in more than one account, and only
//! the user knows which one they want. A DLC of another store is not one of them: it is brought apart,
//! in "Conteúdo adicional" (`game_page::additions`).

use gpui_kit::assets::IconName;
use gpui_kit::component::{Selectable as _, button::Button, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Game, Platform, PlatformGame};

use crate::{
    format,
    menu::{Dropdown, Menu, MenuItem},
    owned,
    state::{AppState, install_on_steam},
    theme::{self, TypeScale as _, color},
    views::download_dialog::{DownloadDialog, Offer},
    widgets::{Soft as _, action_button, installing, platform_icon, play_button_large},
};

/// Where a game can be brought from.
pub struct Sources {
    /// What Steam would install, with the name the toast says.
    steam: Option<(i64, String)>,
    jast: Option<(PlatformGame, Offer)>,
}

impl Sources {
    /// Those of a game of the catalogue: every account it is linked to.
    pub fn of_game(game: &Game, state: &AppState) -> Self {
        let app = state.steam_app_of(game.id);
        Self::new(
            app.map(|app| (app, game.data.title.clone())),
            state.jast_game_of(game.id),
            state,
        )
    }

    /// Those of an account game out of the catalogue: its own account, and the other one when it
    /// has the same game.
    pub fn of_account(game: &PlatformGame, state: &AppState) -> Self {
        let twin = owned::twin_of(game, &state.library.platform_games);
        let on = |platform| {
            [Some(game), twin]
                .into_iter()
                .flatten()
                .find(|game| game.platform == platform)
        };
        let steam = on(Platform::Steam)
            .and_then(|game| Some((game.external_id.parse().ok()?, game.name.clone())));
        Self::new(steam, on(Platform::Jast), state)
    }

    fn new(steam: Option<(i64, String)>, jast: Option<&PlatformGame>, state: &AppState) -> Self {
        Self {
            steam: steam
                .filter(|(app, _)| !state.installed.contains_key(app) && state.can_install(*app)),
            jast: jast.and_then(|game| Some((game.clone(), Offer::of(game, state)?))),
        }
    }

    /// What brings the game here. With two stores to choose from, one button that asks which.
    pub fn buttons(self, cx: &App) -> Option<AnyElement> {
        match self {
            Self {
                steam: Some(steam),
                jast: Some((game, Offer::Choose)),
            } => Some({
                let button = action_button(installing(Button::new("download"), cx))
                    .w_full()
                    .icon(IconName::Download)
                    .label("Baixar")
                    .dropdown_caret(true);
                Dropdown::new(
                    "download",
                    move |is_open| button.selected(is_open),
                    move |_, _| {
                        let (app, name) = steam.clone();
                        let store = game.clone();
                        Menu::new()
                            .min_w(px(280.))
                            .item(option(Platform::Steam, name.clone()).on_click(
                                move |window, cx| install_on_steam(app, &name, window, cx),
                            ))
                            .item(option(Platform::Jast, game.name.clone()).on_click(
                                move |window, cx| DownloadDialog::open(store.clone(), window, cx),
                            ))
                    },
                )
                .w_full()
                .into_any_element()
            }),
            Self {
                steam: None,
                jast: None,
            } => None,
            // What came from JAST Store already has a button of its own to say how it is.
            Self { steam, jast } => Some(
                v_flex()
                    .gap_1p5()
                    .children(jast.map(|(game, offer)| {
                        match offer {
                            Offer::Play(played, _) => play_button_large("download", played, cx)
                                .w_full()
                                .into_any_element(),
                            _ => action_button(Button::new("download"))
                                .when(matches!(offer, Offer::Choose), |this| installing(this, cx))
                                .w_full()
                                .icon(offer.icon())
                                .label(offer.label())
                                .on_click(move |_, window, cx| offer.act(&game, window, cx))
                                .into_any_element(),
                        }
                    }))
                    .children(
                        steam.map(|steam| action_button(installing(install(steam), cx)).w_full()),
                    )
                    .into_any_element(),
            ),
        }
    }

    /// What there still is to bring of a game that can be played already: the patches and extras of
    /// JAST Store come apart from it, and a patch that opens by itself is not the game of Steam.
    pub fn beside_play(self) -> Vec<Button> {
        let Some((game, _)) = self.jast else {
            return vec![];
        };
        let files = Button::new("store-files")
            .soft()
            .w_full()
            .icon(IconName::Download)
            .label("Arquivos da JAST Store")
            .on_click(move |_, window, cx| DownloadDialog::open(game.clone(), window, cx));
        let steam = self.steam.map(|steam| install(steam).soft().w_full());
        std::iter::once(files).chain(steam).collect()
    }

    /// The same for the menu of a tile, where each store is a line.
    pub fn add_to(self, menu: Menu) -> Menu {
        if self.steam.is_none() && self.jast.is_none() {
            return menu;
        }
        let has_both = self.steam.is_some();
        menu.when_some(self.steam, |menu, (app, name)| {
            menu.item(
                MenuItem::new("Instalar na Steam")
                    .icon(IconName::Download)
                    .on_click(move |window, cx| install_on_steam(app, &name, window, cx)),
            )
        })
        .when_some(self.jast, |menu, (game, offer)| {
            let label = match offer {
                Offer::Choose if has_both => "Baixar da JAST Store".to_owned(),
                _ => offer.label(),
            };
            menu.item(
                MenuItem::new(label)
                    .icon(offer.icon())
                    .on_click(move |window, cx| offer.act(&game, window, cx)),
            )
        })
        .separator()
    }
}

fn install((app, name): (i64, String)) -> Button {
    Button::new("install")
        .icon(IconName::Download)
        .label("Instalar na Steam")
        .on_click(move |_, window, cx| install_on_steam(app, &name, window, cx))
}

/// A store to choose, over the name it sells the game by: that is what tells a DLC from the game.
fn option(platform: Platform, name: String) -> MenuItem {
    let name = SharedString::from(name);
    // The menu would draw an icon of its own at the size of a check mark, too small for a logo.
    MenuItem::element(move |_, _| {
        h_flex()
            .py_1()
            .gap_3()
            .child(platform_icon(platform).size_5())
            .child(
                v_flex().child(format::platform(platform)).child(
                    div()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(name.clone()),
                ),
            )
    })
}
