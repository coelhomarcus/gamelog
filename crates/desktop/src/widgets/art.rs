//! Covers, banners and pictures: the images of games and of people, and their shapes.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameInput, Platform};

use super::placeholder;
use crate::{
    images::{self, Cache, ImageSize, Picture},
    profile,
    state::AppState,
    theme::{self, TypeScale as _, color},
};

/// Proportions of an image frame. Each source has its own kind of art, so a grid takes the
/// shape of what it shows instead of cropping everything into one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Box art, used by the catalogue and by VNDB. 3:4, like the covers of IGDB.
    Portrait,
    /// The box art of Steam, 600×900.
    Tall,
    /// PlayStation.
    Square,
    /// The banners of the Steam store.
    Wide,
}

impl Shape {
    /// The cover of an account game, as [`uroboros_shared::PlatformGame::cover`] gives it.
    pub fn of(platform: Platform) -> Self {
        match platform {
            Platform::Playstation => Self::Square,
            Platform::Steam => Self::Tall,
            Platform::Vndb => Self::Portrait,
        }
    }

    /// The image of an account game in the dialog of its store, the only place for the banners of
    /// Steam.
    pub fn in_store(platform: Platform) -> Self {
        match platform {
            Platform::Steam => Self::Wide,
            other => Self::of(other),
        }
    }

    pub fn height(self, width: Pixels) -> Pixels {
        match self {
            Self::Portrait => width * (4. / 3.),
            Self::Tall => width * 1.5,
            Self::Square => width,
            Self::Wide => width * (215. / 460.),
        }
    }

    /// Width of a thumbnail in a list. The shapes get about the same height.
    pub fn row_width(self) -> Pixels {
        match self {
            Self::Portrait | Self::Tall => px(32.),
            Self::Square => px(46.),
            Self::Wide => px(98.),
        }
    }

    /// Narrowest a card of this shape gets in a grid.
    pub fn min_card_width(self) -> Pixels {
        match self {
            Self::Portrait | Self::Tall => px(152.),
            Self::Square => px(184.),
            Self::Wide => px(220.),
        }
    }
}

pub fn cover(game: &GameInput, width: Pixels, cx: &mut App) -> Div {
    cover_image(
        &game.title,
        game.cover_url.as_deref(),
        game.cover_explicit,
        width,
        cx,
    )
}

pub fn cover_image(
    title: &str,
    url: Option<&str>,
    explicit: bool,
    width: Pixels,
    cx: &mut App,
) -> Div {
    artwork(title, url, explicit, Shape::Portrait, width, cx)
}

/// An image in a frame of the given shape. Pulses while it loads, and falls back to the title when
/// there is no image. One that is explicit while the user keeps those hidden shows only blurred,
/// under the title.
pub fn artwork(
    title: &str,
    url: Option<&str>,
    explicit: bool,
    shape: Shape,
    width: Pixels,
    cx: &mut App,
) -> Div {
    let hidden = explicit && !AppState::get(cx).config.show_explicit_covers;
    let veiled = url
        .filter(|_| hidden)
        .map(|url| Cache::Covers.picture(url, ImageSize::Blur, cx));
    let url = url.filter(|_| !hidden);
    let height = shape.height(width);
    let is_small = width <= px(60.) || height <= px(60.);
    let size = if is_small && shape != Shape::Wide {
        ImageSize::Thumb
    } else if width <= px(ImageSize::Cover as u32 as f32) {
        ImageSize::Cover
    } else {
        ImageSize::Large
    };
    let radius = if is_small {
        theme::RADIUS_SM
    } else {
        theme::RADIUS
    };
    let picture = url.map(|url| {
        if size == ImageSize::Thumb
            && let Some(ready) = images::cached_scan(url, ImageSize::Cover, cx)
        {
            return Picture::Ready(ready);
        }
        match Cache::Covers.picture(url, size, cx) {
            Picture::Loading if size != ImageSize::Thumb => {
                images::cached_scan(url, ImageSize::Thumb, cx)
                    .map_or(Picture::Loading, Picture::Ready)
            }
            other => other,
        }
    });
    let frame = div()
        .relative()
        .flex_none()
        .w(width)
        .h(height)
        .rounded(radius)
        .overflow_hidden()
        .bg(color(theme::RAISED));
    if matches!(picture, Some(Picture::Loading)) || matches!(veiled, Some(Picture::Loading)) {
        return frame.child(
            placeholder()
                .absolute()
                .inset_0()
                .size_full()
                .rounded(radius),
        );
    }
    let veil = match veiled {
        Some(Picture::Ready(image)) => Some(veil(image, radius)),
        _ => None,
    };
    if let Some(Picture::Ready(image)) = picture {
        let fits = is_small || fits(&image, width / height);
        // Cropping art of another shape would cut its title off, so show it whole over a
        // blurred copy of itself.
        let backdrop = url
            .filter(|_| !fits)
            .and_then(|url| Cache::Covers.load(url, ImageSize::Blur, cx));
        return frame.child(crate::motion::draw(move |w, cx| {
            let t = images::arrival(&image, cx);
            let layer = div().absolute().inset_0();
            let layer = if t < 1. {
                w.request_animation_frame();
                match images::preview(&image, cx) {
                    Some(preview) => layer.child(
                        img(preview)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .rounded(radius)
                            .object_fit(ObjectFit::Cover)
                            .opacity(1. - t * t),
                    ),
                    None => layer.child(
                        placeholder()
                            .absolute()
                            .inset_0()
                            .size_full()
                            .rounded(radius)
                            .opacity(1. - t),
                    ),
                }
            } else {
                layer
            };
            layer
                .children(backdrop.map(|image| {
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .rounded(radius)
                        .object_fit(ObjectFit::Cover)
                        .opacity(t)
                }))
                .child(
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .when(fits, |this| this.rounded(radius))
                        .object_fit(if fits {
                            ObjectFit::Cover
                        } else {
                            ObjectFit::Contain
                        })
                        .opacity(t),
                )
        }));
    }
    // There is no room for a readable title on a small cover.
    if width <= px(80.) || height <= px(60.) {
        return frame
            .flex()
            .items_center()
            .justify_center()
            .text_color(color(if veil.is_some() {
                theme::TEXT
            } else {
                theme::MUTED
            }))
            .children(veil)
            .child(Icon::new(if hidden {
                IconName::EyeOff
            } else {
                IconName::Gamepad2
            }));
    }
    frame
        .flex()
        .flex_col()
        .justify_end()
        .p_3()
        .gap_2()
        .bg(no_art())
        .when(hidden, |this| {
            let tint = if veil.is_some() {
                theme::TEXT
            } else {
                theme::MUTED
            };
            this.children(veil)
                .child(Icon::new(IconName::EyeOff).size_4().text_color(color(tint)))
        })
        .child(
            div()
                .text_step(theme::CAPTION)
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(4)
                .child(title.to_owned()),
        )
}

/// Covers a frame with an explicit image the user keeps hidden: blurred too much to make out, and
/// darkened so the title drawn over it stays readable.
fn veil(image: Arc<RenderImage>, radius: Pixels) -> Div {
    div()
        .absolute()
        .inset_0()
        .child(
            img(image)
                .absolute()
                .inset_0()
                .size_full()
                .rounded(radius)
                .object_fit(ObjectFit::Cover),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(radius)
                .bg(color(theme::BACKGROUND).opacity(0.45)),
        )
}

/// Stands in for missing art.
pub fn no_art() -> Background {
    linear_gradient(
        160.,
        linear_color_stop(color(theme::NO_ART), 0.),
        linear_color_stop(color(theme::SURFACE), 1.),
    )
}

/// Whether cropping the image to the proportions of the frame only trims its edges.
fn fits(image: &RenderImage, frame: f32) -> bool {
    (0.78..=1.28).contains(&(aspect_ratio(image) / frame))
}

pub fn aspect_ratio(image: &RenderImage) -> f32 {
    let size = image.size(0);
    size.width.0.max(1) as f32 / size.height.0.max(1) as f32
}

/// An image of any shape, whole inside a frame that is `relative`, this far from its edges.
pub fn whole(image: Arc<RenderImage>, margin: Pixels) -> Div {
    // Placed by the frame: in its flow, an image takes the height of its own proportions.
    div().absolute().inset(margin).child(
        img(image)
            .absolute()
            .inset_0()
            .size_full()
            .object_fit(ObjectFit::Contain),
    )
}

/// The round picture of an account, or the first letter of its name. It fills its frame.
pub fn avatar(url: Option<&str>, name: &str, cx: &mut App) -> AnyElement {
    match url.map(|url| Cache::Other.picture(url, ImageSize::Thumb, cx)) {
        Some(Picture::Ready(image)) => crate::motion::draw(move |w, cx| {
            let t = images::arrival(&image, cx);
            if t < 1. {
                w.request_animation_frame();
            }
            img(image)
                .opacity(t)
                .size_full()
                // Without it a picture takes the height of its own proportions, and stops being round.
                .aspect_square()
                .rounded_full()
                .object_fit(ObjectFit::Cover)
        })
        .into_any_element(),
        Some(Picture::Loading) => placeholder().size_full().rounded_full().into_any_element(),
        Some(Picture::Missing) | None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(color(theme::RAISED))
            .text_step(theme::LABEL)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(theme::STRONG))
            .child(name.chars().next().unwrap_or('?').to_string())
            .into_any_element(),
    }
}

/// The picture of the profile, round, filling what it is put in.
pub fn profile_picture(shown: &profile::Shown, cx: &mut App) -> AnyElement {
    if let Some(image) = images::portrait(&shown.picture, cx) {
        return img(image)
            .size_full()
            .aspect_square()
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element();
    }
    match &shown.picture {
        profile::Shows::Url(url) => avatar(Some(url), &shown.name, cx),
        profile::Shows::File(path) => img(path.clone())
            .size_full()
            // Without it a picture takes the height of its own proportions, and stops being round.
            .aspect_square()
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        profile::Shows::Initial => avatar(None, &shown.name, cx),
    }
}
