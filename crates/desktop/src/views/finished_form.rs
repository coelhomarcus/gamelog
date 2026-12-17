//! Dialog to record or edit a finished playthrough.

use chrono::Local;
use gpui_kit::component::{
    WindowExt as _, h_flex,
    input::{Textarea, TextareaState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AddPlatformGame, FinishedEntry, FinishedInput, LinkPlatformGame, Platform, PlatformGame,
};

use crate::{
    edit::Edit,
    state::{AppState, notify_error, submit},
    theme::{self, TypeScale as _, color},
    toast,
    views::{
        date_field::DateField,
        game_form::{COVER_WIDTH, date_input},
        playthrough_fields::{RatingPicker, playthrough_dates},
        system_select::{SystemSelect, chosen_system, system_select, version_fields},
    },
    widgets::{
        cover, cover_image, dialog_title, field, form_footer, open_form_dialog, platform_logo,
    },
};

/// The game that was finished.
enum Subject {
    Known(i64, SharedString),
    /// A game of an account that is not in the catalogue yet.
    Account(Box<PlatformGame>),
}

/// Everything the user can change in the form.
type Fields = ([SharedString; 3], [Option<String>; 2], Option<u8>);

pub struct FinishedForm {
    game: Subject,
    entry_id: Option<i64>,
    /// The account game the new entry stands for.
    source: Option<(Platform, String)>,
    started_on: Entity<DateField>,
    finished_on: Entity<DateField>,
    system: Entity<SystemSelect>,
    played_on: Entity<SystemSelect>,
    notes: Entity<TextareaState>,
    rating: Entity<RatingPicker>,
    saving: bool,
    /// The fields as the form opened, to tell whether anything was changed.
    opened: Option<Fields>,
}

impl FinishedForm {
    /// Records a new playthrough of a game of the catalogue.
    pub fn open_new(game_id: i64, window: &mut Window, cx: &mut App) {
        let Some(game) = AppState::get(cx).game(game_id) else {
            return;
        };
        let input = FinishedInput {
            started_on: game.data.started_on,
            finished_on: Some(Local::now().date_naive()),
            platform: game.data.platform.clone(),
            played_on: game.data.platform.clone(),
            ..Default::default()
        };
        let game = Subject::Known(game.id, game.data.title.clone().into());
        Self::open("Registrar jogo zerado", game, None, input, window, cx);
    }

    /// Starts from the dates and vote of an account. The user still reviews them, and nothing is
    /// created, not even the game, until they save.
    pub fn open_from_account(source: &PlatformGame, window: &mut Window, cx: &mut App) {
        let known = source.game_id.and_then(|id| AppState::get(cx).game(id));
        let platform = (source.system.clone()).or_else(|| known?.data.platform.clone());
        let input = FinishedInput {
            started_on: source.started_on,
            finished_on: source.finished_on,
            played_on: platform.clone(),
            platform,
            rating: source.rating,
            ..Default::default()
        };
        let game = match known {
            Some(game) => Subject::Known(game.id, game.data.title.clone().into()),
            None => Subject::Account(Box::new(source.clone())),
        };
        let form = Self::open("Registrar jogo zerado", game, None, input, window, cx);
        form.update(cx, |form, _| {
            form.source = Some((source.platform, source.external_id.clone()));
        });
    }

    pub fn open_edit(entry: FinishedEntry, window: &mut Window, cx: &mut App) {
        let Some(game) = AppState::get(cx).game(entry.data.game_id) else {
            return;
        };
        let game = Subject::Known(game.id, game.data.title.clone().into());
        let id = Some(entry.id);
        Self::open("Editar registro", game, id, entry.data, window, cx);
    }

    fn open(
        action: &'static str,
        game: Subject,
        entry_id: Option<i64>,
        input: FinishedInput,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let name = match &game {
            Subject::Known(_, name) => name.clone(),
            Subject::Account(source) => source.name.clone().into(),
        };
        let form = cx.new(|cx| Self::new(game, entry_id, input, window, cx));
        let shown = form.clone();
        let edited = form.clone();
        let is_dirty = move |cx: &App| edited.read(cx).is_dirty(cx);
        open_form_dialog(window, cx, is_dirty, move |dialog, _, cx| {
            let on_enter = shown.clone();
            dialog
                .title(dialog_title(action, Some(name.clone())))
                .w(theme::DIALOG_MD)
                .centered()
                .footer(Self::footer(&shown, cx))
                .on_ok(move |_, window, cx| {
                    on_enter.update(cx, |form, cx| form.save(window, cx));
                    false
                })
                .child(shown.clone())
        });
        form
    }

    fn new(
        game: Subject,
        entry_id: Option<i64>,
        input: FinishedInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut form = Self {
            game,
            entry_id,
            source: None,
            started_on: date_input(input.started_on, window, cx),
            finished_on: date_input(input.finished_on, window, cx),
            system: system_select(input.platform.as_deref(), window, cx),
            played_on: system_select(input.played_on.as_deref(), window, cx),
            notes: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(5)
                    .placeholder("O que achou? Rota, final, com quem jogou...")
                    .default_value(input.notes)
            }),
            rating: cx.new(|_| RatingPicker::new(input.rating)),
            saving: false,
            opened: None,
        };
        form.opened = Some(form.fields(cx));
        form
    }

    fn fields(&self, cx: &App) -> Fields {
        (
            [
                self.started_on.read(cx).text(cx),
                self.finished_on.read(cx).text(cx),
                self.notes.read(cx).value(),
            ],
            [&self.system, &self.played_on].map(|system| chosen_system(system, cx)),
            self.rating.read(cx).rating,
        )
    }

    /// Something was changed since the form opened.
    fn is_dirty(&self, cx: &App) -> bool {
        self.opened.as_ref() != Some(&self.fields(cx))
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let dates = (
            self.started_on.read(cx).date(cx),
            self.finished_on.read(cx).date(cx),
        );
        let (Ok(started_on), Ok(finished_on)) = dates else {
            return notify_error("Use datas no formato dd/mm/aaaa.", window, cx);
        };
        if let (Some(start), Some(finish)) = (started_on, finished_on)
            && finish < start
        {
            return notify_error("O término está antes do início.", window, cx);
        }
        let mut input = FinishedInput {
            game_id: match &self.game {
                Subject::Known(id, _) => *id,
                // It gets an id when it is added, below.
                Subject::Account(_) => 0,
            },
            started_on,
            finished_on,
            platform: chosen_system(&self.system, cx),
            played_on: chosen_system(&self.played_on, cx),
            notes: self.notes.read(cx).value().trim().to_owned(),
            rating: self.rating.read(cx).rating,
        };

        let to_add = match &self.game {
            Subject::Known(..) => None,
            Subject::Account(source) => Some(AddPlatformGame {
                platform: source.platform,
                external_id: source.external_id.clone(),
                game_id: None,
                status: None,
            }),
        };
        let entry_id = self.entry_id;
        let source = self.source.clone();
        self.saving = true;
        cx.notify();

        let form = cx.entity().downgrade();
        submit(
            window,
            cx,
            move |api| async move {
                let mut edits = Vec::new();
                if let Some(request) = to_add {
                    let platform = request.platform;
                    let external_id = request.external_id.clone();
                    let game = api.clone().add_platform_game(request).await?;
                    input.game_id = game.id;
                    let game_id = game.id;
                    edits.push(Edit::from(game));
                    edits.push(Edit::Linked {
                        platform,
                        external_id,
                        game_id,
                    });
                }
                if let Some(id) = entry_id {
                    edits.push(Edit::Finished(api.update_finished(id, input).await?));
                    return Ok(edits);
                }
                let entry = api.create_finished(input).await?;
                edits.push(Edit::FinishedCreated(entry.clone()));
                if let Some((platform, external_id)) = source {
                    let link = LinkPlatformGame {
                        platform,
                        external_id,
                        game_id: Some(entry.data.game_id),
                        finished_id: Some(entry.id),
                    };
                    // The entry is already saved. Reporting this as a failure would invite
                    // the user to save it twice; the link can be made later.
                    if let Ok(linked) = api.link_platform_game(link).await {
                        edits.push(Edit::from(linked));
                    }
                }
                Ok(edits)
            },
            move |result, window, cx| {
                form.update(cx, |form, cx| {
                    form.saving = false;
                    cx.notify();
                })
                .ok();
                let state = AppState::global(cx);
                match result {
                    Ok(edits) => {
                        window.close_dialog(cx);
                        if entry_id.is_none() {
                            toast::finished("Zerado registrado", window, cx);
                        } else {
                            toast::success("Jogos zerados atualizados", window, cx);
                        }
                        state.update(cx, |state, cx| state.apply(edits, cx));
                    }
                    // A failure may come after the game was created.
                    Err(_) => state.update(cx, |state, cx| state.reload(cx)),
                }
            },
        );
    }

    /// The buttons, for the foot of the dialog that shows `form`.
    fn footer(form: &Entity<Self>, cx: &App) -> Div {
        let this = form.read(cx);
        let saving = this.saving;
        let label = match this.entry_id {
            Some(_) => "Salvar",
            None => "Registrar zerado",
        };
        let form = form.clone();
        form_footer(None, label, saving, move |window, cx| {
            form.update(cx, |form, cx| form.save(window, cx));
        })
    }

    /// What the review is about: cover, title and who made the game.
    fn subject(&self, cx: &mut App) -> Div {
        let column = v_flex().flex_none().w(COVER_WIDTH).gap_3();
        match &self.game {
            // The name is in the title of the dialog.
            Subject::Known(id, _) => {
                let game = AppState::get(cx).game(*id).map(|game| game.data.clone());
                column
                    .children(game.as_ref().map(|game| cover(game, COVER_WIDTH, cx)))
                    .children(game.and_then(|game| game.developer).map(|developer| {
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child(developer)
                    }))
            }
            Subject::Account(source) => column
                .child(cover_image(
                    &source.name,
                    source.cover(),
                    source.cover_explicit(),
                    COVER_WIDTH,
                    cx,
                ))
                .child(h_flex().child(platform_logo("source-platform", source.platform, px(18.)))),
        }
    }
}

impl Render for FinishedForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controls = v_flex()
            .flex_1()
            .min_w_0()
            .gap_5()
            .child(self.rating.clone())
            .child(playthrough_dates(&self.started_on, &self.finished_on))
            .child(version_fields(&self.system, &self.played_on))
            .child(field("Avaliação", Textarea::new(&self.notes)));
        h_flex()
            .pt_2()
            .items_start()
            .gap_6()
            .child(self.subject(cx))
            .child(controls)
    }
}
