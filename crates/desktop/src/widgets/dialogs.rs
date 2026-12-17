//! Dialogs and forms: how they open, their titles, fields and buttons.

use crate::widgets::Button;
use std::{cell::Cell, rc::Rc};

use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::ButtonVariant,
    dialog::{Dialog, DialogButtonProps, DialogClose, DialogEntrance, DialogId},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use super::{Glassy as _, frosted};
use crate::theme::{self, TypeScale as _, color};

/// Opens a dialog the way every dialog of the app opens. gpui-component slides dialogs down from
/// the top of the window by default; a fade where the dialog rests feels less abrupt.
pub fn open_dialog(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) -> DialogId {
    window.open_dialog(cx, move |dialog, window, cx| {
        frosted(build(
            dialog.entrance(DialogEntrance::FadeSlide),
            window,
            cx,
        ))
    })
}

/// Height for a dialog body that scrolls on its own, like a list of results: `preferred`, or less
/// in a short window. Taller than what the dialog has room for, the dialog would scroll too, and
/// the user would get one scroll bar inside another.
pub fn dialog_body_height(preferred: Pixels, has_footer: bool, window: &Window) -> Pixels {
    let footer = if has_footer {
        theme::DIALOG_FOOTER
    } else {
        px(0.)
    };
    let room = window.viewport_size().height - theme::DIALOG_CHROME - footer;
    preferred.min(room).max(px(200.))
}

/// Opens a dialog holding a form. A click outside does nothing, and closing it any other way (Esc,
/// the ×, "Cancelar") first asks whether to throw away what `is_dirty` says was changed.
pub fn open_form_dialog(
    window: &mut Window,
    cx: &mut App,
    is_dirty: impl Fn(&App) -> bool + 'static,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) {
    // The id only exists once the dialog is open, and the alert needs it to close the form beneath.
    let opened: Rc<Cell<Option<DialogId>>> = Rc::default();
    let is_dirty = Rc::new(is_dirty);
    let id = opened.clone();
    let form = open_dialog(window, cx, move |dialog, window, cx| {
        let (id, is_dirty) = (id.clone(), is_dirty.clone());
        build(dialog, window, cx)
            .overlay_closable(false)
            .on_cancel(move |_, window, cx| {
                let Some(form) = id.get().filter(|_| is_dirty(cx)) else {
                    return true;
                };
                confirm_discard(form, window, cx);
                false
            })
    });
    opened.set(Some(form));
}

fn confirm_discard(form: DialogId, window: &mut Window, cx: &mut App) {
    window.open_alert_dialog(cx, move |alert, _, _| {
        frosted(alert)
            .centered()
            .title(dialog_title("Descartar alterações?", None))
            .description("O que você mudou neste formulário será perdido.")
            .button_props(
                DialogButtonProps::default()
                    .ok_text("Descartar")
                    .ok_variant(ButtonVariant::Danger)
                    .cancel_text("Continuar editando")
                    .show_cancel(true),
            )
            .on_ok(move |_, window, cx| {
                window.close_dialog_by_id(form, cx);
                true
            })
    });
}

/// The buttons under a form. Given to [`Dialog::footer`] they stay outside the part that scrolls,
/// so a short window never hides the one that saves, which says what it does in `label`. `leading`
/// goes on the other side, away from them.
pub fn form_footer(
    leading: Option<Button>,
    label: impl Into<SharedString>,
    saving: bool,
    on_save: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .children(leading)
        .child(div().flex_1())
        .child(cancel_button())
        .child(
            Button::new("save")
                .accented()
                .label(label)
                .loading(saving)
                .disabled(saving)
                .on_click(move |_, window, cx| on_save(window, cx)),
        )
}

/// Closes a dialog the way Esc does, so whatever the dialog checks before closing applies.
pub fn cancel_button() -> Div {
    // By itself it would take all the room of the row.
    div()
        .flex_none()
        .child(DialogClose::new().trigger(|button| button.glassy().label("Cancelar")))
}

/// The title of every dialog, at the step of a section. One about a game puts what is being done
/// over the name of the game, which is not repeated in the body.
pub fn dialog_title(action: impl Into<SharedString>, name: Option<SharedString>) -> AnyElement {
    let title = |text: SharedString| {
        div()
            .text_step(theme::SECTION)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(theme::STRONG))
            .truncate()
            .child(text)
    };
    let action = action.into();
    let Some(name) = name else {
        return title(action).pr_8().into_any_element();
    };
    v_flex()
        // Clear of the close button in the corner.
        .pr_8()
        .gap_0p5()
        .child(
            div()
                .text_step(theme::LABEL)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(theme::MUTED))
                .child(action),
        )
        .child(title(name))
        .into_any_element()
}

/// A labelled form field.
pub fn field(label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    v_flex()
        .gap_1p5()
        .child(
            div()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child(label.into()),
        )
        .child(control)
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
    let on_confirm = Rc::new(on_confirm);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_confirm = on_confirm.clone();
        frosted(alert)
            .centered()
            .title(dialog_title(title.clone(), None))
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
