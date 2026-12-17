//! The choices of a page: tabs, toggles, the order of a list and its layout.

use crate::widgets::Button;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::{prelude::*, *};

use super::glass::{accent, accent_edge, accent_glow};
use super::{Glassy as _, chosen, glass, sheen};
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
pub fn choices(active: Option<usize>, options: impl IntoIterator<Item = impl IntoElement>) -> Div {
    glass(h_flex())
        .flex_none()
        // A column would stretch the frame past the last option.
        .self_start()
        .max_w_full()
        .flex_wrap()
        // With its border, as tall as a control.
        .p(px(2.))
        .gap(px(2.))
        .rounded(theme::RADIUS)
        .children(options)
        .map(|row| indicator(row, "segments", active, false))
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
pub fn tab_bar(active: Option<usize>, tabs: impl IntoIterator<Item = impl IntoElement>) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .border_b_1()
        .border_color(color(theme::BORDER))
        .children(tabs)
        .map(|row| indicator(row, "tabs", active, true))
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
        .border_color(transparent_black())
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
                .bg(sheen())
                .text_step(theme::LABEL)
                .text_color(color(theme::MUTED))
                .child(crate::motion::counter(count))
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
                this.text_color(color(theme::STRONG))
                    // GPUI only follows the pointer on elements with a hover style. Without one it
                    // would miss the pointer leaving, and keep the text bright once unselected.
                    .hover(|this| this)
            } else {
                this.text_color(color(theme::MUTED))
                    .hover(|this| this.bg(sheen()).text_color(color(theme::STRONG)))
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
        .hover(|this| this.bg(sheen()).text_color(color(theme::STRONG)))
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
        .border_color(if checked {
            accent_edge()
        } else {
            color(theme::MUTED)
        })
        .child(crate::motion::draw(move |w, cx| {
            let t =
                crate::motion::value("tick", u8::from(checked) as f32, crate::motion::FAST, w, cx);
            div()
                .flex()
                .items_center()
                .justify_center()
                .size_full()
                .opacity(t)
                .bg(accent())
                .child(
                    Icon::new(IconName::Check)
                        .size(px(12.))
                        .text_color(color(theme::STRONG)),
                )
        }))
}

/// Switches every screen between grid and list, and remembers the choice.
pub fn layout_toggle(cx: &App) -> impl IntoElement + use<> {
    let current = AppState::get(cx).config.layout;
    let options = [
        (Layout::Grid, IconName::LayoutGrid, "Ver em grade"),
        (Layout::List, IconName::List, "Ver em lista"),
    ];
    glass(h_flex())
        .flex_none()
        .h(theme::CONTROL_HEIGHT)
        .p(px(2.))
        .gap(px(2.))
        .rounded(theme::RADIUS)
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
                    theme::STRONG
                } else {
                    theme::MUTED
                }))
                .when(!selected, |this| this.hover(|this| this.bg(sheen())))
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
        .map(|row| {
            indicator(
                row,
                "layout",
                Some(usize::from(current != Layout::Grid)),
                false,
            )
        })
}

/// A menu to choose the order of a screen.
pub fn sort_menu<S: Copy + PartialEq + 'static>(
    options: &'static [(S, &'static str, IconName)],
    current: S,
    on_pick: impl Fn(S, &mut App) + 'static,
) -> impl IntoElement {
    let label = options
        .iter()
        .find(|(option, _, _)| *option == current)
        .map_or("", |(_, label, _)| label);
    let on_pick = Rc::new(on_pick);
    let button = Button::new("sort")
        .icon(IconName::ArrowUpDown)
        .label(label)
        .dropdown_caret(true);
    Dropdown::new(
        "sort",
        move |is_open| button.glassy_open(is_open),
        move |_, _| {
            options
                .iter()
                .fold(Menu::new(), |menu, &(option, label, icon)| {
                    let on_pick = on_pick.clone();
                    menu.item(
                        MenuItem::new(label, icon)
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

/// Use the measured bounds instead of assuming equal labels or a single row.
/// The overlay is out of flow, so moving it never changes the next measurement.
pub fn indicator(row: Div, key: &'static str, active: Option<usize>, underline: bool) -> Div {
    use crate::motion;
    use std::cell::Cell;
    let Some(active) = active else {
        return row;
    };
    let shared = Rc::new(Cell::new(None));
    let reader = shared.clone();
    row.relative()
        .child(motion::draw(move |w, cx| {
            w.with_id(key, |w| {
                let state = w.use_keyed_state("target", cx, |_, _| None::<Bounds<Pixels>>);
                let target = *state.read(cx);
                reader.set(Some(state));
                let mut marker = div().absolute();
                if let Some(rect) = target {
                    let mut sample = |id: &'static str, x: Pixels| {
                        if cx.reduce_motion() {
                            x
                        } else {
                            px(motion::value(id, x.into(), motion::MEDIUM, w, cx))
                        }
                    };
                    let pad = if underline { px(0.) } else { px(2.) };
                    marker = marker
                        .left(pad + sample("x", rect.origin.x))
                        .top(pad + sample("y", rect.origin.y))
                        .w(sample("width", rect.size.width))
                        .h(rect.size.height);
                    if underline {
                        marker = marker
                            .bg(accent_glow())
                            .border_b_2()
                            .border_color(color(theme::PRIMARY));
                    } else {
                        marker = marker.bg(chosen()).rounded(theme::RADIUS_SM);
                    }
                }
                marker
            })
        }))
        .on_children_prepainted(move |children, w, cx| {
            let (Some(state), Some(first), Some(selected)) =
                (shared.take(), children.first(), children.get(active))
            else {
                return;
            };
            let target = Bounds::new(selected.origin - first.origin, selected.size);
            if *state.read(cx) != Some(target) {
                state.update(cx, |s, _| *s = Some(target));
                w.request_animation_frame();
            }
        })
}
