//! The form to add or edit a game, plus the form fields other dialogs reuse.

use std::{path::PathBuf, rc::Rc};

use chrono::{Datelike, Local, NaiveDate};
use gamelog_shared::{FinishedInput, GameInput, GameStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    edit::Edit,
    format, launcher,
    state::{AppState, Route, notify_error, submit},
    theme::{self, color},
    toast,
    views::{
        date_field::DateField,
        playthrough_fields::{RatingPicker, playthrough_dates},
        system_select::{SystemSelect, chosen_system, system_field, system_select},
    },
    widgets::{choice, choices, cover, dialog_title, field, form_footer, open_form_dialog},
};

type OnBack = Rc<dyn Fn(&mut App)>;

/// Everything the user can change in the form.
type Fields = (
    [SharedString; 6],
    Option<String>,
    Option<u8>,
    Option<GameStatus>,
    bool,
);

pub struct GameForm {
    /// `None` until the game is on the server.
    id: Option<i64>,
    /// Fields without a control keep their value from here.
    game: GameInput,
    /// Title and cover are typed. A game found in a search already has them.
    is_typed: bool,
    /// The game being added is already finished, so saving also records the playthrough.
    is_finished: bool,
    title: Entity<InputState>,
    system: Entity<SystemSelect>,
    started_on: Entity<DateField>,
    finished_on: Entity<DateField>,
    rating: Entity<RatingPicker>,
    cover_url: Entity<InputState>,
    notes: Entity<TextareaState>,
    /// The program, shortcut or file of an emulator that opens the game on this computer.
    launch: Entity<InputState>,
    /// Offered beside the other buttons when there is somewhere to go back to.
    on_back: Option<OnBack>,
    saving: bool,
    /// The fields as the form opened, to tell whether anything was changed.
    opened: Option<Fields>,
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
        action: &'static str,
        id: Option<i64>,
        game: GameInput,
        window: &mut Window,
        cx: &mut App,
    ) {
        let form = cx.new(|cx| Self::new(id, game, None, window, cx));
        let edited = form.clone();
        let is_dirty = move |cx: &App| edited.read(cx).is_dirty(cx);
        open_form_dialog(window, cx, is_dirty, move |dialog, _, cx| {
            let on_enter = form.clone();
            dialog
                .title(Self::title(action, &form, cx))
                .w(theme::DIALOG_MD)
                .centered()
                .footer(Self::footer(&form, cx))
                .on_ok(move |_, window, cx| {
                    on_enter.update(cx, |form, cx| form.save(window, cx));
                    false
                })
                .child(form.clone())
        });
    }

    pub fn new(
        id: Option<i64>,
        game: GameInput,
        on_back: Option<OnBack>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = text_input(&game.title, "Título", window, cx);
        let cover_url = text_input(
            game.cover_url.as_deref().unwrap_or_default(),
            "https://...",
            window,
            cx,
        );
        let mut subscriptions: Vec<Subscription> = vec![
            cx.subscribe(&title, |_, _, event, cx| {
                // The warning about a game with the same title follows the typing.
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&cover_url, |this, input, event, cx| {
                // Wait until the address is complete before loading the preview.
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let url = input.read(cx).value().trim().to_owned();
                    this.set_cover(url);
                    cx.notify();
                }
            }),
        ];
        let launch = (id.and_then(|id| AppState::get(cx).config.launches.get(&id)))
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let launch = text_input(&launch, r"C:\Jogos\...", window, cx);
        subscriptions.push(cx.subscribe(&launch, |_, _, event, cx| {
            // The hint below follows what the file is.
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        let was_found =
            game.igdb_id.is_some() || game.vndb_id.is_some() || game.steam_app_id.is_some();
        let mut form = Self {
            id,
            is_typed: id.is_some() || !was_found,
            is_finished: false,
            title,
            system: system_select(game.platform.as_deref(), window, cx),
            started_on: date_input(game.started_on, window, cx),
            finished_on: date_input(Some(Local::now().date_naive()), window, cx),
            rating: cx.new(|_| RatingPicker::new(None)),
            launch,
            cover_url,
            notes: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .default_value(game.notes.clone())
            }),
            game,
            on_back,
            saving: false,
            opened: None,
            _subscriptions: subscriptions,
        };
        form.opened = Some(form.fields(cx));
        form
    }

    fn fields(&self, cx: &App) -> Fields {
        let [title, cover_url, launch] =
            [&self.title, &self.cover_url, &self.launch].map(|input| input.read(cx).value());
        let [started_on, finished_on] =
            [&self.started_on, &self.finished_on].map(|date| date.read(cx).text(cx));
        (
            [
                title,
                started_on,
                finished_on,
                cover_url,
                self.notes.read(cx).value(),
                launch,
            ],
            chosen_system(&self.system, cx),
            self.rating.read(cx).rating,
            self.game.status,
            self.is_finished,
        )
    }

    /// Something was changed since the form opened.
    pub fn is_dirty(&self, cx: &App) -> bool {
        self.opened.as_ref() != Some(&self.fields(cx))
    }

    fn set_cover(&mut self, url: String) {
        let url = (!url.is_empty()).then_some(url);
        if self.game.cover_url != url {
            self.game.cover_url = url;
            // The flag described the previous image.
            self.game.cover_explicit = false;
        }
    }

    /// The game and, when it is already finished, its playthrough. Fails with what to tell the user.
    fn input(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(GameInput, Option<FinishedInput>), &'static str> {
        let title = self.title.read(cx).value().trim().to_owned();
        if title.is_empty() {
            return Err("O jogo precisa de um título.");
        }
        let parse = |date: &Entity<DateField>| {
            date.read(cx)
                .date(cx)
                .map_err(|()| "Use datas no formato dd/mm/aaaa.")
        };
        let started_on = parse(&self.started_on)?;
        let finished_on = match self.is_finished {
            true => parse(&self.finished_on)?,
            false => None,
        };
        if let (Some(start), Some(finish)) = (started_on, finished_on)
            && finish < start
        {
            return Err("O término está antes do início.");
        }
        let cover_url = self.cover_url.read(cx).value().trim().to_owned();
        if !cover_url.is_empty() && !cover_url.starts_with("https://") {
            return Err("O endereço da capa precisa começar com https://");
        }
        self.set_cover(cover_url);
        let platform = chosen_system(&self.system, cx);
        let notes = self.notes.read(cx).value().trim().to_owned();
        let mut game = GameInput {
            title,
            platform: platform.clone(),
            started_on,
            notes,
            ..self.game.clone()
        };
        if !self.is_finished {
            return Ok((game, None));
        }
        // What was typed is about the playthrough, and a finished game has no status.
        game.status = None;
        game.started_on = None;
        let playthrough = FinishedInput {
            started_on,
            finished_on,
            platform,
            notes: std::mem::take(&mut game.notes),
            rating: self.rating.read(cx).rating,
            ..Default::default()
        };
        Ok((game, Some(playthrough)))
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let (game, playthrough) = match self.input(cx) {
            Ok(input) => input,
            Err(problem) => return notify_error(problem, window, cx),
        };
        let launch = self.launch_path(cx);
        let id = self.id;
        self.saving = true;
        cx.notify();

        let form = cx.entity().downgrade();
        submit(
            window,
            cx,
            move |api| async move {
                let game = match id {
                    Some(id) => api.update_game(id, game).await?,
                    None => api.create_game(game).await?,
                };
                let Some(mut playthrough) = playthrough else {
                    return Ok((game, Ok(None)));
                };
                playthrough.game_id = game.id;
                let recorded = api.create_finished(playthrough).await.map(Some);
                Ok((game, recorded))
            },
            move |result, window, cx| {
                form.update(cx, |form, cx| {
                    form.saving = false;
                    if let Ok((game, _)) = &result {
                        // If only the playthrough failed, trying again must not add a second game.
                        form.id = Some(game.id);
                    }
                    cx.notify();
                })
                .ok();
                let Ok((game, recorded)) = result else { return };
                set_launch(game.id, launch, window, cx);
                let title = game.data.title.clone();
                let mut edits = vec![Edit::Game(game)];
                match recorded {
                    Ok(entry) => {
                        edits.extend(entry.map(Edit::FinishedCreated));
                        window.close_dialog(cx);
                        toast::success(format!("{title} salvo"), window, cx);
                    }
                    Err(error) => notify_error(error.to_string(), window, cx),
                }
                AppState::global(cx).update(cx, |state, cx| state.apply(edits, cx));
            },
        );
    }

    /// What "Como abrir" holds. Explorer's "Copiar como caminho" puts quotes around it.
    fn launch_path(&self, cx: &App) -> Option<PathBuf> {
        let path = self.launch.read(cx).value();
        let path = path.trim().trim_matches('"').trim();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    fn choose_launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Escolher".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let path = path.display().to_string();
                this.launch
                    .update(cx, |input, cx| input.set_value(path, window, cx));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// "Como abrir", with what the chosen file will do.
    fn launch_field(&self, cx: &mut Context<Self>) -> Div {
        let hint = match self.launch_path(cx) {
            None => "Um programa, um atalho ou a ROM de um emulador. Vazio, o jogo abre pela Steam quando ela o tem.".to_owned(),
            Some(path) if launcher::is_program(&path) => "O GameLog abre esse programa para jogar.".to_owned(),
            Some(_) => match chosen_system(&self.system, cx) {
                None => "Escolha a plataforma, para o GameLog saber qual emulador abre esse arquivo.".to_owned(),
                Some(system) if has_emulator(&system, cx) => {
                    format!("Abre no emulador de {system}, definido em Configurações.")
                }
                Some(system) => {
                    format!("Defina em Configurações o emulador de {system}, que abre esse arquivo.")
                }
            },
        };
        field(
            "Como abrir neste computador",
            v_flex()
                .gap_1p5()
                .child(
                    h_flex()
                        .gap_2()
                        .child(Input::new(&self.launch).cleanable(true).flex_1())
                        .child(Button::new("choose-launch").label("Escolher…").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.choose_launch(window, cx);
                            }),
                        )),
                )
                .child(div().text_xs().text_color(color(theme::MUTED)).child(hint)),
        )
    }

    /// A game of the catalogue with the title of the one being added.
    fn namesake(&self, cx: &App) -> Option<i64> {
        if self.id.is_some() {
            return None;
        }
        let title = format::fold(self.title.read(cx).value().trim());
        AppState::get(cx)
            .library
            .games
            .iter()
            .find(|game| format::fold(&game.data.title) == title)
            .map(|game| game.id)
    }

    fn heading(&self) -> Div {
        if self.is_typed {
            return field("Título", Input::new(&self.title));
        }
        let details: Vec<String> = self
            .game
            .release_date
            .map(|date| date.year().to_string())
            .into_iter()
            .chain(self.game.developer.clone())
            .collect();
        // The name is in the title of the dialog.
        div()
            .text_sm()
            .text_color(color(theme::MUTED))
            .child(details.join(", "))
    }

    /// "Zerado" is no status: it records a playthrough. An existing game does that on its page.
    fn standing(&self, is_new: bool, cx: &mut Context<Self>) -> Div {
        let statuses = GameStatus::ALL
            .into_iter()
            .map(|status| (Some(status), format::status(status)))
            .chain([(None, "Nenhum")]);
        let statuses: Vec<_> = statuses
            .enumerate()
            .map(|(index, (status, label))| {
                let selected = !self.is_finished && self.game.status == status;
                choice(("status", index), label, selected).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.game.status = status;
                        this.is_finished = false;
                        cx.notify();
                    },
                ))
            })
            .collect();
        let finished = is_new.then(|| {
            choice("finished", "Zerado", self.is_finished).on_click(cx.listener(
                |this, _, _, cx| {
                    this.is_finished = true;
                    cx.notify();
                },
            ))
        });
        field("Situação", choices(finished.into_iter().chain(statuses)))
    }

    /// The title of the dialog that shows `form`. A game found in a search has its name there; a
    /// typed one has it in a field.
    pub fn title(action: &'static str, form: &Entity<Self>, cx: &App) -> AnyElement {
        let this = form.read(cx);
        let name = (this.id.is_some() || !this.is_typed).then(|| this.game.title.clone().into());
        dialog_title(action, name)
    }

    /// The buttons, for the foot of the dialog that shows `form`.
    pub fn footer(form: &Entity<Self>, cx: &App) -> Div {
        let this = form.read(cx);
        let back = this
            .on_back
            .clone()
            .filter(|_| this.id.is_none())
            .map(|back| {
                Button::new("back")
                    .ghost()
                    .icon(IconName::ArrowLeft)
                    .label("Voltar à busca")
                    .disabled(this.saving)
                    .on_click(move |_, _, cx| back(cx))
            });
        let form = form.clone();
        form_footer(back, this.saving, move |window, cx| {
            form.update(cx, |form, cx| form.save(window, cx));
        })
    }
}

impl Render for GameForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `id` is also set when only the playthrough could not be saved.
        let is_new = self.id.is_none() || self.is_finished;
        let namesake = self.namesake(cx).map(|id| {
            h_flex()
                .gap_3()
                .text_sm()
                .text_color(color(theme::GOLD))
                .child("Já existe um jogo com esse título no catálogo.")
                .child(Button::new("namesake").small().label("Ver jogo").on_click(
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        AppState::navigate(Route::Game(id), cx);
                    },
                ))
        });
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
                            .child(self.heading())
                            .children(namesake)
                            .child(self.standing(is_new, cx)),
                    ),
            )
            .when(self.is_finished, |this| {
                this.child(self.rating.clone())
                    .child(playthrough_dates(&self.started_on, &self.finished_on))
            })
            .child(
                h_flex()
                    .gap_4()
                    .child(system_field(&self.system).flex_1().min_w_0())
                    .when(!self.is_finished, |this| {
                        this.child(field("Começou em", self.started_on.clone()).w(px(170.)))
                    }),
            )
            .child(self.launch_field(cx))
            .when(self.is_typed, |this| {
                this.child(field(
                    "Endereço da capa (opcional)",
                    Input::new(&self.cover_url),
                ))
            })
            .child(field(
                if self.is_finished {
                    "Avaliação"
                } else {
                    "Observação"
                },
                Textarea::new(&self.notes),
            ))
    }
}

/// Keeps on this computer how a game opens, or forgets it when `path` is `None`.
fn set_launch(game_id: i64, path: Option<PathBuf>, window: &mut Window, cx: &mut App) {
    let saved = AppState::global(cx).update(cx, |state, cx| {
        let launches = &mut state.config.launches;
        let before = match &path {
            Some(path) => launches.insert(game_id, path.clone()),
            None => launches.remove(&game_id),
        };
        if before == path {
            return Ok(());
        }
        state.revision += 1;
        cx.notify();
        state.config.save()
    });
    if let Err(error) = saved {
        notify_error(
            format!("Não foi possível salvar como abrir o jogo: {error}"),
            window,
            cx,
        );
    }
}

fn has_emulator(system: &str, cx: &App) -> bool {
    let emulators = &AppState::get(cx).config.emulators;
    emulators
        .keys()
        .any(|code| code.eq_ignore_ascii_case(system))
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

pub fn date_input(date: Option<NaiveDate>, window: &mut Window, cx: &mut App) -> Entity<DateField> {
    cx.new(|cx| DateField::new(date, window, cx))
}
