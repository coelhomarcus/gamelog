//! Dialog to choose which box of a game to see: those of other systems and other countries, each with
//! its back, its spine and its front side by side, as the paper around it.

use gpui_kit::component::{WindowExt as _, h_flex, scroll::ScrollableElement as _, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{BoxArt, BoxImage};

use crate::{
    images::{self, ImageSize},
    state::{AppState, change},
    systems,
    theme::{self, TypeScale as _, color},
    widgets::{dialog_body_height, dialog_title, glass, open_dialog, placeholder},
};

const COLUMNS: f32 = 2.;
const GAP: Pixels = px(12.);
/// Of the three sides of each box.
const SIDES: Pixels = px(190.);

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
        if let Some(chosen) = in_use.clone().filter(|chosen| !boxes.contains(chosen)) {
            boxes.insert(0, chosen);
        }
        boxes.retain(|art| shows_explicit || !is_explicit(art));
        let room = theme::DIALOG_LG - theme::DIALOG_FRAME - theme::SCROLL_GUTTER;
        let width = ((room - GAP * (COLUMNS - 1.)) / COLUMNS).floor();
        let tiles: Vec<_> = (boxes.into_iter().enumerate())
            .map(|(index, art)| {
                let is_in_use = in_use.as_ref() == Some(&art);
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
                    .child(sides(&art, SIDES, cx))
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
    let parts: Vec<_> = [system, region].into_iter().flatten().collect();
    match parts.is_empty() {
        true => "VNDB".to_owned(),
        false => parts.join(" · "),
    }
}

/// The back, the spine and the front, as they go around the case. Those that were scanned.
pub fn sides(art: &BoxArt, height: Pixels, cx: &mut App) -> Div {
    let mut side = |side: &BoxImage, guess: f32| {
        match images::load(&side.url, ImageSize::Cover, cx) {
            Some(image) => {
                let size = image.size(0);
                let aspect = size.width.0 as f32 / size.height.0.max(1) as f32;
                div()
                    .flex_none()
                    .h(height)
                    .w(height * aspect)
                    .child(img(image).size_full().object_fit(ObjectFit::Fill))
                    .into_any_element()
            }
            // As wide as most, until its shape is known.
            None => placeholder()
                .flex_none()
                .h(height)
                .w(height * guess)
                .into_any_element(),
        }
    };
    let back = art.back.as_ref().map(|back| side(back, 0.75));
    let spine = art.spine.as_ref().map(|spine| side(spine, 0.08));
    let front = side(&art.front, 0.75);
    h_flex()
        .flex_none()
        .h(height)
        .gap(px(2.))
        .overflow_hidden()
        .children(back)
        .children(spine)
        .child(front)
}
