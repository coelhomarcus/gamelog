//! The choices of a page: tabs, toggles, the order of a list and its layout.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Selectable as _, button::Button, h_flex};
use gpui_kit::{prelude::*, *};

use super::Soft as _;
use crate::{
    config::Layout,
    hint::Hint as _,
    menu::{Dropdown, Menu, MenuItem},
    state::{AppState, notify_error},
    theme::{self, TypeScale as _, color},
};

/// Frames the options of which exactly one holds, each a [`choice`]. What can be turned on and off
/// by itself is a [`toggle`], which looks different on purpose: side by side with the same look,
/// nobody could tell which ones add up.
pub fn choices(options: impl IntoIterator<Item = impl IntoElement>) -> Div {
    h_flex()
        .flex_none()
        // A column would stretch the frame past the last option.
        .self_start()
        .max_w_full()
        .flex_wrap()
        // With its border, as tall as a control.
        .p(px(2.))
        .gap(px(2.))
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(color(theme::BORDER))
        .children(options)
}

/// One of the options in [`choices`].
pub fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    bare_choice(id, selected).child(label.into())
}

/// Tabs over what they switch, on a line that runs the whole width.
pub fn tab_bar(tabs: impl IntoIterator<Item = impl IntoElement>) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .border_b_1()
        .border_color(color(theme::BORDER))
        .children(tabs)
}

/// One of a [`tab_bar`]: its icon before its name, as everywhere else, and what it counts after,
/// quieter. The chosen one is underlined in the colour of the theme.
pub fn tab(
    id: impl Into<ElementId>,
    icon: Option<Icon>,
    label: impl Into<SharedString>,
    count: Option<String>,
    selected: bool,
) -> Stateful<Div> {
    let text = if selected {
        theme::STRONG
    } else {
        theme::MUTED
    };
    h_flex()
        .id(id)
        .flex_none()
        .h(px(40.))
        .px_3()
        .gap_2()
        // Over the line of the bar, which the underline replaces.
        .mb(-theme::HAIRLINE)
        .border_b_2()
        .border_color(if selected {
            color(theme::PRIMARY)
        } else {
            hsla(0., 0., 0., 0.)
        })
        .text_color(color(text))
        .cursor_pointer()
        .hover(|this| this.text_color(color(theme::STRONG)))
        .children(icon.map(|icon| icon.size_4().flex_none()))
        .child(
            div()
                .text_step(theme::BODY)
                .font_weight(FontWeight::SEMIBOLD)
                .child(label.into()),
        )
        .children(count.map(|count| {
            div()
                .px_1p5()
                .rounded(theme::RADIUS_XS)
                .bg(color(theme::RAISED))
                .text_step(theme::LABEL)
                .text_color(color(theme::MUTED))
                .child(count)
        }))
}

fn bare_choice(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .h(theme::CONTROL_HEIGHT_SM)
        .px_3()
        .rounded(theme::RADIUS_SM)
        .text_step(theme::CAPTION)
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|this| {
            if selected {
                this.bg(color(theme::PRIMARY))
                    .text_color(color(theme::ON_PRIMARY))
                    // GPUI only follows the pointer on elements with a hover style. Without one it
                    // would miss the pointer leaving, and keep the text bright once unselected.
                    .hover(|this| this)
            } else {
                this.text_color(color(theme::MUTED)).hover(|this| {
                    this.bg(color(theme::RAISED))
                        .text_color(color(theme::STRONG))
                })
            }
        })
}

/// A filter that is on or off whatever else is chosen, with a box to tick.
pub fn toggle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .h(theme::CONTROL_HEIGHT)
        .px_2()
        .gap_2()
        .rounded(theme::RADIUS)
        .text_step(theme::CAPTION)
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .text_color(color(if checked { theme::STRONG } else { theme::MUTED }))
        .hover(|this| {
            this.bg(color(theme::RAISED))
                .text_color(color(theme::STRONG))
        })
        .child(tick(checked))
        .child(label.into())
}

/// The box of what can be ticked, without the click: that belongs to the whole line it is on.
pub fn tick(checked: bool) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded(theme::RADIUS_XS)
        .border_1()
        .border_color(color(if checked {
            theme::PRIMARY
        } else {
            theme::MUTED
        }))
        .when(checked, |this| {
            this.bg(color(theme::PRIMARY)).child(
                Icon::new(IconName::Check)
                    .size(px(12.))
                    .text_color(color(theme::ON_PRIMARY)),
            )
        })
}

/// Switches every screen between grid and list, and remembers the choice.
pub fn layout_toggle(cx: &App) -> impl IntoElement + use<> {
    let current = AppState::get(cx).config.layout;
    let options = [
        (Layout::Grid, IconName::LayoutGrid, "Ver em grade"),
        (Layout::List, IconName::List, "Ver em lista"),
    ];
    h_flex()
        .flex_none()
        .h(theme::CONTROL_HEIGHT)
        .p(px(2.))
        .gap(px(2.))
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(color(theme::BORDER))
        .children(options.into_iter().map(|(layout, icon, tooltip)| {
            let selected = layout == current;
            div()
                .id(tooltip)
                .flex()
                .items_center()
                .justify_center()
                .w(theme::CONTROL_HEIGHT)
                .h_full()
                .rounded(theme::RADIUS_SM)
                .cursor_pointer()
                .text_color(color(if selected {
                    theme::ON_PRIMARY
                } else {
                    theme::MUTED
                }))
                .when(selected, |this| this.bg(color(theme::PRIMARY)))
                .when(!selected, |this| {
                    this.hover(|this| this.bg(color(theme::RAISED)))
                })
                .hint(tooltip)
                .on_click(move |_, window, cx| {
                    let saved = AppState::global(cx).update(cx, |state, cx| {
                        state.config.layout = layout;
                        cx.notify();
                        state.config.save()
                    });
                    if let Err(error) = saved {
                        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
                    }
                })
                .child(Icon::new(icon).size_4())
        }))
}

/// A menu to choose the order of a screen.
pub fn sort_menu<S: Copy + PartialEq + 'static>(
    options: &'static [(S, &'static str)],
    current: S,
    on_pick: impl Fn(S, &mut App) + 'static,
) -> impl IntoElement {
    let label = options
        .iter()
        .find(|(option, _)| *option == current)
        .map_or("", |(_, label)| label);
    let on_pick = Rc::new(on_pick);
    let button = Button::new("sort")
        .soft()
        .icon(IconName::ArrowUpDown)
        .label(label)
        .dropdown_caret(true);
    Dropdown::new(
        "sort",
        move |is_open| button.selected(is_open),
        move |_, _| {
            options.iter().fold(Menu::new(), |menu, &(option, label)| {
                let on_pick = on_pick.clone();
                menu.item(
                    MenuItem::new(label)
                        .checked(option == current)
                        .on_click(move |_, cx| on_pick(option, cx)),
                )
            })
        },
    )
    .anchor(Anchor::TopRight)
}

/// What to look at on the left. What narrows it down and how to see it on the right, or below when
/// both do not fit side by side.
pub fn toolbar(choices: impl IntoElement, options: impl IntoElement) -> Div {
    h_flex()
        .flex_none()
        .flex_wrap()
        .items_start()
        .justify_between()
        .gap_x_4()
        .gap_y_3()
        .child(div().flex_none().max_w_full().child(choices))
        .child(options)
}
