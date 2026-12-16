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

/// One of five stars. `rating` goes from 1 to 10, so each point is half a star.
pub fn star(index: u8, rating: u8, size: Pixels) -> Div {
    let filled = match rating.saturating_sub(index * 2) {
        0 => 0.,
        1 => 0.5,
        _ => 1.,
    };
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
        .children((0..5).map(|index| star(index, rating, size)))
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
    h_flex()
        .flex_none()
        .gap_1p5()
        .text_step(theme::LABEL)
        .text_color(color(theme::TEXT))
        .child(
            div()
                .size(px(8.))
                .rounded_full()
                .bg(theme::status_color(status)),
        )
        .child(format::status(status))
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
        .child(format!("-{percent}%"))
}

/// A bar of how far a value goes, as the boxes of facts draw their numbers.
pub fn meter(share: f32, tint: Hsla) -> Div {
    div().h(px(4.)).w_full().rounded_full().bg(sheen()).child(
        div()
            .h_full()
            .w(relative(share.clamp(0., 1.)))
            .rounded_full()
            .bg(linear_gradient(
                90.,
                linear_color_stop(tint.opacity(0.45), 0.),
                linear_color_stop(tint, 1.),
            )),
    )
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
