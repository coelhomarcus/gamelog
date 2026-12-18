//! Small marks beside a game: stars, tags, platforms, its shelf and its discount.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameStatus, Platform};

use super::glass::{hollow, sheen};
use crate::{
    format,
    hint::Hint as _,
    systems,
    theme::{self, TypeScale as _, color},
};

/// One rating point fills half a star, both in the picker and on the shelf.
pub fn star_fill(index: u8, rating: u8) -> f32 {
    f32::from(rating.saturating_sub(index * 2).min(2)) / 2.
}

/// A star filled from the left, including intermediate frames of the picker.
pub fn star(filled: f32, size: Pixels) -> Div {
    let icon = || Icon::new(IconName::StarFill).size(size).flex_none();
    div()
        .relative()
        .flex_none()
        .size(size)
        .child(icon().text_color(hollow()))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(size * filled)
                .overflow_hidden()
                .child(icon().text_color(color(theme::ACCENT))),
        )
}

pub fn stars(rating: u8, size: Pixels) -> Div {
    h_flex()
        .flex_none()
        .gap(size * 0.14)
        .children((0..5).map(|index| star(star_fill(index, rating), size)))
}

/// A small read-only label.
pub fn tag(label: impl Into<SharedString>) -> Div {
    bare_tag().child(label.into())
}

fn bare_tag() -> Div {
    div()
        .flex_none()
        .max_w_full()
        .truncate()
        .px_1p5()
        .py_0p5()
        .rounded(theme::RADIUS_XS)
        .bg(sheen())
        .text_step(theme::LABEL)
        .text_color(color(theme::MUTED))
}

/// A `tag` for the system a game is played on, with its icon. One typed in older versions and not
/// on the list is only text.
pub fn system_tag(system: impl Into<SharedString>) -> Div {
    let system = system.into();
    match system_icon(&system) {
        Some(icon) => bare_tag().child(h_flex().gap_1().child(icon).child(system)),
        None => tag(system),
    }
}

/// A `tag` for an account, with its logo. `named` is false where only the logo fits.
pub fn platform_tag(platform: Platform, named: bool) -> Div {
    bare_tag().child(
        h_flex()
            .gap_1()
            .child(platform_icon(platform).size_3())
            .when(named, |this| this.child(format::platform(platform))),
    )
}

/// The logo of a platform, in the colour of the text. VNDB has none.
pub fn platform_icon(platform: Platform) -> Icon {
    let logo: &[u8] = match platform {
        Platform::Steam => include_bytes!("../../assets/platforms/steam.svg"),
        Platform::Playstation => include_bytes!("../../assets/platforms/playstation.svg"),
        Platform::Vndb => return Icon::new(IconName::BookOpen),
    };
    Icon::empty().data(logo)
}

/// Drawn on a grid of 16 pixels, so this is the size it is sharp at.
pub fn system_icon(system: &str) -> Option<Icon> {
    Some(systems::find(system)?.icon().size(px(16.)))
}

pub fn status_badge(status: GameStatus) -> Div {
    status_label(Some(status), true)
        .text_step(theme::LABEL)
        .text_color(color(theme::TEXT))
}

pub fn status_label(status: Option<GameStatus>, colored_icon: bool) -> Div {
    h_flex()
        .flex_none()
        .gap_1p5()
        .child(crate::motion::draw(move |w, cx| {
            let (old, t) = crate::motion::changed("status", status, crate::motion::MEDIUM, w, cx);
            let tint = |s: Option<GameStatus>| s.map_or(color(theme::MUTED), theme::status_color);
            let shown = old.map_or(tint(status), |s| tint(s).blend(tint(status).opacity(t)));
            let shift = crate::motion::distance(cx, 5.);
            let glyph = |s: Option<GameStatus>, alpha: f32, offset: Pixels| {
                div().absolute().left_0().top(offset).opacity(alpha).child(
                    Icon::new(
                        s.map_or(IconName::CircleDashed, crate::views::game_page::status_icon),
                    )
                    .size(px(14.))
                    .text_color(if colored_icon {
                        shown
                    } else {
                        color(theme::STRONG)
                    }),
                )
            };
            div()
                .relative()
                .flex_none()
                .size(px(14.))
                .children(old.map(|s| glyph(s, 1. - t, -shift * t)))
                .child(glyph(status, t, shift * (1. - t)))
        }))
        .child(div().id("shelf-caption").child(crate::motion::counter(
            status.map_or("Sem situação", format::status),
        )))
}

/// The logo of a platform where its name would be a badge, with the name on hover.
pub fn platform_logo(id: impl Into<ElementId>, platform: Platform, size: Pixels) -> Stateful<Div> {
    let name = format::platform(platform);
    div()
        .id(id)
        .flex_none()
        .child(platform_icon(platform).size(size))
        .hint(name)
}

/// "-50%", for a game on sale. It lies over covers too, so it lets nothing through.
pub fn discount_badge(percent: u8) -> Div {
    let tint = color(theme::SUCCESS);
    div()
        .flex_none()
        .px_1p5()
        .rounded(theme::RADIUS_XS)
        .border_1()
        .border_color(tint.opacity(0.5))
        .bg(color(theme::SURFACE).blend(tint.opacity(0.22)))
        .text_step(theme::LABEL)
        .font_weight(FontWeight::BOLD)
        .text_color(tint)
        .child(crate::motion::counter(format!("-{percent}%")))
}

/// A bar of how far a value goes, as the boxes of facts draw their numbers.
pub fn meter(share: f32, tint: Hsla) -> Div {
    div()
        .h(px(4.))
        .w_full()
        .rounded_full()
        .bg(sheen())
        .child(crate::motion::draw(move |w, cx| {
            let share = if cx.reduce_motion() {
                share
            } else {
                crate::motion::value("meter", share, crate::motion::EMPHASIS, w, cx)
            };
            div()
                .h_full()
                .w(relative(share.clamp(0., 1.)))
                .rounded_full()
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(tint.opacity(0.45), 0.),
                    linear_color_stop(tint, 1.),
                ))
        }))
}

/// An account as the app shows it: the logo of its platform on a rounded square, filling what it is
/// put in. Not the picture of the user there, since the profile is who the user is in the app.
pub fn account_logo(platform: Platform) -> Div {
    h_flex()
        .size_full()
        .justify_center()
        .rounded(theme::RADIUS_SM)
        .bg(sheen())
        .child(platform_icon(platform).size(px(18.)))
}
