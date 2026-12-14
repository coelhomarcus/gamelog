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
    /// Unique on the page: a game can be in two sections, and its tiles need different ids.
    id: &'static str,
    title: &'static str,
    subtitle: Option<&'static str>,
    /// What stands at the end of the title, such as a button to the page with all of them.
    action: Option<AnyElement>,
    tiles: Vec<Tile>,
}

impl Section {
    pub fn new(id: &'static str, title: &'static str, tiles: Vec<Tile>) -> Self {
        Self {
            id,
            title,
            subtitle: None,
            action: None,
            tiles,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn subtitle(self, subtitle: Option<&'static str>) -> Self {
        Self { subtitle, ..self }
    }

    pub fn action(self, action: Option<AnyElement>) -> Self {
        Self { action, ..self }
    }

    /// The button to the page with all of them.
    pub fn link(self, label: &'static str, target: Route) -> Self {
        let button = Button::new("see-all")
            .ghost()
            .small()
            .label(label)
            .on_click(move |_, _, cx| AppState::navigate(target, cx));
        self.action(Some(button.into_any_element()))
    }

    fn render(self, window: &Window, cx: &mut App) -> impl IntoElement + use<> {
        v_flex()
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
                    .children(self.action),
            )
            .child(tiles::line(self.tiles, window, cx))
    }
}

/// A page of sections, one under the other, below `top`, which scrolls with them. Those with no games are left out.
pub fn sections(
    id: &'static str,
    scroll: &ScrollHandle,
    top: Option<AnyElement>,
    sections: impl IntoIterator<Item = Section>,
    window: &Window,
    cx: &mut App,
) -> Div {
    let sections: Vec<_> = sections
        .into_iter()
        .filter(|section| !section.is_empty())
        .map(|section| section.render(window, cx))
        .collect();
    let content = v_flex()
        .px(PAGE_PADDING)
        .pt_6()
        .pb_8()
        .gap_8()
        .children(top)
        .children(sections);
    v_flex().size_full().child(scroll_area(id, scroll, content))
}
