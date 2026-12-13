//! Dialog to add or edit a game, plus the form fields other dialogs reuse.

use chrono::NaiveDate;
use gamelog_shared::{GameInput, GameStatus};
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, notify_error, submit},
    systems::{self, SYSTEMS},
    toast,
    widgets::{chip, cover, field, system_chip},
};

pub struct GameForm {
    id: Option<i64>,
    /// Fields without a control keep their value from here.
    game: GameInput,
    title: Entity<InputState>,
    /// Short code of the system, as `systems::SYSTEMS` has it.
    system: Option<SharedString>,
    started_on: Entity<InputState>,
    cover_url: Entity<InputState>,
    notes: Entity<TextareaState>,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl GameForm {
    pub fn open_new(game: GameInput, window: &mut Window, cx: &mut App) {
        Self::open("Adicionar jogo", None, game, window, cx);
    }

    pub fn open_edit(id: i64, game: GameInput, window: &mut Window, cx: &mut App) {
        Self::open("Editar jogo", Some(id), game, window, cx);
    }

    fn open(
        heading: &'static str,
        id: Option<i64>,
        game: GameInput,
        window: &mut Window,
        cx: &mut App,
    ) {
        let form = cx.new(|cx| Self::new(id, game, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            let on_enter = form.clone();
            dialog
                .title(heading)
                .w(px(620.))
                .centered()
                .overlay_closable(false)
                .on_ok(move |_, window, cx| {
                    on_enter.update(cx, |form, cx| form.save(window, cx));
                    false
                })
                .child(form.clone())
        });
    }

    fn new(id: Option<i64>, game: GameInput, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = text_input(&game.title, "Título", window, cx);
        let system = game.platform.clone().map(SharedString::from);
        let cover_url = text_input(
            game.cover_url.as_deref().unwrap_or_default(),
            "https://...",
            window,
            cx,
        );
        let subscriptions: Vec<Subscription> =
            vec![cx.subscribe(&cover_url, |this, input, event, cx| {
                // Wait until the address is complete before loading the preview.
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let url = input.read(cx).value().trim().to_owned();
                    this.set_cover(url);
                    cx.notify();
                }
            })];
        Self {
            id,
            title,
            system,
            started_on: date_input(game.started_on, window, cx),
            cover_url,
            notes: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .default_value(game.notes.clone())
            }),
            game,
            saving: false,
            _subscriptions: subscriptions,
        }
    }

    fn set_cover(&mut self, url: String) {
        let url = (!url.is_empty()).then_some(url);
        if self.game.cover_url != url {
            self.game.cover_url = url;
            // The flag described the previous image.
            self.game.cover_explicit = false;
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let title = self.title.read(cx).value().trim().to_owned();
        if title.is_empty() {
            return notify_error("O jogo precisa de um título.", window, cx);
        }
        let Ok(started_on) = format::parse_date(&self.started_on.read(cx).value()) else {
            return notify_error("Use a data no formato dd/mm/aaaa.", window, cx);
        };
        let cover_url = self.cover_url.read(cx).value().trim().to_owned();
        if !cover_url.is_empty() && !cover_url.starts_with("https://") {
            return notify_error(
                "O endereço da capa precisa começar com https://",
                window,
                cx,
            );
        }
        self.set_cover(cover_url);
        let input = GameInput {
            title,
            platform: self.system.as_ref().map(|system| system.to_string()),
            started_on,
            notes: self.notes.read(cx).value().trim().to_owned(),
            ..self.game.clone()
        };
        let id = self.id;
        self.saving = true;
        cx.notify();

        let form = cx.entity().downgrade();
        submit(
            window,
            cx,
            move |api| async move {
                match id {
                    Some(id) => api.update_game(id, input).await,
                    None => api.create_game(input).await,
                }
            },
            move |result, window, cx| {
                form.update(cx, |form, cx| {
                    form.saving = false;
                    cx.notify();
                })
                .ok();
                if let Ok(game) = result {
                    window.close_dialog(cx);
                    let message = format!("{} salvo", game.data.title);
                    toast::success(message, window, cx);
                    AppState::global(cx).update(cx, |state, cx| state.reload(cx));
                }
            },
        );
    }
}

impl Render for GameForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let statuses = GameStatus::ALL
            .into_iter()
            .map(|status| (Some(status), format::status(status)))
            .chain([(None, "Nenhum")]);
        v_flex()
            .pt_2()
            .gap_4()
            .child(
                h_flex()
                    .items_start()
                    .gap_5()
                    .child(cover(&self.game, px(128.), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_4()
                            .child(field("Título", Input::new(&self.title)))
                            .child(field(
                                "Situação",
                                h_flex()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .children(statuses.enumerate().map(
                                        |(index, (status, label))| {
                                            chip(
                                                ("status", index),
                                                label,
                                                self.game.status == status,
                                            )
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.game.status = status;
                                                    cx.notify();
                                                }),
                                            )
                                        },
                                    )),
                            )),
                    ),
            )
            .child(system_picker(self.system.as_deref(), cx, {
                let form = cx.entity().downgrade();
                move |system, cx| {
                    form.update(cx, |form, cx| {
                        form.system = system;
                        cx.notify();
                    })
                    .ok();
                }
            }))
            .child(
                h_flex()
                    .gap_4()
                    .child(field("Começou em", Input::new(&self.started_on)).w(px(150.)))
                    .child(
                        field("Endereço da capa", Input::new(&self.cover_url))
                            .flex_1()
                            .min_w_0(),
                    ),
            )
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

pub fn text_input(
    value: &str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let value = value.to_owned();
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

pub fn date_input(
    date: Option<NaiveDate>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .mask_pattern("99/99/9999")
            .placeholder("dd/mm/aaaa")
            .default_value(date.map(format::date).unwrap_or_default())
    })
}

/// One button per system, with its full name. The one picked is stored by its short code, which
/// badges show. A system typed in older versions and not on the list keeps a button of its own.
pub fn system_picker(
    current: Option<&str>,
    cx: &App,
    on_pick: impl Fn(Option<SharedString>, &mut App) + Clone + 'static,
) -> Div {
    let mut offered: Vec<(SharedString, SharedString)> = SYSTEMS
        .iter()
        .map(|system| (system.code.into(), system.name.into()))
        .collect();
    for known in AppState::get(cx).known_systems() {
        if systems::find(&known).is_none() {
            offered.push((known.clone(), known));
        }
    }
    let picked = |code: &str| current.is_some_and(|current| current.eq_ignore_ascii_case(code));
    field(
        "Plataforma",
        h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(offered.into_iter().map(|(code, name)| {
                let selected = picked(&code);
                let on_pick = on_pick.clone();
                system_chip(
                    SharedString::from(format!("pick-{code}")),
                    &code,
                    name,
                    selected,
                )
                .on_click(move |_, _, cx| {
                    // A second click on the one picked leaves the game without a system.
                    on_pick((!selected).then(|| code.clone()), cx);
                })
            })),
    )
}
