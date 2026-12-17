//! Dialog to choose which box of a game to see: those of other systems and other countries, each with
//! its back, its spine and its front side by side, as the paper around it.

use gpui_kit::component::{WindowExt as _, h_flex, scroll::ScrollableElement as _, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{BoxArt, BoxImage};

use crate::{
    images::{self, Cache, ImageSize},
    state::{AppState, change},
    systems,
    theme::{self, TypeScale as _, color},
    widgets::{dialog_body_height, dialog_title, glass, open_dialog, placeholder},
};

const COLUMNS: f32 = 2.;
const GAP: Pixels = px(12.);
/// Of the three sides of each box, at most: wide ones are made lower to fit the card.
const SIDES: Pixels = px(190.);
/// Around the sides of a card: its padding (`p_3`) and its border, on both edges.
const TILE_INSET: Pixels = px(26.);
/// Between the back, the spine and the front.
const SIDE_GAP: Pixels = px(2.);

pub struct BoxPicker {
    game: i64,
    _state_changed: Subscription,
}

impl BoxPicker {
    pub fn open(game: i64, window: &mut Window, cx: &mut App) {
        let view = cx.new(|cx| Self {
            game,
            _state_changed: cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
        });
        open_dialog(window, cx, move |dialog, _, _| {
            dialog
                .title(dialog_title("Escolher caixa", None))
                .w(theme::DIALOG_LG)
                .centered()
                .child(view.clone())
        });
    }

    fn choose(&self, art: &BoxArt, window: &mut Window, cx: &mut App) {
        let data = AppState::get(cx).game(self.game).map(|game| &game.data);
        let Some(mut input) = data.cloned() else {
            return;
        };
        window.close_dialog(cx);
        input.box_art = Some(art.clone());
        let id = self.game;
        change(window, cx, "Caixa trocada", move |api| async move {
            api.update_game(id, input).await
        });
    }
}

impl Render for BoxPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let in_use = state.box_of(self.game).cloned();
        let shows_explicit = state.config.show_explicit_covers;
        let mut boxes = state.boxes_of(self.game).to_vec();
        // One chosen long ago may not be found any more.
        let is_found = |chosen: &BoxArt| boxes.iter().any(|art| art.is_same_box(chosen));
        if let Some(chosen) = in_use.clone().filter(|chosen| !is_found(chosen)) {
            boxes.insert(0, chosen);
        }
        boxes.retain(|art| shows_explicit || !is_explicit(art));
        let room = theme::DIALOG_LG - theme::DIALOG_FRAME - theme::SCROLL_GUTTER;
        let width = ((room - GAP * (COLUMNS - 1.)) / COLUMNS).floor();
        let tiles: Vec<_> = (boxes.into_iter().enumerate())
            .map(|(index, art)| {
                let is_in_use = in_use
                    .as_ref()
                    .is_some_and(|chosen| chosen.is_same_box(&art));
                glass(v_flex())
                    .id(("box", index))
                    .w(width)
                    .p_3()
                    .gap_2p5()
                    .items_center()
                    .rounded(theme::RADIUS_LG)
                    .cursor_pointer()
                    .when(is_in_use, |this| this.border_color(color(theme::PRIMARY)))
                    .hover(|this| this.opacity(0.85))
                    .child(sides(&art, SIDES, width - TILE_INSET, cx))
                    .child(
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child(name(&art)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose(&art, window, cx);
                    }))
            })
            .collect();
        v_flex()
            .max_h(dialog_body_height(px(700.), false, window))
            .pt_1()
            .overflow_y_scrollbar()
            .pr(theme::SCROLL_GUTTER)
            .child(h_flex().flex_none().flex_wrap().gap(GAP).children(tiles))
    }
}

pub fn is_explicit(art: &BoxArt) -> bool {
    let others = [&art.spine, &art.back].into_iter().flatten();
    art.front.explicit || others.into_iter().any(|side| side.explicit)
}

/// What tells a box from the others: its system, and where it was sold.
pub fn name(art: &BoxArt) -> String {
    let system = art.system.as_deref().map(|system| {
        systems::find(system)
            .map_or(system, |system| system.name)
            .to_owned()
    });
    let region = art.region.as_deref().map(|region| {
        let translated = match region {
            "North America" => "América do Norte",
            "South America" => "América do Sul",
            "United States" => "Estados Unidos",
            "World" => "Mundo",
            "Brazil" => "Brasil",
            "Europe" => "Europa",
            "United Kingdom" => "Reino Unido",
            "Japan" => "Japão",
            "Germany" => "Alemanha",
            "Spain" => "Espanha",
            "France" => "França",
            "Italy" => "Itália",
            "Australia" => "Austrália",
            "Russia" => "Rússia",
            "Korea" => "Coreia",
            "Asia" => "Ásia",
            "Canada" => "Canadá",
            "The Netherlands" => "Países Baixos",
            "Sweden" => "Suécia",
            "Finland" => "Finlândia",
            "Norway" => "Noruega",
            "Greece" => "Grécia",
            // China, Oceania and Hong Kong are the same in Portuguese.
            other => other,
        };
        translated.to_owned()
    });
    let source = uroboros_backend::integrations::box_source(art).map(str::to_owned);
    let parts: Vec<_> = [system, region, source].into_iter().flatten().collect();
    match parts.is_empty() {
        true => "VNDB".to_owned(),
        false => parts.join(" · "),
    }
}

/// The back, the spine and the front, as they go around the case. Those that were scanned.
///
/// They take `height` and are centred in `width`, whatever their shape: when side by side they would
/// be wider, they are made smaller together, so nothing moves when the images arrive.
pub fn sides(art: &BoxArt, height: Pixels, width: Pixels, cx: &mut App) -> Div {
    // As wide as most, until its shape is known.
    let mut shape =
        |side: &BoxImage, guess: f32| match images::cached_scan(&side.url, ImageSize::Large, cx)
            .or_else(|| Cache::Boxes.load(&side.url, ImageSize::Cover, cx))
        {
            Some(image) => {
                let size = image.size(0);
                let aspect = size.width.0 as f32 / size.height.0.max(1) as f32;
                (Some(image), aspect)
            }
            None => (None, guess),
        };
    let back = art.back.as_ref().map(|back| shape(back, 0.75));
    let spine = art.spine.as_ref().map(|spine| shape(spine, 0.08));
    let shapes: Vec<_> = [back, spine, Some(shape(&art.front, 0.75))]
        .into_iter()
        .flatten()
        .collect();
    let aspects: Vec<f32> = shapes.iter().map(|(_, aspect)| *aspect).collect();
    let fitted = px(fitted_height(
        &aspects,
        f32::from(SIDE_GAP),
        f32::from(height),
        f32::from(width),
    ));
    let sides = shapes.into_iter().map(|(image, aspect)| match image {
        Some(image) => div()
            .flex_none()
            .h(fitted)
            .w(fitted * aspect)
            .child(img(image).size_full().object_fit(ObjectFit::Fill))
            .into_any_element(),
        None => placeholder()
            .flex_none()
            .h(fitted)
            .w(fitted * aspect)
            .into_any_element(),
    });
    h_flex()
        .flex_none()
        .w(width)
        .h(height)
        .justify_center()
        .items_center()
        .gap(SIDE_GAP)
        .overflow_hidden()
        .children(sides)
}

/// The height at which sides of these shapes (width over height), `gap` apart, fit in `width`, but
/// never above `height`. The same for all of them, so none is cut or out of shape.
fn fitted_height(aspects: &[f32], gap: f32, height: f32, width: f32) -> f32 {
    let total: f32 = aspects.iter().map(|aspect| aspect.max(0.)).sum();
    if total <= 0. {
        return height;
    }
    let gaps = gap * aspects.len().saturating_sub(1) as f32;
    ((width - gaps).max(0.) / total).min(height)
}

#[cfg(test)]
mod tests {
    use super::fitted_height;

    const GAP: f32 = 2.;
    const HEIGHT: f32 = 190.;
    const WIDTH: f32 = 376.;

    /// How wide the sides take at the height they were given.
    fn spread(aspects: &[f32]) -> (f32, f32) {
        let height = fitted_height(aspects, GAP, HEIGHT, WIDTH);
        let widths: f32 = aspects.iter().map(|aspect| aspect * height).sum();
        (height, widths + GAP * (aspects.len() - 1) as f32)
    }

    #[test]
    fn an_upright_box_that_fits_keeps_its_height() {
        // A DVD case: back and front of 0.7, a spine of 0.07.
        let (height, width) = spread(&[0.7, 0.07, 0.7]);
        assert_eq!(height, HEIGHT);
        assert!(width <= WIDTH);
    }

    #[test]
    fn a_box_lying_down_is_made_lower_to_fit() {
        // A Super Nintendo box: back and front wider than tall, with its spine.
        let aspects = [1.38, 0.16, 1.38];
        let (height, width) = spread(&aspects);
        assert!(height < HEIGHT);
        assert!((width - WIDTH).abs() < 0.01, "{width}");
    }

    #[test]
    fn without_a_spine_the_two_faces_fit() {
        let (height, width) = spread(&[1.4, 1.4]);
        assert!(height < HEIGHT);
        assert!((width - WIDTH).abs() < 0.01, "{width}");
    }

    #[test]
    fn a_front_alone_keeps_its_height_or_fits() {
        assert_eq!(spread(&[0.75]).0, HEIGHT);
        let (height, width) = spread(&[2.5]);
        assert!(height < HEIGHT);
        assert!((width - WIDTH).abs() < 0.01, "{width}");
    }

    #[test]
    fn a_spine_scanned_lying_down_still_fits() {
        // Some spines come as a long strip, wider than tall.
        let (height, width) = spread(&[0.7, 7.0, 0.7]);
        assert!(height < HEIGHT);
        assert!((width - WIDTH).abs() < 0.01, "{width}");
    }

    #[test]
    fn nothing_odd_comes_out_of_odd_shapes() {
        assert_eq!(fitted_height(&[], GAP, HEIGHT, WIDTH), HEIGHT);
        assert_eq!(fitted_height(&[0.], GAP, HEIGHT, WIDTH), HEIGHT);
        assert_eq!(fitted_height(&[1., 1.], GAP, HEIGHT, 1.), 0.);
    }
}
