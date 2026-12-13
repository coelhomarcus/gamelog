//! Small pieces shared by several screens.

use gamelog_shared::{GameInput, GameStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, WindowExt as _, button::ButtonVariant, dialog::DialogButtonProps, h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    images::{self, ImageSize},
    state::AppState,
    theme::{self, color},
};

/// A 2:3 cover. Falls back to the title when there is no image, it is still loading, or it is
/// explicit and the user keeps those hidden.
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
    let hidden = explicit && !AppState::get(cx).config.show_explicit_covers;
    let size = if width <= px(60.) {
        ImageSize::Thumb
    } else {
        ImageSize::Cover
    };
    let image = url
        .filter(|_| !hidden)
        .and_then(|url| images::load(url, size, cx));
    let frame = div()
        .flex_none()
        .w(width)
        .h(width * 1.5)
        .rounded(px(5.))
        .overflow_hidden()
        .bg(color(theme::RAISED));
    if let Some(image) = image {
        return frame.child(
            img(image)
                .size_full()
                .rounded(px(5.))
                .object_fit(ObjectFit::Cover),
        );
    }
    // There is no room for a readable title on a small cover.
    if width <= px(80.) {
        return frame
            .flex()
            .items_center()
            .justify_center()
            .text_color(color(theme::MUTED))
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
        .border_1()
        .border_color(color(theme::BORDER))
        .when(hidden, |this| {
            this.child(
                Icon::new(IconName::EyeOff)
                    .size_4()
                    .text_color(color(theme::MUTED)),
            )
        })
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::MUTED))
                .line_clamp(5)
                .child(title.to_owned()),
        )
}

/// A selectable pill, used for filters and for choosing one of a few options.
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .h(px(28.))
        .px_3()
        .rounded_full()
        .border_1()
        .text_sm()
        .cursor_pointer()
        .map(|this| {
            if selected {
                this.bg(color(theme::TEXT))
                    .border_color(color(theme::TEXT))
                    .text_color(color(theme::BACKGROUND))
                    .font_weight(FontWeight::MEDIUM)
            } else {
                this.border_color(color(theme::BORDER))
                    .text_color(color(theme::MUTED))
                    .hover(|this| this.bg(color(theme::RAISED)).text_color(color(theme::TEXT)))
            }
        })
        .child(label.into())
}

/// A small read-only label.
pub fn tag(label: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .py_0p5()
        .rounded(px(4.))
        .bg(color(theme::RAISED))
        .text_xs()
        .text_color(color(theme::MUTED))
        .child(label.into())
}

pub fn status_badge(status: GameStatus) -> Div {
    h_flex()
        .flex_none()
        .gap_1p5()
        .text_xs()
        .text_color(color(theme::TEXT))
        .child(
            div()
                .size(px(8.))
                .rounded_full()
                .bg(theme::status_color(status)),
        )
        .child(format::status(status))
}

pub fn rating_badge(rating: u8) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .text_xs()
        .text_color(color(theme::TEXT))
        .child(
            Icon::new(IconName::StarFill)
                .size_3()
                .text_color(color(theme::AMBER)),
        )
        .child(rating.to_string())
}

pub fn page_header(title: &'static str, subtitle: impl Into<SharedString>) -> Div {
    h_flex()
        .flex_none()
        .justify_between()
        .items_end()
        .gap_4()
        .child(
            v_flex()
                .gap_0p5()
                .child(
                    div()
                        .text_size(px(26.))
                        .line_height(px(34.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().text_color(color(theme::MUTED)).child(subtitle.into())),
        )
}

pub fn section_title(title: impl Into<SharedString>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::TEXT))
        .child(title.into())
}

/// A labelled form field.
pub fn field(label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    v_flex()
        .gap_1p5()
        .child(
            div()
                .text_sm()
                .text_color(color(theme::MUTED))
                .child(label.into()),
        )
        .child(control)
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

/// Asks before something that cannot be undone.
pub fn confirm_removal(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let (title, description) = (title.into(), description.into());
    let on_confirm = std::rc::Rc::new(on_confirm);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_confirm = on_confirm.clone();
        alert
            .title(title.clone())
            .description(description.clone())
            .button_props(
                DialogButtonProps::default()
                    .ok_text("Remover")
                    .ok_variant(ButtonVariant::Danger)
                    .cancel_text("Cancelar")
                    .show_cancel(true),
            )
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
    });
}
