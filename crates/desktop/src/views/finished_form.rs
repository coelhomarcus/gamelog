//! Dialog to record or edit a finished playthrough.

use chrono::Local;
use gamelog_shared::{FinishedEntry, FinishedInput, GameInput};
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    notification::Notification,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, notify_error, submit},
    theme::{self, color},
    views::game_form::{date_input, system_picker, text_input},
    widgets::{chip, field},
};

const MAX_SUGGESTIONS: usize = 5;

pub struct FinishedForm {
    /// `None` while the user is still typing which game it is.
    game: Option<(i64, SharedString)>,
    entry_id: Option<i64>,
    title: Entity<InputState>,
    started_on: Entity<InputState>,
    finished_on: Entity<InputState>,
    system: Entity<InputState>,
    notes: Entity<TextareaState>,
    rating: Option<u8>,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl FinishedForm {
    /// Records a new playthrough, for `game_id` or for a game the user picks in the dialog.
    pub fn open_new(game_id: Option<i64>, window: &mut Window, cx: &mut App) {
        let game = game_id.and_then(|id| AppState::get(cx).game(id).cloned());
        let input = FinishedInput {
            started_on: game.as_ref().and_then(|game| game.data.started_on),
            finished_on: Some(Local::now().date_naive()),
            platform: game.as_ref().and_then(|game| game.data.platform.clone()),
            ..Default::default()
        };
        let game = game.map(|game| (game.id, game.data.title.into()));
        Self::open("Adicionar aos zerados", game, None, input, window, cx);
    }

    pub fn open_edit(entry: FinishedEntry, window: &mut Window, cx: &mut App) {
        let Some(game) = AppState::get(cx).game(entry.data.game_id) else {
            return;
        };
        let game = Some((game.id, game.data.title.clone().into()));
        Self::open(
            "Editar jogo zerado",
            game,
            Some(entry.id),
            entry.data,
            window,
            cx,
        );
    }

    fn open(
        heading: &'static str,
        game: Option<(i64, SharedString)>,
        entry_id: Option<i64>,
        input: FinishedInput,
        window: &mut Window,
        cx: &mut App,
    ) {
        let form = cx.new(|cx| Self::new(game, entry_id, input, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            let on_enter = form.clone();
            dialog
                .title(heading)
                .w(px(540.))
                .overlay_closable(false)
                .on_ok(move |_, window, cx| {
                    on_enter.update(cx, |form, cx| form.save(window, cx));
                    false
                })
                .child(form.clone())
        });
    }

    fn new(
        game: Option<(i64, SharedString)>,
        entry_id: Option<i64>,
        input: FinishedInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = text_input("", "Comece a digitar o título", window, cx);
        let system = text_input(
            input.platform.as_deref().unwrap_or_default(),
            "PC, PS5, NS2...",
            window,
            cx,
        );
        let subscriptions = [&title, &system]
            .into_iter()
            .map(|input| {
                cx.subscribe(input, |_, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
            })
            .collect();
        Self {
            game,
            entry_id,
            title,
            started_on: date_input(input.started_on, window, cx),
            finished_on: date_input(input.finished_on, window, cx),
            system,
            notes: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .placeholder("Rota, final, emulador, com quem jogou...")
                    .default_value(input.notes)
            }),
            rating: input.rating,
            saving: false,
            _subscriptions: subscriptions,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let title = self.title.read(cx).value().trim().to_owned();
        if self.game.is_none() && title.is_empty() {
            return notify_error("Diga qual jogo você zerou.", window, cx);
        }
        let dates = (
            format::parse_date(&self.started_on.read(cx).value()),
            format::parse_date(&self.finished_on.read(cx).value()),
        );
        let (Ok(started_on), Ok(finished_on)) = dates else {
            return notify_error("Use datas no formato dd/mm/aaaa.", window, cx);
        };
        if let (Some(start), Some(finish)) = (started_on, finished_on)
            && finish < start
        {
            return notify_error("O término está antes do início.", window, cx);
        }
        let system = self.system.read(cx).value().trim().to_owned();
        let mut input = FinishedInput {
            game_id: 0,
            started_on,
            finished_on,
            platform: (!system.is_empty()).then_some(system),
            notes: self.notes.read(cx).value().trim().to_owned(),
            rating: self.rating,
        };

        // Typing the exact title of a known game means that game, not a second copy.
        let known = self.game.as_ref().map(|(id, _)| *id).or_else(|| {
            let wanted = format::fold(&title);
            let games = &AppState::get(cx).library.games;
            games
                .iter()
                .find(|game| format::fold(&game.data.title) == wanted)
                .map(|game| game.id)
        });
        let entry_id = self.entry_id;
        self.saving = true;
        cx.notify();

        let form = cx.entity().downgrade();
        submit(
            window,
            cx,
            move |api| async move {
                input.game_id = match known {
                    Some(id) => id,
                    None => {
                        let game = GameInput {
                            title,
                            platform: input.platform.clone(),
                            ..Default::default()
                        };
                        let id = api.create_game(game).await?.id;
                        // A cover is nice to have; the user can pick one later.
                        api.match_game(id).await.ok();
                        id
                    }
                };
                match entry_id {
                    Some(id) => api.update_finished(id, input).await,
                    None => api.create_finished(input).await,
                }
            },
            move |result, window, cx| {
                form.update(cx, |form, cx| {
                    form.saving = false;
                    cx.notify();
                })
                .ok();
                if result.is_ok() {
                    window.close_dialog(cx);
                    window
                        .push_notification(Notification::success("Jogos zerados atualizados"), cx);
                }
                // A failure may come after the game was created, so refresh either way.
                AppState::global(cx).update(cx, |state, cx| state.reload(cx));
            },
        );
    }

    fn game_picker(&self, cx: &mut Context<Self>) -> Div {
        if let Some((_, title)) = &self.game {
            return field(
                "Jogo",
                div().font_weight(FontWeight::SEMIBOLD).child(title.clone()),
            );
        }
        let query = self.title.read(cx).value();
        let suggestions: Vec<(i64, SharedString)> = if query.trim().is_empty() {
            vec![]
        } else {
            let games = &AppState::get(cx).library.games;
            games
                .iter()
                .filter(|game| format::matches(&game.data.title, &query))
                .take(MAX_SUGGESTIONS)
                .map(|game| (game.id, game.data.title.clone().into()))
                .collect()
        };
        field("Jogo", Input::new(&self.title)).child(
            v_flex()
                .children(suggestions.into_iter().map(|(id, title)| {
                    h_flex()
                        .id(("suggestion", id as u64))
                        .h(px(30.))
                        .px_2()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(|this| this.bg(color(theme::RAISED)))
                        .child(title.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.game = Some((id, title.clone()));
                            cx.notify();
                        }))
                }))
                .when(!query.trim().is_empty(), |this| {
                    this.child(
                        div()
                            .px_2()
                            .pt_1()
                            .text_xs()
                            .text_color(color(theme::MUTED))
                            .child("Se o jogo não estiver no catálogo, ele será criado."),
                    )
                }),
        )
    }
}

impl Render for FinishedForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .pt_2()
            .gap_4()
            .child(self.game_picker(cx))
            .child(
                h_flex()
                    .gap_4()
                    .child(field("Início", Input::new(&self.started_on)).flex_1())
                    .child(field("Término", Input::new(&self.finished_on)).flex_1()),
            )
            .child(system_picker(&self.system, cx))
            .child(field(
                "Nota",
                h_flex().gap_1().children((1..=10_u8).map(|rating| {
                    let selected = self.rating == Some(rating);
                    chip(("rating", rating as usize), rating.to_string(), selected).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.rating = (!selected).then_some(rating);
                            cx.notify();
                        }),
                    )
                })),
            ))
            .child(field("Observação", Textarea::new(&self.notes)))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel")
                            .ghost()
                            .label("Cancelar")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("save")
                            .primary()
                            .label("Salvar")
                            .loading(self.saving)
                            .disabled(self.saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
