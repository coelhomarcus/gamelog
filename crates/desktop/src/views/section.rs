//! One line of games under a title, as the first page of a tab shows them.

use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    nav::Route,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::tiles::{self, PAGE_PADDING, Tile},
    widgets::{scroll_area, section_title},
};

pub struct Section {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: Option<&'static str>,
    /// The button to the page with all of them, and that page.
    pub link: Option<(&'static str, Route)>,
    pub tiles: Vec<Tile>,
}

impl Section {
    fn render(self, window: &Window, cx: &mut App) -> impl IntoElement + use<> {
        v_flex()
            // A game can be in two sections, and its tiles need different ids.
            .id(self.id)
            .flex_none()
            .gap_4()
            .child(
                h_flex()
                    .justify_between()
                    .gap_4()
                    .child(
                        h_flex()
                            .items_baseline()
                            .gap_3()
                            .child(section_title(self.title).text_step(theme::SECTION))
                            .children(self.subtitle.map(|subtitle| {
                                div()
                                    .text_sm()
                                    .text_color(color(theme::MUTED))
                                    .child(subtitle)
                            })),
                    )
                    .children(self.link.map(|(label, target)| {
                        Button::new("see-all")
                            .ghost()
                            .small()
                            .label(label)
                            .on_click(move |_, _, cx| AppState::navigate(target, cx))
                    })),
            )
            .child(tiles::line(self.tiles, window, cx))
    }
}

/// A page of sections, one under the other, below `top`. Those with no games are left out.
pub fn sections(
    id: &'static str,
    scroll: &ScrollHandle,
    top: impl IntoElement,
    sections: impl IntoIterator<Item = Section>,
    window: &Window,
    cx: &mut App,
) -> Div {
    let sections: Vec<_> = sections
        .into_iter()
        .filter(|section| !section.tiles.is_empty())
        .map(|section| section.render(window, cx))
        .collect();
    let content = v_flex()
        .px(PAGE_PADDING)
        .pt_6()
        .pb_8()
        .gap_8()
        .child(top)
        .children(sections);
    v_flex().size_full().child(scroll_area(id, scroll, content))
}
