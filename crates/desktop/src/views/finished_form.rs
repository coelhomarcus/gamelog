//! Dialog to record or edit a finished playthrough.

use chrono::Local;
use gamelog_shared::{
    AddPlatformGame, FinishedEntry, FinishedInput, GameInput, LinkPlatformGame, Platform,
    PlatformGame,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, notify_error, submit},
    theme::{self, color},
    toast,
    views::game_form::{date_input, system_picker, text_input},
    widgets::{Shape, cover, cover_image, field, star, tag},
};

const MAX_SUGGESTIONS: usize = 5;
const COVER_WIDTH: Pixels = px(184.);
const STAR_SIZE: Pixels = px(42.);

/// The game that was finished.
enum Subject {
    /// The user is still typing which one it is.
    Typed,
    Known(i64, SharedString),
    /// A game of an account that is not in the catalogue yet.
    Account(Box<PlatformGame>),
}

pub struct FinishedForm {
    game: Subject,
    entry_id: Option<i64>,
    /// The account game the new entry stands for.
    source: Option<(Platform, String)>,
    title: Entity<InputState>,
    started_on: Entity<InputState>,
    finished_on: Entity<InputState>,
    /// Short code of the system, as `systems::SYSTEMS` has it.
    system: Option<SharedString>,
    notes: Entity<TextareaState>,
    rating: Option<u8>,
    /// The rating under the pointer, shown before it is chosen.
    hovered: Option<u8>,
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
        let game = game.map_or(Subject::Typed, |game| {
            Subject::Known(game.id, game.data.title.into())
        });
        Self::open("Registrar jogo zerado", game, None, input, window, cx);
    }

    /// Starts from the dates and vote of an account. The user still reviews them, and nothing is
    /// created, not even the game, until they save.
    pub fn open_from_account(source: &PlatformGame, window: &mut Window, cx: &mut App) {
        let known = source.game_id.and_then(|id| AppState::get(cx).game(id));
        let input = FinishedInput {
            started_on: source.started_on,
            finished_on: source.finished_on,
            platform: source
                .system
                .clone()
                .or_else(|| known?.data.platform.clone()),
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
        heading: &'static str,
        game: Subject,
        entry_id: Option<i64>,
        input: FinishedInput,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let form = cx.new(|cx| Self::new(game, entry_id, input, window, cx));
        let shown = form.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let on_enter = shown.clone();
            dialog
                .title(heading)
                .w(px(760.))
                .centered()
                .overlay_closable(false)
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
        let title = text_input("", "Comece a digitar o título", window, cx);
        let system = input.platform.clone().map(SharedString::from);
        let subscriptions = vec![cx.subscribe(&title, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })];
        Self {
            game,
            entry_id,
            source: None,
            title,
            started_on: date_input(input.started_on, window, cx),
            finished_on: date_input(input.finished_on, window, cx),
            system,
            notes: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(5)
                    .placeholder("O que achou? Rota, final, emulador, com quem jogou...")
                    .default_value(input.notes)
            }),
            rating: input.rating,
            hovered: None,
            saving: false,
            _subscriptions: subscriptions,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let title = self.title.read(cx).value().trim().to_owned();
        if matches!(self.game, Subject::Typed) && title.is_empty() {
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
        let mut input = FinishedInput {
            game_id: 0,
            started_on,
            finished_on,
            platform: self.system.as_ref().map(|system| system.to_string()),
            notes: self.notes.read(cx).value().trim().to_owned(),
            rating: self.rating,
        };

        // Typing the exact title of a known game means that game, not a second copy.
        let (known, account) = match &self.game {
            Subject::Known(id, _) => (Some(*id), None),
            Subject::Account(source) => {
                let request = AddPlatformGame {
                    platform: source.platform,
                    external_id: source.external_id.clone(),
                    game_id: None,
                    status: None,
                };
                (None, Some(request))
            }
            Subject::Typed => {
                let wanted = format::fold(&title);
                let games = &AppState::get(cx).library.games;
                let known = games
                    .iter()
                    .find(|game| format::fold(&game.data.title) == wanted)
                    .map(|game| game.id);
                (known, None)
            }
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
                input.game_id = match (known, account) {
                    (Some(id), _) => id,
                    (None, Some(request)) => api.clone().add_platform_game(request).await?.id,
                    (None, None) => {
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
                if let Some(id) = entry_id {
                    return api.update_finished(id, input).await;
                }
                let entry = api.create_finished(input).await?;
                if let Some((platform, external_id)) = source {
                    let link = LinkPlatformGame {
                        platform,
                        external_id,
                        game_id: Some(entry.data.game_id),
                        finished_id: Some(entry.id),
                    };
                    // The entry is already saved. Reporting this as a failure would invite
                    // the user to save it twice; the link can be made later.
                    api.link_platform_game(link).await.ok();
                }
                Ok(entry)
            },
            move |result, window, cx| {
                form.update(cx, |form, cx| {
                    form.saving = false;
                    cx.notify();
                })
                .ok();
                if result.is_ok() {
                    window.close_dialog(cx);
                    toast::success("Jogos zerados atualizados", window, cx);
                }
                // A failure may come after the game was created, so refresh either way.
                AppState::global(cx).update(cx, |state, cx| state.reload(cx));
            },
        );
    }

    /// What the review is about: cover, title and who made the game.
    fn subject(&self, cx: &mut App) -> Div {
        let column = v_flex().flex_none().w(COVER_WIDTH).gap_3();
        let title = |title: SharedString| {
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .line_clamp(3)
                .child(title)
        };
        match &self.game {
            Subject::Typed => column.child(
                h_flex()
                    .w(COVER_WIDTH)
                    .h(Shape::Portrait.height(COVER_WIDTH))
                    .justify_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(color(theme::BORDER))
                    .text_color(color(theme::MUTED))
                    .child(Icon::new(IconName::Gamepad2).size_8()),
            ),
            Subject::Known(id, name) => {
                let game = AppState::get(cx).game(*id).map(|game| game.data.clone());
                column
                    .children(game.as_ref().map(|game| cover(game, COVER_WIDTH, cx)))
                    .child(title(name.clone()))
                    .children(game.and_then(|game| game.developer).map(|developer| {
                        div()
                            .text_sm()
                            .text_color(color(theme::MUTED))
                            .child(developer)
                    }))
            }
            Subject::Account(source) => column
                .child(cover_image(
                    &source.name,
                    source.image_url.as_deref(),
                    source.image_explicit,
                    COVER_WIDTH,
                    cx,
                ))
                .child(title(source.name.clone().into()))
                .child(h_flex().child(tag(format::platform(source.platform)))),
        }
    }

    fn game_search(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !matches!(self.game, Subject::Typed) {
            return None;
        }
        let query = self.title.read(cx).value();
        let suggestions: Vec<(i64, GameInput)> = if query.trim().is_empty() {
            vec![]
        } else {
            let games = &AppState::get(cx).library.games;
            games
                .iter()
                .filter(|game| format::matches(&game.data.title, &query))
                .take(MAX_SUGGESTIONS)
                .map(|game| (game.id, game.data.clone()))
                .collect()
        };
        let rows: Vec<_> = suggestions
            .into_iter()
            .map(|(id, game)| {
                let image = cover(&game, px(24.), cx);
                let title: SharedString = game.title.into();
                h_flex()
                    .id(("suggestion", id as u64))
                    .px_2()
                    .py_1()
                    .gap_3()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|this| this.bg(color(theme::RAISED)))
                    .child(image)
                    .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.game = Subject::Known(id, title.clone());
                        cx.notify();
                    }))
            })
            .collect();
        Some(
            field("Jogo", Input::new(&self.title)).child(v_flex().children(rows).when(
                !query.trim().is_empty(),
                |this| {
                    this.child(
                        div()
                            .px_2()
                            .pt_1()
                            .text_xs()
                            .text_color(color(theme::MUTED))
                            .child("Se o jogo não estiver no catálogo, ele será criado."),
                    )
                },
            )),
        )
    }

    /// Five stars, where each half is one point of ten.
    fn rating_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.hovered.or(self.rating);
        let half = |rating: u8, is_left: bool| {
            div()
                .id(("rate", rating as usize))
                .absolute()
                .top_0()
                .h_full()
                .w(STAR_SIZE * 0.5)
                .map(|this| {
                    if is_left {
                        this.left_0()
                    } else {
                        this.right_0()
                    }
                })
                .cursor_pointer()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.hovered = Some(rating);
                    } else if this.hovered == Some(rating) {
                        this.hovered = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.rating = Some(rating);
                    cx.notify();
                }))
        };
        let picker = h_flex().gap_1p5().children((0..5_u8).map(|index| {
            star(index, shown.unwrap_or(0), STAR_SIZE)
                .child(half(index * 2 + 1, true))
                .child(half(index * 2 + 2, false))
        }));
        let label = match shown {
            Some(rating) => h_flex()
                .items_baseline()
                .gap_1()
                .child(
                    div()
                        .text_size(px(30.))
                        .line_height(px(36.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(theme::STRONG))
                        .child(rating.to_string()),
                )
                .child(div().text_color(color(theme::MUTED)).child("de 10")),
            None => div().text_color(color(theme::MUTED)).child("Dê uma nota"),
        };
        h_flex()
            .h(STAR_SIZE)
            .gap_5()
            .child(picker)
            .child(label)
            .children(self.rating.map(|_| {
                Button::new("clear-rating")
                    .ghost()
                    .compact()
                    .icon(IconName::X)
                    .tooltip("Tirar a nota")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.rating = None;
                        this.hovered = None;
                        cx.notify();
                    }))
            }))
    }

    fn dates(&self) -> impl IntoElement + use<> {
        let finished_on = self.finished_on.clone();
        h_flex()
            .items_end()
            .gap_3()
            .child(field("Início", Input::new(&self.started_on)).flex_1())
            .child(field("Término", Input::new(&self.finished_on)).flex_1())
            .child(
                Button::new("today")
                    .label("Hoje")
                    .tooltip("Terminei hoje")
                    .on_click(move |_, window, cx| {
                        let today = format::date(Local::now().date_naive());
                        finished_on.update(cx, |input, cx| input.set_value(today, window, cx));
                    }),
            )
    }
}

impl Render for FinishedForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controls = v_flex()
            .flex_1()
            .min_w_0()
            .gap_5()
            .children(self.game_search(cx))
            .child(self.rating_picker(cx))
            .child(self.dates())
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
            .child(field("Avaliação", Textarea::new(&self.notes)));
        v_flex()
            .pt_2()
            .gap_6()
            .child(
                h_flex()
                    .items_start()
                    .gap_6()
                    .child(self.subject(cx))
                    .child(controls),
            )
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
