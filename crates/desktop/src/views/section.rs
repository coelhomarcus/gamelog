//! Games under a title, as the first page of a tab and the stores show them.

use gpui_kit::component::{Sizable as _, button::Button, h_flex, v_flex};
use gpui_kit::{prelude::*, *};

use crate::{
    nav::Route,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::tiles::{Display, PAGE_PADDING, Tile},
    widgets::{ICON_BUTTON, Shape, Soft as _, placeholder, scroll_area, section_title},
};

pub struct Section {
    /// Unique on the page: a game can be in two sections, and its tiles need different ids.
    id: &'static str,
    title: &'static str,
    subtitle: Option<&'static str>,
    /// What stands at the end of the title, such as a button to the page with all of them.
    action: Option<AnyElement>,
    display: Display,
    tiles: Vec<Tile>,
}

impl Section {
    pub fn new(id: &'static str, title: &'static str, tiles: Vec<Tile>) -> Self {
        Self {
            id,
            title,
            subtitle: None,
            action: None,
            display: Display::Lines(1),
            tiles,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn subtitle(self, subtitle: Option<&'static str>) -> Self {
        Self { subtitle, ..self }
    }

    pub fn display(self, display: Display) -> Self {
        Self { display, ..self }
    }

    pub fn action(self, action: Option<AnyElement>) -> Self {
        Self { action, ..self }
    }

    /// The button to the page with all of them.
    pub fn link(self, label: &'static str, target: Route) -> Self {
        let button = Button::new("see-all")
            .soft()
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
                            .child(section_title(self.title))
                            .children(self.subtitle.map(|subtitle| {
                                div()
                                    .text_step(theme::CAPTION)
                                    .text_color(color(theme::MUTED))
                                    .child(subtitle)
                            })),
                    )
                    .children(self.action),
            )
            .child(self.display.render(self.tiles, window, cx))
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

/// A section while its games load: its title and arrows as blocks, over [`Display::waiting`].
pub fn waiting(display: Display, shape: Shape, window: &Window) -> Div {
    let arrow = || {
        placeholder()
            .size(px(ICON_BUTTON))
            .rounded(theme::RADIUS_SM)
    };
    v_flex()
        .flex_none()
        .gap_4()
        .child(
            h_flex()
                .h(theme::SECTION.line)
                .justify_between()
                .child(placeholder().w(px(180.)).h(px(16.)))
                .child(h_flex().gap_1().child(arrow()).child(arrow())),
        )
        .child(display.waiting(shape, window))
}

/// [`sections`] while they load, with the same margins, so the page does not move when they come.
pub fn waiting_sections(parts: impl IntoIterator<Item = Div>) -> Div {
    v_flex()
        .size_full()
        .overflow_hidden()
        .px(PAGE_PADDING)
        .pt_6()
        .pb_8()
        .gap_8()
        .children(parts)
}
