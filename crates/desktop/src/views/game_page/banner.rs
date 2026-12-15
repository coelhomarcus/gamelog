//! The banner of a game with its logo over it, and placing the logo there: the nine places it can
//! take show on the banner itself, and what else can be done takes the line under it.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{LogoPlace, LogoPosition, PageArt};

use super::layout::{Room, centered};
use crate::{
    api::Subject,
    images::{self, ImageSize, Picture},
    shell::game_page_width,
    state::{AppState, Loaded, save_logo_place},
    theme::{self, TypeScale as _, color},
    views::{manage, tiles::PAGE_PADDING},
    widgets::{Soft as _, aspect_ratio, no_art, placeholder},
};

/// Height over width of the banners Steam and SteamGridDB have.
const SHAPE: f32 = 620. / 1920.;
/// The part of the height of the window the banner takes at most.
const SHARE: f32 = 0.42;
const MIN_HEIGHT: Pixels = px(240.);
/// What the logo has to itself at its usual size, as parts of the page and of the banner.
const LOGO_WIDTH: f32 = 0.36;
const LOGO_HEIGHT: f32 = 0.56;
/// Between the logo and the edges of the banner.
const MARGIN: Pixels = px(24.);
/// Of the button over the banner, which a logo at the top stays clear of.
const UNDER_BUTTON: Pixels = px(60.);
/// How much a click changes the size, in percent.
const SIZE_STEP: u8 = 10;
/// How far down the colours of the banner go, under it.
const GLOW: Pixels = px(280.);

/// What the banner of a game is drawn from.
pub(super) struct Art {
    pub(super) title: String,
    pub(super) steam_app: Option<i64>,
    /// The banner and the logo that count over those looked for.
    pub(super) hero: Option<String>,
    pub(super) logo: Option<String>,
    pub(super) place: Option<LogoPlace>,
    /// For a game with no banner anywhere: art made for something else, such as a screenshot.
    pub(super) stand_in: Option<String>,
    /// The stores have not said yet whether there is one.
    pub(super) is_stand_in_pending: bool,
    pub(super) cover: Option<String>,
}

impl Art {
    /// What was found for the game, or `None` while it is looked for.
    fn found(&self, cx: &App) -> Option<PageArt> {
        let key = (self.title.clone(), self.steam_app);
        match AppState::get(cx).page_art.get(&key) {
            Some(Loaded::Pending) => None,
            Some(Loaded::Ready(art)) => Some(art.clone()),
            Some(Loaded::Failed(_)) | None => Some(PageArt::default()),
        }
    }

    fn logo(&self, cx: &mut App) -> Logo {
        let url = match (&self.logo, self.found(cx)) {
            (Some(url), _) => Some(url.clone()),
            (None, Some(found)) => found.logo_url,
            (None, None) => return Logo::Loading,
        };
        match url.map(|url| images::picture(&url, ImageSize::Large, cx)) {
            Some(Picture::Ready(image)) => Logo::Ready(image),
            Some(Picture::Loading) => Logo::Loading,
            Some(Picture::Missing) | None => Logo::None,
        }
    }

    fn backdrop(&self, cx: &mut App) -> Backdrop {
        let found = self.found(cx);
        let is_looking = found.is_none();
        let sources = [
            (self.hero.clone(), false),
            (found.and_then(|art| art.hero_url), is_looking),
            (self.stand_in.clone(), self.is_stand_in_pending),
        ];
        for (url, is_pending) in sources {
            // The next one would only show to be replaced.
            if is_pending {
                return Backdrop::Loading;
            }
            let Some(url) = url else { continue };
            match images::picture(&url, ImageSize::Hero, cx) {
                Picture::Ready(image) => return Backdrop::Banner(image, url),
                Picture::Loading => return Backdrop::Loading,
                Picture::Missing => {}
            }
        }
        // Blurred, even an explicit cover the user keeps hidden is only colour.
        match (self.cover.as_deref()).map(|url| images::picture(url, ImageSize::Blur, cx)) {
            Some(Picture::Ready(image)) => Backdrop::Blur(image),
            Some(Picture::Loading) => Backdrop::Loading,
            Some(Picture::Missing) | None => Backdrop::None,
        }
    }
}

enum Logo {
    Loading,
    Ready(Arc<RenderImage>),
    /// The name of the game is written instead.
    None,
}

enum Backdrop {
    Loading,
    /// With its address.
    Banner(Arc<RenderImage>, String),
    /// The cover, which can fill any space.
    Blur(Arc<RenderImage>),
    None,
}

/// Only the window decides it. Taken from the image, the page would jump down as soon as it loaded.
pub(super) fn height(window: &Window, cx: &App) -> Pixels {
    (game_page_width(window, cx) * SHAPE)
        .min(window.viewport_size().height * SHARE)
        .max(MIN_HEIGHT)
        .round()
}

pub(super) fn render(
    subject: &Subject,
    art: &Art,
    placing: Option<LogoPlace>,
    has_button: bool,
    room: Room,
    window: &Window,
    cx: &mut App,
) -> Div {
    let black = color(theme::BACKGROUND);
    let width = game_page_width(window, cx);
    let height = height(window, cx);
    let backdrop = art.backdrop(cx);
    let is_loading = matches!(backdrop, Backdrop::Loading);
    let image = match backdrop {
        // As wide as the page. Of what does not fit, more is left out at the bottom: faces are up.
        Backdrop::Banner(image, _) => {
            let whole = (width / aspect_ratio(&image)).max(height);
            Some((image, whole, (height - whole) * 0.35))
        }
        Backdrop::Blur(image) => Some((image, height, px(0.))),
        Backdrop::Loading | Backdrop::None => None,
    };
    let logo = art.logo(cx);
    let is_named = matches!(logo, Logo::None);
    let place = placing.or(art.place).unwrap_or_default();
    let top = if has_button { UNDER_BUTTON } else { MARGIN };
    let name = match logo {
        Logo::Ready(image) => {
            let space = size(room.page - PAGE_PADDING * 2., height - MARGIN - top);
            let drawn = logo_size(aspect_ratio(&image), place.size, space);
            at(place.position, div().size_full().flex())
                .child(
                    img(image)
                        .flex_none()
                        .w(drawn.width)
                        .h(drawn.height)
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element()
        }
        Logo::Loading => div().into_any_element(),
        Logo::None => v_flex()
            .size_full()
            .justify_end()
            .child(
                div()
                    .text_step(theme::DISPLAY)
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(theme::STRONG))
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(art.title.clone()),
            )
            .into_any_element(),
    };
    div()
        .relative()
        .flex_none()
        .w_full()
        .h(height)
        .overflow_hidden()
        .bg(no_art())
        .when(is_loading, |this| {
            this.child(
                placeholder()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded_none(),
            )
        })
        .children(image.map(|(image, height, top)| {
            img(image)
                .absolute()
                .top(top)
                .left_0()
                .w_full()
                .h(height)
                .object_fit(ObjectFit::Cover)
        }))
        // A logo is drawn to stand out by itself. Written over the art, a name needs more.
        .child(div().absolute().inset_0().bg(linear_gradient(
            180.,
            linear_color_stop(black.opacity(0.), if is_named { 0.3 } else { 0.6 }),
            linear_color_stop(black.opacity(if is_named { 0.9 } else { 0.5 }), 1.),
        )))
        .child(
            div()
                .absolute()
                .inset_0()
                .child(centered(room).h_full().pt(top).pb(MARGIN).child(name)),
        )
        .children(placing.map(|place| spots(subject, place)))
}

/// As large as fits in its part of the banner, then as much larger or smaller as the user said, and
/// never out of the banner.
fn logo_size(ratio: f32, percent: u8, space: Size<Pixels>) -> Size<Pixels> {
    let scale = f32::from(percent) / 100.;
    let width = (space.width * LOGO_WIDTH).min(space.height * LOGO_HEIGHT * ratio) * scale;
    let width = width.min(space.width).min(space.height * ratio);
    size(width.round(), (width / ratio).round())
}

fn at(position: LogoPosition, area: Div) -> Div {
    use LogoPosition as P;
    let area = match position {
        P::TopLeft | P::Top | P::TopRight => area.items_start(),
        P::Left | P::Center | P::Right => area.items_center(),
        P::BottomLeft | P::Bottom | P::BottomRight => area.items_end(),
    };
    match position {
        P::TopLeft | P::Left | P::BottomLeft => area.justify_start(),
        P::Top | P::Center | P::Bottom => area.justify_center(),
        P::TopRight | P::Right | P::BottomRight => area.justify_end(),
    }
}

/// The places the logo can take, each a ninth of the banner to click on.
fn spots(subject: &Subject, place: LogoPlace) -> Div {
    let spot = |position: LogoPosition| {
        let is_here = position == place.position;
        let subject = subject.clone();
        at(position, div().flex_1().h_full().flex())
            .id(("logo-spot", position as usize))
            .p_3()
            .border_1()
            .border_color(white().opacity(0.12))
            .cursor_pointer()
            .hover(|this| this.bg(white().opacity(0.1)))
            .on_click(move |_, _, cx| move_logo(&subject, LogoPlace { position, ..place }, cx))
            .child(
                div()
                    .size(px(14.))
                    .rounded_full()
                    .border_2()
                    .border_color(white())
                    .bg(match is_here {
                        true => color(theme::ACCENT),
                        false => black().opacity(0.5),
                    }),
            )
    };
    v_flex()
        .absolute()
        .inset_0()
        .children(LogoPosition::ALL.chunks(3).map(|row| {
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .children(row.iter().map(|position| spot(*position)))
        }))
}

fn move_logo(subject: &Subject, place: LogoPlace, cx: &mut App) {
    AppState::global(cx).update(cx, |state, cx| {
        state.placing_logo = Some((subject.clone(), place));
        cx.notify();
    });
}

/// What takes the line under the banner while the logo is placed.
pub(super) fn controls(subject: Subject, place: LogoPlace) -> impl IntoElement {
    let resize = |id: &'static str, icon, label: &'static str, size: u8| {
        let subject = subject.clone();
        manage::square(Button::new(id), icon)
            .tooltip(label)
            .disabled(size == place.size)
            .on_click(move |_, _, cx| move_logo(&subject, LogoPlace { size, ..place }, cx))
    };
    let (least, most) = (*LogoPlace::SIZES.start(), *LogoPlace::SIZES.end());
    let smaller = place.size.saturating_sub(SIZE_STEP).max(least);
    let larger = place.size.saturating_add(SIZE_STEP).min(most);
    let smaller = resize("logo-smaller", IconName::Minus, "Menor", smaller);
    let larger = resize("logo-larger", IconName::Plus, "Maior", larger);
    let usual = subject.clone();
    h_flex()
        .size_full()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_step(theme::BODY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child("Ajustar logotipo"),
                )
                .child(
                    div()
                        .truncate()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child("Clique no banner para escolher o lugar."),
                ),
        )
        .child(smaller)
        .child(
            div()
                .flex_none()
                .w(px(44.))
                .text_center()
                .text_step(theme::CAPTION)
                .text_color(color(theme::STRONG))
                .child(format!("{}%", place.size)),
        )
        .child(larger)
        .child(
            Button::new("logo-usual")
                .soft()
                .label("Redefinir")
                .disabled(place == LogoPlace::default())
                .on_click(move |_, _, cx| move_logo(&usual, LogoPlace::default(), cx)),
        )
        .child(
            Button::new("logo-cancel")
                .soft()
                .label("Cancelar")
                .on_click(|_, _, cx| AppState::stop_placing_logo(cx)),
        )
        .child(
            Button::new("logo-save")
                .primary()
                .label("Salvar")
                .on_click(move |_, window, cx| save_logo_place(subject.clone(), place, window, cx)),
        )
}

/// The colours of the banner going on behind what is under it, as light that falls on the page.
pub(super) fn glow(art: &Art, window: &Window, cx: &mut App) -> Option<Div> {
    let image = match art.backdrop(cx) {
        Backdrop::Banner(_, url) => images::load(&url, ImageSize::Blur, cx)?,
        Backdrop::Blur(image) => image,
        Backdrop::Loading | Backdrop::None => return None,
    };
    let black = color(theme::BACKGROUND);
    Some(
        div()
            .absolute()
            .top(height(window, cx))
            .left_0()
            .right_0()
            .h(GLOW)
            .overflow_hidden()
            .child(
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(black.opacity(0.62), 0.),
                linear_color_stop(black, 1.),
            ))),
    )
}

#[cfg(test)]
mod tests {
    // Not all of it: the kit has a `test` of its own.
    use super::{Pixels, Size, logo_size, px, size};

    fn space() -> Size<Pixels> {
        size(px(1000.), px(300.))
    }

    #[test]
    fn a_logo_keeps_its_shape_and_fits_its_part() {
        // A wide one is held by the width, a tall one by the height.
        assert_eq!(logo_size(4., 100, space()), size(px(360.), px(90.)));
        assert_eq!(logo_size(1., 100, space()), size(px(168.), px(168.)));
        assert_eq!(logo_size(1., 50, space()), size(px(84.), px(84.)));
    }

    #[test]
    fn a_logo_never_leaves_the_banner() {
        assert_eq!(logo_size(1., 200, space()), size(px(300.), px(300.)));
    }
}
