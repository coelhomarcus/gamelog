//! What is over the covers of a [`tiles::wall`]: whose page it is, its tabs and what narrows them
//! down. The same in the diary and in the wishes, so that going from one to the other moves nothing.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{prelude::*, *};

use crate::{
    theme::{self, TypeScale as _, color},
    views::tiles::{self, PAGE_PADDING},
    widgets::{Shape, placeholder},
};

// The list of covers has to know these heights before anything is drawn.
const PADDING: Pixels = px(28.);
/// Of the name of the page, what it adds up to and what is beside them.
pub const SUMMARY: Pixels = px(56.);
const TABS_GAP: Pixels = px(20.);
const TABS: Pixels = px(40.);
pub const FILTERS_GAP: Pixels = px(16.);
pub const FILTERS: Pixels = px(32.);
/// Between the head and the covers.
pub const END: Pixels = px(20.);

/// With the filters on this many lines.
pub fn height(filter_lines: usize) -> Pixels {
    PADDING + SUMMARY + TABS_GAP + TABS + (FILTERS_GAP + FILTERS) * filter_lines as f32
}

pub fn layout(summary: impl IntoElement, tabs: Div, filters: Div) -> AnyElement {
    v_flex()
        .pt(PADDING)
        .child(summary)
        .child(tabs.h(TABS).mt(TABS_GAP))
        .child(filters.mt(FILTERS_GAP))
        .into_any_element()
}

/// The filters on the left, and the order and the layout on the right.
pub fn filters(left: Div, right: Div) -> Div {
    h_flex()
        .h(FILTERS)
        .justify_between()
        .child(left)
        .child(right)
}

/// The name of the page and a line about it.
pub fn names(title: impl Into<SharedString>, details: impl Into<SharedString>) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_step(theme::HEADING)
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .child(title.into()),
        )
        .child(
            div()
                .truncate()
                .text_color(color(theme::MUTED))
                .child(details.into()),
        )
}

/// The page while the catalogue loads: blocks at the sizes of what comes.
pub fn skeleton(has_picture: bool, shape: Shape, window: &Window) -> Div {
    let names = v_flex()
        .gap_2()
        .child(placeholder().w(px(180.)).h(px(24.)))
        .child(placeholder().w(px(140.)).h(px(14.)));
    let tabs = (0..3).map(|_| placeholder().w(px(84.)).h(px(16.)));
    v_flex()
        .size_full()
        .overflow_hidden()
        .px(PAGE_PADDING)
        .pt(PADDING)
        .child(
            h_flex()
                .flex_none()
                .h(SUMMARY)
                .gap_4()
                .when(has_picture, |this| {
                    this.child(placeholder().size(SUMMARY).rounded_full())
                })
                .child(names),
        )
        .child(
            h_flex()
                .flex_none()
                .mt(TABS_GAP)
                .h(TABS)
                .gap_6()
                .border_b_1()
                .border_color(color(theme::BORDER))
                .children(tabs),
        )
        .child(
            h_flex()
                .flex_none()
                .mt(FILTERS_GAP)
                .mb(END)
                .h(FILTERS)
                .child(placeholder().w(px(230.)).h(FILTERS)),
        )
        .child(tiles::waiting_wall(shape, window))
}
