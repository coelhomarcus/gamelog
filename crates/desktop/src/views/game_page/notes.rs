//! What the user writes about the game, as it goes: written and changed from the page, without the
//! form of the game. Each playthrough has notes of its own; these are of the game.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    WindowExt as _,
    input::{Textarea, TextareaState},
    v_flex,
};
use gpui_kit::{prelude::*, *};

use super::about::{Around, text_section};
use crate::{
    edit::Edit,
    state::{AppState, notify_error, submit},
    theme::{self, TypeScale as _, color},
    toast,
    widgets::{
        Glassy as _, dialog_title, form_footer, open_form_dialog, section_row, section_title,
    },
};

const TITLE: &str = "Minhas notas";

/// The notes of the game with a button to write them, or only the button while there are none.
pub(super) fn my_notes(
    id: i64,
    notes: &str,
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let is_empty = notes.trim().is_empty();
    let write = Button::new("write-notes")
        .glassy()
        .icon(IconName::Pencil)
        .label(if is_empty { "Escrever" } else { "Editar" })
        .on_click(move |_, window, cx| NotesForm::open(id, window, cx));
    if is_empty {
        return v_flex()
            .gap_3()
            .w(width)
            .child(section_row(
                section_title(TITLE),
                Some(write.into_any_element()),
            ))
            .child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child("O que achou até agora, onde parou, o que falta fazer..."),
            )
            .into_any_element();
    }
    let around = Around {
        aside: Some(write.into_any_element()),
        note: None,
    };
    let notes = notes.to_owned();
    text_section(
        &id.to_string(),
        TITLE,
        Some(&notes),
        around,
        width,
        window,
        cx,
    )
    .map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
}

/// The dialog the notes are written in.
struct NotesForm {
    id: i64,
    text: Entity<TextareaState>,
    opened: String,
    saving: bool,
}

impl NotesForm {
    fn open(id: i64, window: &mut Window, cx: &mut App) {
        let Some(game) = AppState::get(cx).game(id) else {
            return;
        };
        let (title, notes) = (game.data.title.clone(), game.data.notes.clone());
        let form = cx.new(|cx| Self {
            id,
            text: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(10)
                    .placeholder("O que achou até agora, onde parou, o que falta fazer...")
                    .default_value(notes.clone())
            }),
            opened: notes,
            saving: false,
        });
        let (shown, edited) = (form.clone(), form.clone());
        let is_dirty = move |cx: &App| {
            let form = edited.read(cx);
            form.text.read(cx).value() != form.opened
        };
        open_form_dialog(window, cx, is_dirty, move |dialog, _, cx| {
            let saved = shown.clone();
            let footer = {
                let saving = shown.read(cx).saving;
                let form = shown.clone();
                form_footer(None, "Salvar", saving, move |window, cx| {
                    form.update(cx, |form, cx| form.save(window, cx));
                })
            };
            dialog
                .title(dialog_title(TITLE, Some(title.clone().into())))
                .w(theme::DIALOG_SM)
                .centered()
                .footer(footer)
                .on_ok(move |_, window, cx| {
                    saved.update(cx, |form, cx| form.save(window, cx));
                    false
                })
                .child(shown.clone())
        });
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(mut input) = AppState::get(cx)
            .game(self.id)
            .map(|game| game.data.clone())
        else {
            return notify_error("O jogo não está mais no catálogo.", window, cx);
        };
        input.notes = self.text.read(cx).value().trim().to_owned();
        let id = self.id;
        self.saving = true;
        cx.notify();
        let form = cx.entity().downgrade();
        submit(
            window,
            cx,
            move |api| async move { api.update_game(id, input).await.map(Edit::from) },
            move |result, window, cx| {
                form.update(cx, |form, cx| {
                    form.saving = false;
                    cx.notify();
                })
                .ok();
                if let Ok(edit) = result {
                    window.close_dialog(cx);
                    toast::success("Notas salvas", window, cx);
                    AppState::global(cx).update(cx, |state, cx| state.apply(vec![edit], cx));
                }
            },
        );
    }
}

impl Render for NotesForm {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pt_2().child(Textarea::new(&self.text))
    }
}
