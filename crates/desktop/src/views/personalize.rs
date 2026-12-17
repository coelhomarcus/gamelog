//! The art of a game, laid out as Steam lays out its own: each kind of image in a row, with what it
//! is for, the one in use, and the buttons that change it or take it back.
//!
//! What the rows show is read from the state every time they are drawn, so an image chosen in the
//! picker, which opens over this dialog, shows here as soon as it is saved.

use crate::widgets::Button;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{ArtworkKind, GameInput};

use crate::{
    images::{Cache, ImageSize},
    state::{AppState, change},
    theme::{self, TypeScale as _, color},
    views::{
        artwork_picker::ArtworkPicker,
        box_picker::{self, BoxPicker},
    },
    widgets::{Glassy as _, Shape, artwork, dialog_title, glass, open_dialog, whole},
};

const CHANGED: &str = "Imagem trocada";
const NONE_CHOSEN: &str = "Nenhum escolhido.";
/// Of the preview of the cover, and of the wider ones of the background and the logo. The three rows
/// fit a window of the usual height without scrolling.
const COVER: Pixels = px(92.);
const WIDE: Pixels = px(264.);
/// Height of the preview of the box.
const BOX: Pixels = px(128.);

pub struct Personalize {
    /// Whose art it is, by id: the rest is read from the state.
    game: i64,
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
    pub fn open_game(game: i64, window: &mut Window, cx: &mut App) {
        let view = cx.new(|_| Self { game });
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
        let id = self.game;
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
            ArtworkKind::Cover => {
                // The cover of the store the game is linked to, as Steam goes back to its own.
                let store = (state.platform_games_of(id))
                    .find_map(|game| Some((game.cover()?.to_owned(), game.cover_explicit())))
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

    fn title(&self, cx: &App) -> String {
        let state = AppState::get(cx);
        (state.game(self.game))
            .map(|game| game.data.title.clone())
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
            ArtworkKind::Cover => (
                "Capa",
                "Aparece nas estantes, no Backlog e nas listas. Tamanho ideal: 600 × 900 px.",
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
        Some(row(id, label, about, preview, art.change, art.reset))
    }

    /// Only of a game that was sold in one.
    fn box_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (id, state) = (self.game, AppState::get(cx));
        let art = state.box_of(id)?.clone();
        let is_hidden = box_picker::is_explicit(&art) && !state.config.show_explicit_covers;
        let data = state.game(id)?.data.clone();
        let is_chosen = data.box_art.is_some();
        let preview = match is_hidden {
            true => empty("Conteúdo explícito.", WIDE, BOX),
            false => box_picker::sides(&art, BOX, WIDE, cx).into_any_element(),
        };
        Some(row(
            3,
            "Caixa",
            "Aparece em “Ver caixa”, na página do jogo. As artes são das caixas originais, do \
             LaunchBox Games Database, do VNDB ou do GameTDB.",
            preview,
            Rc::new(move |window, cx| BoxPicker::open(id, window, cx)),
            is_chosen.then(|| update(id, data, |input| input.box_art = None)),
        ))
    }
}

fn row(
    id: usize,
    label: &'static str,
    about: &'static str,
    preview: AnyElement,
    change: Act,
    reset: Option<Act>,
) -> Div {
    let buttons = h_flex()
        .flex_none()
        .gap_2()
        .child(
            Button::new(("change", id))
                .glassy()
                .label("Alterar")
                .on_click(move |_, window, cx| change(window, cx)),
        )
        .child(
            Button::new(("reset", id))
                .glassy()
                .label("Redefinir")
                .disabled(reset.is_none())
                .on_click(move |_, window, cx| {
                    if let Some(reset) = &reset {
                        reset(window, cx);
                    }
                }),
        );
    glass(h_flex())
        .items_start()
        .gap_5()
        .p_4()
        .rounded(theme::RADIUS_LG)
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
        .child(buttons)
}

impl Render for Personalize {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .pt_1()
            .gap_3()
            .children(self.row(ArtworkKind::Cover, cx))
            .children(self.row(ArtworkKind::Hero, cx))
            .children(self.row(ArtworkKind::Logo, cx))
            .children(self.box_row(cx))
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
        .children(Cache::Banners.load(url, ImageSize::Cover, cx).map(|image| {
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
        .children(
            Cache::Logos
                .load(url, ImageSize::Cover, cx)
                .map(|image| whole(image, px(12.))),
        )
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
