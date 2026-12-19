//! The form to add or edit a game, plus the form fields other dialogs reuse. Each [`Purpose`] asks
//! only what matters to it: a wish has no dates, and a finished game has no status.

use crate::widgets::Button;
use std::rc::Rc;

use chrono::{Datelike, Local, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, WindowExt as _, h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedInput, GameInput, GameStatus};

use crate::{
    edit::Edit,
    format,
    state::{AppState, notify_error, submit},
    theme::{self, TypeScale as _, color},
    toast,
    views::{
        date_field::DateField,
        finished_form::FinishedForm,
        game_page::status_icon,
        playthrough_fields::{RatingPicker, playthrough_dates},
        system_select::{SystemSelect, chosen_system, system_field, system_select, version_fields},
    },
    widgets::{Glassy as _, cover, dialog_title, field, form_footer, open_form_dialog, tag},
};

/// Of the cover beside the fields, the same in every form about a game.
pub const COVER_WIDTH: Pixels = px(184.);

type OnBack = Rc<dyn Fn(&mut App)>;

/// Everything the user can change in the form.
type Fields = (
    [SharedString; 5],
    Option<String>,
    Option<u8>,
    Option<GameStatus>,
    bool,
);

/// What the form is open for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A game of the catalogue, with everything it has.
    Edit,
    /// A game enters the diary: where the user stands with it.
    Diary,
    /// A game the catalogue does not have was finished: how it went.
    Finished,
    /// A game the user wants to have one day.
    Wish,
}

impl Purpose {
    /// Why a new game would start with `status`.
    pub fn of(status: GameStatus) -> Self {
        match status {
            GameStatus::Wishlist => Self::Wish,
            _ => Self::Diary,
        }
    }

    /// What the dialog says it does.
    pub fn action(self) -> &'static str {
        match self {
            Self::Edit => "Editar jogo",
            Self::Diary => "Adicionar ao Backlog",
            Self::Finished => "Registrar jogo zerado",
            Self::Wish => "Adicionar à Wishlist",
        }
    }

    fn save_label(self) -> &'static str {
        match self {
            Self::Edit => "Salvar",
            Self::Diary => "Adicionar ao Backlog",
            Self::Finished => "Registrar zerado",
            Self::Wish => "Adicionar à Wishlist",
        }
    }

    fn saved(self, title: &str) -> String {
        match self {
            Self::Edit => format!("{title} salvo"),
            Self::Diary => format!("{title} entrou no Backlog"),
            Self::Finished => format!("{title} entrou nos zerados"),
            Self::Wish => format!("{title} entrou na Wishlist"),
        }
    }

    fn notes_hint(self) -> &'static str {
        match self {
            Self::Edit | Self::Diary => "Algo para lembrar sobre esse jogo",
            Self::Finished => "O que achou? Rota, final, emulador, com quem jogou...",
            Self::Wish => "Quem indicou, qual edição, quanto vale pagar...",
        }
    }

    /// Whether the day the user began the game is asked, for one that is not finished.
    fn asks_start(self, status: Option<GameStatus>) -> bool {
        match self {
            Self::Edit => true,
            // Nobody has begun a game that is still waiting.
            Self::Diary => matches!(
                status,
                Some(
                    GameStatus::Playing
                        | GameStatus::Ongoing
                        | GameStatus::Paused
                        | GameStatus::Dropped
                )
            ),
            Self::Finished | Self::Wish => false,
        }
    }
}

pub struct GameForm {
    purpose: Purpose,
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
    /// Of a finished game.
    played_on: Entity<SystemSelect>,
    started_on: Entity<DateField>,
    finished_on: Entity<DateField>,
    rating: Entity<RatingPicker>,
    cover_url: Entity<InputState>,
    notes: Entity<TextareaState>,
    /// Offered beside the other buttons when there is somewhere to go back to.
    on_back: Option<OnBack>,
    saving: bool,
    /// The fields as the form opened, to tell whether anything was changed.
    opened: Option<Fields>,
    _subscriptions: Vec<Subscription>,
}

impl GameForm {
    pub fn open_edit(id: i64, game: GameInput, window: &mut Window, cx: &mut App) {
        Self::open(Purpose::Edit, Some(id), game, window, cx);
    }

    fn open(purpose: Purpose, id: Option<i64>, game: GameInput, window: &mut Window, cx: &mut App) {
        let form = cx.new(|cx| Self::new(purpose, id, game, None, window, cx));
        let edited = form.clone();
        let is_dirty = move |cx: &App| edited.read(cx).is_dirty(cx);
        open_form_dialog(window, cx, is_dirty, move |dialog, _, cx| {
            let on_enter = form.clone();
            dialog
                .title(Self::title(&form, cx))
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
        purpose: Purpose,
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
        let subscriptions: Vec<Subscription> = vec![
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
        let mut form = Self {
            purpose,
            id,
            is_typed: id.is_some() || !was_found(&game),
            is_finished: purpose == Purpose::Finished,
            title,
            system: system_select(game.platform.as_deref(), window, cx),
            played_on: system_select(game.platform.as_deref(), window, cx),
            started_on: date_input(game.started_on, window, cx),
            finished_on: date_input(Some(Local::now().date_naive()), window, cx),
            rating: cx.new(|_| RatingPicker::new(None)),
            cover_url,
            notes: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .placeholder(purpose.notes_hint())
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
        let [title, cover_url] = [&self.title, &self.cover_url].map(|input| input.read(cx).value());
        let [started_on, finished_on] =
            [&self.started_on, &self.finished_on].map(|date| date.read(cx).text(cx));
        (
            [
                title,
                started_on,
                finished_on,
                cover_url,
                self.notes.read(cx).value(),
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

    /// The day the game was begun is on screen, so what it says counts.
    fn asks_start(&self) -> bool {
        self.is_finished || self.purpose.asks_start(self.game.status)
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
        let parse = |is_asked: bool, date: &Entity<DateField>| match is_asked {
            true => (date.read(cx).date(cx)).map_err(|()| "Use datas no formato dd/mm/aaaa."),
            false => Ok(None),
        };
        let started_on = parse(self.asks_start(), &self.started_on)?;
        let finished_on = parse(self.is_finished, &self.finished_on)?;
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
            played_on: chosen_system(&self.played_on, cx),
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
        let id = self.id;
        // Where the game went, whatever the dialog was first opened for.
        let went_to = match self.is_finished {
            true => Purpose::Finished,
            false => self.purpose,
        };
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
                let message = went_to.saved(&game.data.title);
                let mut edits = vec![Edit::from(game)];
                // The dialog stays open while the playthrough is left to save.
                match recorded {
                    Ok(entry) => {
                        edits.extend(entry.map(Edit::FinishedCreated));
                        window.close_dialog(cx);
                        if went_to == Purpose::Finished {
                            toast::finished(message, window, cx);
                        } else {
                            toast::success(message, window, cx);
                        }
                    }
                    Err(error) => notify_error(error.to_string(), window, cx),
                }
                AppState::global(cx).update(cx, |state, cx| state.apply(edits, cx));
            },
        );
    }

    /// A game of the catalogue with the title of the one being added.
    fn namesake(&self, cx: &App) -> Option<i64> {
        if self.id.is_some() {
            return None;
        }
        namesake(&self.title.read(cx).value(), cx)
    }

    /// The warning about the game of the same title, and what to do with that one instead.
    fn namesake_line(&self, cx: &App) -> Option<Div> {
        let id = self.namesake(cx)?;
        let is_finished = self.is_finished;
        let button = Button::new("namesake")
            .glassy()
            .label(match is_finished {
                true => "Registrar nele",
                false => "Ver jogo",
            })
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                match is_finished {
                    true => FinishedForm::open_new(id, window, cx),
                    false => AppState::open_game(id, cx),
                }
            });
        Some(namesake_warning(button))
    }

    fn stand(
        &mut self,
        status: Option<GameStatus>,
        is_finished: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.game.status = status;
        self.is_finished = is_finished;
        // The same field holds the review of a finished game and a note about any other.
        let hint = match is_finished {
            true => Purpose::Finished.notes_hint(),
            false => self.purpose.notes_hint(),
        };
        self.notes
            .update(cx, |notes, cx| notes.set_placeholder(hint, window, cx));
        cx.notify();
    }

    /// The shelves a game can enter the diary on, side by side. "Zerado" is no status: it records a
    /// playthrough. A game of the catalogue changes shelf on its page, beside its "Histórico", and
    /// not in this form.
    fn standing(&self, cx: &mut Context<Self>) -> Div {
        let finished = standing_card(
            "finished",
            IconName::Trophy,
            "Zerado",
            color(theme::GOLD),
            self.is_finished,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.stand(this.game.status, true, window, cx);
        }));
        let statuses: Vec<_> = GameStatus::ALL
            .into_iter()
            // A wish belongs to the store, which has a dialog of its own for it.
            .filter(|status| *status != GameStatus::Wishlist)
            .map(|status| {
                let icon = status_icon(status);
                (
                    Some(status),
                    icon,
                    format::status(status),
                    theme::status_color(status),
                )
            })
            .map(|(status, icon, label, tint)| {
                let selected = !self.is_finished && self.game.status == status;
                standing_card(label, icon, label, tint, selected).on_click(
                    cx.listener(move |this, _, window, cx| this.stand(status, false, window, cx)),
                )
            })
            .collect();
        field(
            "Em que pé você está com ele?",
            h_flex().gap_2().child(finished).children(statuses),
        )
    }

    /// The title of the dialog that shows `form`. A game found in a search has its name there; a
    /// typed one has it in a field.
    pub fn title(form: &Entity<Self>, cx: &App) -> AnyElement {
        let this = form.read(cx);
        let name = (this.id.is_some() || !this.is_typed).then(|| this.game.title.clone().into());
        dialog_title(this.purpose.action(), name)
    }

    /// The buttons, for the foot of the dialog that shows `form`.
    pub fn footer(form: &Entity<Self>, cx: &App) -> Div {
        let this = form.read(cx);
        let back = this
            .on_back
            .clone()
            .filter(|_| this.id.is_none())
            .map(|back| back_to_search(this.saving, move |cx| back(cx)));
        let label = this.purpose.save_label();
        let form = form.clone();
        form_footer(back, label, this.saving, move |window, cx| {
            form.update(cx, |form, cx| form.save(window, cx));
        })
    }
}

impl Render for GameForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let asks_start = !self.is_finished && self.asks_start();
        let fields = v_flex()
            .flex_1()
            .min_w_0()
            .gap_4()
            .when(self.is_typed, |this| {
                this.child(field("Título", Input::new(&self.title)))
            })
            .children(self.namesake_line(cx))
            .when(self.purpose == Purpose::Wish, |this| {
                this.children(about(&self.game))
            })
            .when(self.purpose == Purpose::Diary, |this| {
                this.child(self.standing(cx))
            })
            .when(self.is_finished, |this| {
                this.child(self.rating.clone())
                    .child(playthrough_dates(&self.started_on, &self.finished_on))
            })
            .child(match self.is_finished {
                true => version_fields(&self.system, &self.played_on),
                false => h_flex()
                    .items_end()
                    .gap_3()
                    .child(system_field(&self.system).flex_1().min_w_0())
                    .when(asks_start, |this| {
                        let start = field("Começou em", self.started_on.clone());
                        this.child(start.flex_1().min_w_0())
                    }),
            })
            // A game of the catalogue changes its art in "Personalizar", where it is chosen by sight.
            .when(self.is_typed && self.purpose != Purpose::Edit, |this| {
                this.child(field(
                    "Endereço da capa (opcional)",
                    Input::new(&self.cover_url),
                ))
            })
            .child(field(
                match self.is_finished {
                    true => "Avaliação",
                    false => "Observação",
                },
                Textarea::new(&self.notes),
            ));
        let fields = crate::grow::grow("form-height", fields, window, cx)
            .flex_1()
            .min_w_0();
        form_body(&self.game, fields, cx)
    }
}

/// The cover of a game and who made it, beside the `fields` about it.
pub fn form_body(game: &GameInput, fields: Div, cx: &mut App) -> Div {
    let details: Vec<String> = (game.release_date)
        .map(|date| date.year().to_string())
        .into_iter()
        .chain(game.developer.clone())
        .collect();
    let side = v_flex()
        .flex_none()
        .w(COVER_WIDTH)
        .gap_3()
        .child(cover(game, COVER_WIDTH, cx))
        .when(!details.is_empty(), |this| {
            this.child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child(details.join(", ")),
            )
        });
    h_flex()
        .pt_2()
        .items_start()
        .gap_6()
        .child(side)
        .child(fields)
}

/// What a game is, for the user to be sure it is the one they mean.
pub fn about(game: &GameInput) -> Option<Div> {
    let summary = game.summary.as_ref().map(|summary| {
        div()
            .text_step(theme::CAPTION)
            .line_height(relative(1.5))
            .line_clamp(4)
            .text_ellipsis()
            .child(summary.replace(['\r', '\n'], " "))
    });
    let genres = (!game.genres.is_empty()).then(|| {
        h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(game.genres.iter().cloned().map(tag))
    });
    (summary.is_some() || genres.is_some())
        .then(|| v_flex().gap_3().children(summary).children(genres))
}

/// One of the shelves, in the colour it has everywhere.
fn standing_card(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    tint: Hsla,
    selected: bool,
) -> Stateful<Div> {
    v_flex()
        .id(id)
        .flex_1()
        .min_w_0()
        .py_2p5()
        .gap_1p5()
        .items_center()
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(if selected { tint } else { color(theme::BORDER) })
        .text_color(if selected { tint } else { color(theme::MUTED) })
        .relative()
        .child(crate::motion::draw(move |w, cx| {
            let t = crate::motion::value(
                "standing",
                u8::from(selected) as f32,
                crate::motion::NORMAL,
                w,
                cx,
            );
            div()
                .absolute()
                .inset_0()
                .rounded(theme::RADIUS)
                .bg(tint.opacity(0.14 * t))
        }))
        .cursor_pointer()
        .hover(|this| this.border_color(tint).text_color(tint))
        .child(crate::motion::draw(move |w, cx| {
            let (_, t) =
                crate::motion::changed("selection", selected, crate::motion::MEDIUM, w, cx);
            let lift = if selected {
                crate::motion::distance(cx, -2. * (std::f32::consts::PI * t).sin())
            } else {
                px(0.)
            };
            div().relative().top(lift).child(Icon::new(icon).size_5())
        }))
        .child(
            div()
                .text_step(theme::LABEL)
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .child(label),
        )
}

/// A search filled the game in, so nobody has to type what it is.
pub fn was_found(game: &GameInput) -> bool {
    game.igdb_id.is_some() || game.vndb_id.is_some() || game.steam_app_id.is_some()
}

/// The game of the catalogue with this `title`.
pub fn namesake(title: &str, cx: &App) -> Option<i64> {
    let title = format::fold(title.trim());
    (AppState::get(cx).library.games.iter())
        .find(|game| format::fold(&game.data.title) == title)
        .map(|game| game.id)
}

/// Says the catalogue has a game of the same title, beside the `button` that turns to that one.
pub fn namesake_warning(button: Button) -> Div {
    h_flex()
        .justify_between()
        .gap_3()
        .text_step(theme::CAPTION)
        .text_color(color(theme::GOLD))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child("Já existe um jogo com esse título no catálogo."),
        )
        .child(button)
}

pub fn back_to_search(disabled: bool, on_back: impl Fn(&mut App) + 'static) -> Button {
    Button::new("back")
        .glassy()
        .icon(IconName::ArrowLeft)
        .label("Voltar à busca")
        .disabled(disabled)
        .on_click(move |_, _, cx| on_back(cx))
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

#[cfg(test)]
mod tests {
    use uroboros_shared::GameStatus;

    use super::Purpose;

    #[test]
    fn asks_when_a_game_was_begun_only_if_it_was() {
        let asks = |status| Purpose::Diary.asks_start(Some(status));
        assert!(asks(GameStatus::Playing));
        assert!(asks(GameStatus::Paused));
        assert!(asks(GameStatus::Dropped));
        assert!(!asks(GameStatus::Backlog));
        assert!(!Purpose::Wish.asks_start(Some(GameStatus::Wishlist)));
        // Editing shows whatever the game has, so saving never drops a date unseen.
        assert!(Purpose::Edit.asks_start(None));
    }

    #[test]
    fn a_wish_goes_to_the_wishes_and_the_rest_to_the_diary() {
        for status in GameStatus::ALL {
            let expected = match status {
                GameStatus::Wishlist => Purpose::Wish,
                _ => Purpose::Diary,
            };
            assert_eq!(Purpose::of(status), expected);
        }
    }
}
