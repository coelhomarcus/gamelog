//! The art of a game, laid out as Steam lays out its own: each kind of image in a row, with what it
//! is for, the one in use, and the buttons that change it or take it back.
//!
//! What the rows show is read from the state every time they are drawn, so an image chosen in the
//! picker, which opens over this dialog, shows here as soon as it is saved.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Icon, button::Button, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AccountArtwork, ArtworkKind, ChosenArtwork, GameInput, Platform, PlatformGame,
};

use crate::{
    images::{self, ImageSize},
    state::{AppState, change},
    theme::{self, TypeScale as _, color},
    views::artwork_picker::ArtworkPicker,
    widgets::{Shape, Soft as _, artwork, dialog_title, open_dialog, whole},
};

const CHANGED: &str = "Imagem trocada";
const NONE_CHOSEN: &str = "Nenhum escolhido.";
/// Of the preview of the cover, and of the wider ones of the background and the logo. The three rows
/// fit a window of the usual height without scrolling.
const COVER: Pixels = px(92.);
const WIDE: Pixels = px(264.);

/// Whose art it is, by id: the rest is read from the state.
#[derive(Clone)]
enum Target {
    Game(i64),
    /// A game of the library that is not in the catalogue.
    Account(Platform, String),
}

pub struct Personalize {
    target: Target,
}

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A row as the state has it now.
struct Art {
    /// The one chosen, or else what the page shows by itself.
    url: Option<String>,
    explicit: bool,
    /// What the page shows when there is none.
    missing: &'static str,
    change: Act,
    /// Back to the image of the store, or to none, when another was chosen.
    reset: Option<Act>,
}

impl Personalize {
    pub fn open_game(game_id: i64, window: &mut Window, cx: &mut App) {
        Self::open(Target::Game(game_id), window, cx);
    }

    pub fn open_account(game: &PlatformGame, window: &mut Window, cx: &mut App) {
        let target = Target::Account(game.platform, game.external_id.clone());
        Self::open(target, window, cx);
    }

    fn open(target: Target, window: &mut Window, cx: &mut App) {
        let view = cx.new(|_| Self { target });
        open_dialog(window, cx, move |dialog, _, _| {
            dialog
                .title(dialog_title("Personalização", None))
                .w(theme::DIALOG_MD)
                .centered()
                .child(view.clone())
        });
    }

    fn art(&self, kind: ArtworkKind, cx: &App) -> Option<Art> {
        let state = AppState::get(cx);
        match &self.target {
            Target::Game(id) => {
                let id = *id;
                let game = state.game(id)?;
                let data = game.data.clone();
                let found = state.art_found(&data.title, state.steam_app_of(id));
                let edit = data.clone();
                let change: Act = Rc::new(move |window, cx| {
                    ArtworkPicker::open(id, edit.clone(), kind, window, cx);
                });
                Some(match kind {
                    ArtworkKind::Hero => Art {
                        url: data.hero_url.clone().or(found.hero_url),
                        explicit: false,
                        missing: NONE_CHOSEN,
                        change,
                        reset: data
                            .hero_url
                            .is_some()
                            .then(|| update(id, data.clone(), |input| input.hero_url = None)),
                    },
                    ArtworkKind::Logo => Art {
                        url: data.logo_url.clone().or(found.logo_url),
                        explicit: false,
                        missing: NONE_CHOSEN,
                        change,
                        reset: data
                            .logo_url
                            .is_some()
                            .then(|| update(id, data.clone(), |input| input.logo_url = None)),
                    },
                    _ => {
                        // The cover of the store the game is linked to, as Steam goes back to its own.
                        let store = (state.platform_games_of(id))
                            .find_map(|game| {
                                Some((game.cover()?.to_owned(), game.cover_explicit()))
                            })
                            .filter(|(url, _)| data.cover_url.as_deref() != Some(url.as_str()));
                        Art {
                            url: data.cover_url.clone(),
                            explicit: data.cover_explicit,
                            missing: "Sem capa.",
                            change,
                            reset: store.map(|(url, explicit)| {
                                update(id, data.clone(), move |input| {
                                    input.cover_url = Some(url.clone());
                                    input.cover_explicit = explicit;
                                })
                            }),
                        }
                    }
                })
            }
            Target::Account(platform, external_id) => {
                let game = (state.library.platform_games.iter())
                    .find(|game| game.platform == *platform && game.external_id == *external_id)?
                    .clone();
                let chosen = game.artwork.clone();
                let app = (*platform == Platform::Steam)
                    .then(|| external_id.parse().ok())
                    .flatten();
                let found = state.art_found(&game.name, app);
                let picked = game.clone();
                let change: Act = Rc::new(move |window, cx| {
                    ArtworkPicker::open_account(picked.clone(), kind, window, cx);
                });
                Some(match kind {
                    ArtworkKind::Hero => Art {
                        url: chosen.hero_url.clone().or(found.hero_url),
                        explicit: false,
                        missing: NONE_CHOSEN,
                        change,
                        reset: chosen.hero_url.is_some().then(|| {
                            give(
                                &game,
                                ChosenArtwork {
                                    hero_url: None,
                                    ..chosen.clone()
                                },
                            )
                        }),
                    },
                    ArtworkKind::Logo => Art {
                        url: chosen.logo_url.clone().or(found.logo_url),
                        explicit: false,
                        missing: NONE_CHOSEN,
                        change,
                        reset: chosen.logo_url.is_some().then(|| {
                            give(
                                &game,
                                ChosenArtwork {
                                    logo_url: None,
                                    ..chosen.clone()
                                },
                            )
                        }),
                    },
                    _ => Art {
                        url: game.cover().map(str::to_owned),
                        explicit: game.cover_explicit(),
                        missing: "Sem capa.",
                        change,
                        reset: chosen.cover_url.is_some().then(|| {
                            give(
                                &game,
                                ChosenArtwork {
                                    cover_url: None,
                                    cover_explicit: false,
                                    ..chosen.clone()
                                },
                            )
                        }),
                    },
                })
            }
        }
    }

    fn title(&self, cx: &App) -> String {
        let state = AppState::get(cx);
        match &self.target {
            Target::Game(id) => state.game(*id).map(|game| game.data.title.clone()),
            Target::Account(platform, external_id) => (state.library.platform_games.iter())
                .find(|game| game.platform == *platform && game.external_id == *external_id)
                .map(|game| game.name.clone()),
        }
        .unwrap_or_default()
    }

    fn row(&self, kind: ArtworkKind, cx: &mut Context<Self>) -> Option<Div> {
        let art = self.art(kind, cx)?;
        let (label, about, id) = match kind {
            ArtworkKind::Hero => (
                "Fundo",
                "Aparece no alto da página do jogo, atrás do logotipo. Tamanho ideal: 3840 × 1240 px.",
                1_usize,
            ),
            ArtworkKind::Logo => (
                "Logotipo",
                "Aparece sobre o fundo, no lugar do nome do jogo. Para mudar de lugar ou de \
                 tamanho, use “Ajustar logotipo” na página do jogo.",
                2_usize,
            ),
            _ => (
                "Capa",
                "Aparece nas estantes, no Diário e nas listas. Tamanho ideal: 600 × 900 px.",
                0_usize,
            ),
        };
        let title = self.title(cx);
        let preview = match (kind, &art.url) {
            (ArtworkKind::Hero, Some(url)) => banner(url, cx).into_any_element(),
            (ArtworkKind::Logo, Some(url)) => logo(url, cx).into_any_element(),
            (ArtworkKind::Hero | ArtworkKind::Logo, None) => {
                empty(art.missing, WIDE, WIDE * BANNER)
            }
            (_, Some(url)) => {
                artwork(&title, Some(url), art.explicit, Shape::Tall, COVER, cx).into_any_element()
            }
            (_, None) => empty(art.missing, COVER, Shape::Tall.height(COVER)),
        };
        let (change, reset) = (art.change.clone(), art.reset.clone());
        let buttons = h_flex()
            .flex_none()
            .gap_2()
            .child(
                Button::new(("change", id))
                    .soft()
                    .label("Alterar")
                    .on_click(move |_, window, cx| change(window, cx)),
            )
            .child(
                Button::new(("reset", id))
                    .soft()
                    .label("Redefinir")
                    .disabled(reset.is_none())
                    .on_click(move |_, window, cx| {
                        if let Some(reset) = &reset {
                            reset(window, cx);
                        }
                    }),
            );
        Some(
            h_flex()
                .items_start()
                .gap_5()
                .p_4()
                .rounded(theme::RADIUS_LG)
                .bg(color(theme::RAISED))
                .child(
                    v_flex()
                        .flex_none()
                        .gap_2p5()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(label),
                        )
                        .child(preview),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .self_center()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(about),
                )
                .child(buttons),
        )
    }
}

impl Render for Personalize {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .pt_1()
            .gap_3()
            .children(self.row(ArtworkKind::Cover, cx))
            .children(self.row(ArtworkKind::Hero, cx))
            .children(self.row(ArtworkKind::Logo, cx))
    }
}

/// Height of the preview of a background for its width: the proportions of the heroes of
/// SteamGridDB, 3840 × 1240.
const BANNER: f32 = 1240. / 3840.;

fn banner(url: &str, cx: &mut App) -> Div {
    let width = WIDE;
    div()
        .relative()
        .flex_none()
        .w(width)
        .h(width * BANNER)
        .rounded(theme::RADIUS)
        .overflow_hidden()
        .bg(color(theme::BACKGROUND))
        .children(images::load(url, ImageSize::Cover, cx).map(|image| {
            img(image)
                .absolute()
                .inset_0()
                .size_full()
                .rounded(theme::RADIUS)
                .object_fit(ObjectFit::Cover)
        }))
}

/// Whole, over the darkest of the theme: most logos are white.
fn logo(url: &str, cx: &mut App) -> Div {
    let width = WIDE;
    div()
        .relative()
        .flex_none()
        .w(width)
        .h(width * BANNER)
        .rounded(theme::RADIUS)
        .bg(color(theme::BACKGROUND))
        .children(images::load(url, ImageSize::Cover, cx).map(|image| whole(image, px(12.))))
}

fn empty(text: &'static str, width: Pixels, height: Pixels) -> AnyElement {
    v_flex()
        .flex_none()
        .w(width)
        .h(height)
        .p_3()
        .gap_2()
        .items_center()
        .justify_center()
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(color(theme::BORDER))
        .text_step(theme::LABEL)
        .text_center()
        .text_color(color(theme::MUTED))
        .child(Icon::new(IconName::ImageOff).size_5())
        .child(text)
        .into_any_element()
}

fn update(id: i64, data: GameInput, edit: impl Fn(&mut GameInput) + 'static) -> Act {
    Rc::new(move |window, cx| {
        let mut input = data.clone();
        edit(&mut input);
        change(window, cx, CHANGED, move |api| async move {
            api.update_game(id, input).await
        });
    })
}

fn give(game: &PlatformGame, artwork: ChosenArtwork) -> Act {
    let request = AccountArtwork {
        platform: game.platform,
        external_id: game.external_id.clone(),
        artwork,
    };
    Rc::new(move |window, cx| {
        let request = request.clone();
        change(window, cx, CHANGED, move |api| async move {
            api.set_account_artwork(request).await
        });
    })
}
