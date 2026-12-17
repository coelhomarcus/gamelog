//! The banner of a game with its logo over it, and placing the logo there: the nine places it can
//! take show on the banner itself, and what else can be done takes the line under it.

use crate::widgets::Button;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{LogoPlace, LogoPosition, PageArt};

use super::layout::{Room, centered};
use crate::{
    api::Subject,
    images::{Cache, ImageSize, Picture},
    shell::game_page_width,
    state::{AppState, Loaded, save_logo_place},
    theme::{self, TypeScale as _, color},
    views::{manage, tiles::PAGE_PADDING},
    widgets::{Glassy as _, aspect_ratio, no_art, placeholder},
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
/// How much a click changes the size, in percent.
const SIZE_STEP: u8 = 10;
/// How far down the colours of the banner go, under it.
const GLOW: Pixels = px(640.);
/// Of what does not fit of a banner, the part left out at the top: faces are up. A blurred cover is
/// only colour, and is centred.
const BANNER_SHIFT: f32 = 0.35;
const BLUR_SHIFT: f32 = 0.5;
/// The part of the banner, from the bottom, whose colours the glow stretches under it.
const STRIP: f32 = 0.2;
/// How dark the band under the banner is, where the shelf of the game and its facts are: as Steam has it, a dark
/// glass over the colours of the art.
const GLASS: f32 = 0.6;
/// How dark the colours are where the glow under that band starts, and halfway down, where it
/// starts to end in the page: the cards of glass in between have colour behind them.
const UNDER_GLASS: f32 = 0.72;
const HALFWAY: f32 = 0.8;
/// How dark the bottom of the art is under a name written over it, which a logo does not need.
const UNDER_NAME: f32 = 0.6;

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
        match url.map(|url| Cache::Logos.picture(&url, ImageSize::Large, cx)) {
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
            match Cache::Banners.picture(&url, ImageSize::Hero, cx) {
                Picture::Ready(image) => return Backdrop::Banner(image, url),
                Picture::Loading => return Backdrop::Loading,
                Picture::Missing => {}
            }
        }
        // Blurred, even an explicit cover the user keeps hidden is only colour.
        match (self.cover.as_deref()).map(|url| Cache::Covers.picture(url, ImageSize::Blur, cx)) {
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
pub(crate) fn height(window: &Window, cx: &App) -> Pixels {
    (game_page_width(window, cx) * SHAPE)
        .min(window.viewport_size().height * SHARE)
        .max(MIN_HEIGHT)
        .round()
}

pub(super) fn render(
    subject: &Subject,
    art: &Art,
    placing: Option<LogoPlace>,
    room: Room,
    scrolled: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let width = game_page_width(window, cx);
    let height = height(window, cx);
    let backdrop = art.backdrop(cx);
    let is_loading = matches!(backdrop, Backdrop::Loading);
    let image = match backdrop {
        Backdrop::Banner(image, _) => {
            let lies = lay(aspect_ratio(&image), width, height, BANNER_SHIFT);
            Some((image, lies))
        }
        Backdrop::Blur(image) => {
            let lies = lay(aspect_ratio(&image), width, height, BLUR_SHIFT);
            Some((image, lies))
        }
        Backdrop::Loading | Backdrop::None => None,
    };
    let logo = art.logo(cx);
    let parallax = if cx.reduce_motion() || placing.is_some() {
        px(0.)
    } else {
        scrolled.clamp(px(0.), height) * 0.16
    };
    let fade = |image: &RenderImage, window: &Window, cx: &App| {
        let t = crate::images::arrival(image, cx);
        if t < 1. {
            window.request_animation_frame();
        }
        t
    };
    let is_named = matches!(logo, Logo::None) && image.is_some();
    let place = placing.or(art.place).unwrap_or_default();
    let name = match logo {
        Logo::Ready(image) => {
            let space = size(room.page - PAGE_PADDING * 2., height - MARGIN * 2.);
            let drawn = logo_size(aspect_ratio(&image), place.size, space);
            let alpha = fade(&image, window, cx);
            let mut animated = |name: &'static str, dimension: Pixels| {
                if cx.reduce_motion() {
                    dimension
                } else {
                    px(crate::motion::value(
                        name,
                        dimension.into(),
                        crate::motion::MEDIUM,
                        window,
                        cx,
                    ))
                }
            };
            let position = logo_origin(place.position, space, drawn);
            let x = animated("logo-x", position.x);
            let y = animated("logo-y", position.y);
            let drawn = size(
                animated("logo-width", drawn.width),
                animated("logo-height", drawn.height),
            );
            div()
                .relative()
                .size_full()
                .opacity(alpha)
                .child(
                    img(image)
                        .absolute()
                        .top(y)
                        .left(x)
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
        .children(image.map(|(image, (whole, top))| {
            let t = fade(&image, window, cx);
            let bounds = (whole, (top + parallax).min(px(0.)));
            div()
                .absolute()
                .inset_0()
                .when(t < 1., |el| {
                    el.children(
                        crate::images::preview(&image, cx)
                            .map(|img_data| laid(img(img_data).opacity(1. - t * t), bounds)),
                    )
                })
                .child(laid(img(image).opacity(t), bounds))
        }))
        .when(is_named, |this| {
            let black = color(theme::BACKGROUND);
            this.child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(black.opacity(0.), 0.4),
                linear_color_stop(black.opacity(UNDER_NAME), 1.),
            )))
        })
        .child(
            div().absolute().inset_0().child(
                centered(room)
                    .relative()
                    .top(parallax * 0.45)
                    .opacity(1. - parallax / height)
                    .h_full()
                    .py(MARGIN)
                    .child(name),
            ),
        )
        .children(placing.map(|place| spots(subject, place)))
}

/// How the art lies under a banner of `width` and `height`: as wide as the page, and as tall as its
/// shape makes it, but never shorter than the banner. `shift` is the part of what does not fit that
/// is left out at the top. Gives its height and where its top is, over the banner's.
fn lay(ratio: f32, width: Pixels, height: Pixels, shift: f32) -> (Pixels, Pixels) {
    let whole = (width / ratio).max(height);
    (whole, (height - whole) * shift)
}

fn laid(image: Img, (whole, top): (Pixels, Pixels)) -> Img {
    image
        .absolute()
        .top(top)
        .left_0()
        .w_full()
        .h(whole)
        .object_fit(ObjectFit::Cover)
}

/// As large as fits in its part of the banner, then as much larger or smaller as the user said, and
/// never out of the banner.
fn logo_size(ratio: f32, percent: u8, space: Size<Pixels>) -> Size<Pixels> {
    let scale = f32::from(percent) / 100.;
    let width = (space.width * LOGO_WIDTH).min(space.height * LOGO_HEIGHT * ratio) * scale;
    let width = width.min(space.width).min(space.height * ratio);
    size(width.round(), (width / ratio).round())
}

fn logo_origin(position: LogoPosition, space: Size<Pixels>, drawn: Size<Pixels>) -> Point<Pixels> {
    use LogoPosition as P;
    let x = match position {
        P::TopLeft | P::Left | P::BottomLeft => 0.,
        P::Top | P::Center | P::Bottom => 0.5,
        _ => 1.,
    };
    let y = match position {
        P::TopLeft | P::Top | P::TopRight => 0.,
        P::Left | P::Center | P::Right => 0.5,
        _ => 1.,
    };
    point(
        (space.width - drawn.width) * x,
        (space.height - drawn.height) * y,
    )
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
                .glassy()
                .label("Redefinir")
                .disabled(place == LogoPlace::default())
                .on_click(move |_, _, cx| move_logo(&usual, LogoPlace::default(), cx)),
        )
        .child(
            Button::new("logo-cancel")
                .glassy()
                .label("Cancelar")
                .on_click(|_, _, cx| AppState::stop_placing_logo(cx)),
        )
        .child(
            Button::new("logo-save")
                .accented()
                .label("Salvar")
                .on_click(move |_, window, cx| save_logo_place(subject.clone(), place, window, cx)),
        )
}

/// The colours of the banner going on under it, as Steam has them: behind the band of the shelf
/// (`bar` tall) under a dark glass, then fading into the page. The last strip of the art is stretched down,
/// so they go on from where the banner ends.
pub(super) fn glow(art: &Art, bar: Pixels, window: &Window, cx: &mut App) -> Option<Div> {
    let (image, shift) = match art.backdrop(cx) {
        Backdrop::Banner(_, url) => (
            Cache::Banners.load(&url, ImageSize::Blur, cx)?,
            BANNER_SHIFT,
        ),
        Backdrop::Blur(image) => (image, BLUR_SHIFT),
        Backdrop::Loading | Backdrop::None => return None,
    };
    let height = height(window, cx);
    let (whole, top) = lay(
        aspect_ratio(&image),
        game_page_width(window, cx),
        height,
        shift,
    );
    let strip = height * STRIP;
    let stretch = (bar + GLOW) / strip;
    let black = color(theme::BACKGROUND);
    Some(
        div()
            .absolute()
            .top(height)
            .left_0()
            .right_0()
            .h(bar + GLOW)
            .overflow_hidden()
            .child(
                img(image)
                    .absolute()
                    .top((top - (height - strip)) * stretch)
                    .left_0()
                    .w_full()
                    .h(whole * stretch)
                    .object_fit(ObjectFit::Fill),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(bar)
                    .bg(black.opacity(GLASS)),
            )
            .child(
                div()
                    .absolute()
                    .top(bar)
                    .left_0()
                    .right_0()
                    .h(GLOW / 2.)
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(black.opacity(UNDER_GLASS), 0.),
                        linear_color_stop(black.opacity(HALFWAY), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .top(bar + GLOW / 2.)
                    .left_0()
                    .right_0()
                    .h(GLOW / 2.)
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(black.opacity(HALFWAY), 0.),
                        linear_color_stop(black, 1.),
                    )),
            ),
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
    fn places_a_logo_inside_the_available_area() {
        use super::{LogoPosition, logo_origin};
        let area = space();
        let logo = size(px(200.), px(80.));
        for (n, position) in LogoPosition::ALL.into_iter().enumerate() {
            let origin = logo_origin(position, area, logo);
            assert_eq!(origin.x, px(400.) * (n % 3) as f32);
            assert_eq!(origin.y, px(110.) * (n / 3) as f32);
        }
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
