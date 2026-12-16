//! The titles of pages, sections and groups, and what a page shows when it is empty.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Platform;

use super::badges::{platform_icon, tag};
use super::{glass_panel, panel};
use crate::{
    format,
    theme::{self, TypeScale as _, color},
};

pub fn page_header(title: impl Into<SharedString>, subtitle: impl Into<SharedString>) -> Div {
    h_flex().flex_none().justify_between().gap_4().child(
        v_flex()
            .gap_0p5()
            .child(
                div()
                    .text_step(theme::HEADING)
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(theme::STRONG))
                    .child(title.into()),
            )
            .child(div().text_color(color(theme::MUTED)).child(subtitle.into())),
    )
}

/// The header of a page about one account or store, after its logo.
pub fn platform_header(platform: Platform, subtitle: impl Into<SharedString>) -> Div {
    h_flex()
        .flex_none()
        .gap_4()
        .child(
            h_flex()
                .flex_none()
                .size(px(48.))
                .justify_center()
                .rounded(theme::RADIUS_LG)
                .bg(color(theme::RAISED))
                .text_color(color(theme::STRONG))
                .child(platform_icon(platform).size(px(28.))),
        )
        .child(
            page_header(format::platform(platform), subtitle)
                .flex_1()
                .min_w_0(),
        )
}

/// The title of a section of a page. Of the three steps of titles, the middle one: under the name of
/// the page, over [`block_title`].
pub fn section_title(title: impl Into<SharedString>) -> Div {
    div()
        .text_step(theme::SECTION)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::STRONG))
        .child(title.into())
}

/// The line of a section of a page: its title, with what can be done to it at the end. As tall as a
/// button whether or not it has one, so that what is below stands at the same distance in all.
pub fn section_row(title: impl IntoElement, action: Option<AnyElement>) -> Div {
    h_flex()
        .flex_none()
        .min_h(theme::CONTROL_HEIGHT)
        .justify_between()
        .gap_4()
        .child(title)
        .children(action)
}

/// The title of a part of a section, a card or a dialog: the smallest of the titles, at the size of
/// the text, which its weight sets apart.
pub fn block_title(title: impl Into<SharedString>) -> Div {
    div()
        .text_step(theme::BODY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::STRONG))
        .child(title.into())
}

/// [`section_title`] with what sums the section up beside it, quieter, so the title stays a name.
pub fn section_heading(title: impl Into<SharedString>, summary: Option<String>) -> Div {
    h_flex()
        .gap_2p5()
        .items_baseline()
        .child(section_title(title))
        .children(summary.map(|summary| {
            div()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child(summary)
        }))
}

/// The name of a group of games, how many they are, and a line to the end of the page. `icon` says
/// where the group comes from, such as an account.
pub fn group_heading(icon: Option<Icon>, title: impl Into<SharedString>, count: usize) -> Div {
    h_flex()
        .gap_3()
        .children(icon.map(|icon| {
            icon.size(px(22.))
                .flex_none()
                .text_color(color(theme::STRONG))
        }))
        .child(
            div()
                .text_step(theme::SUBHEADING)
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .child(title.into()),
        )
        .child(tag(count.to_string()))
        .child(div().flex_1().h(theme::HAIRLINE).bg(color(theme::BORDER)))
}

pub fn empty_state(
    icon: IconName,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
) -> Div {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .py_16()
        .child(Icon::new(icon).size_8().text_color(color(theme::MUTED)))
        .child(section_title(title))
        .child(
            div()
                .max_w(px(420.))
                .text_center()
                .text_color(color(theme::MUTED))
                .child(text.into()),
        )
}

/// A box of the column of facts beside a page, so each reads as a thing of its own: a small title,
/// with where it comes from and what can be done with it, over what it says.
pub fn fact_card(title: &'static str, source: Option<Platform>, action: Option<AnyElement>) -> Div {
    titled(panel(), title, source, action)
}

/// A [`fact_card`] of glass, for the page of a game.
pub fn glass_card(
    title: &'static str,
    source: Option<Platform>,
    action: Option<AnyElement>,
) -> Div {
    titled(glass_panel(), title, source, action)
}

fn titled(
    card: Div,
    title: &'static str,
    source: Option<Platform>,
    action: Option<AnyElement>,
) -> Div {
    card.flex_none().p_3p5().gap_3().child(
        h_flex()
            .gap_2()
            .min_h(theme::BODY.line)
            .children(source.map(|platform| {
                platform_icon(platform)
                    .size_4()
                    .text_color(color(theme::STRONG))
            }))
            .child(block_title(title).flex_1())
            .children(action),
    )
}
