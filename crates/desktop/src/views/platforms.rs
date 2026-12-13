//! Games reported by one connected account. Nothing here enters the catalogue until the user
//! adds it.

use gamelog_shared::{AccountList, AddPlatformGame, GameStatus, Platform, PlatformGame};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    notification::Notification,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    images::{self, ImageSize},
    state::{AppState, Route, change, submit},
    theme::{self, color},
    views::finished_form::FinishedForm,
    widgets::{chip, empty_state, page_header, tag},
};

const ROW_HEIGHT: Pixels = px(64.);

pub struct PlatformView {
    platform: Platform,
    search: Entity<InputState>,
    /// `None` shows every list.
    list: Option<AccountList>,
    only_new: bool,
    syncing: bool,
    scroll: UniformListScrollHandle,
    _search_changed: Subscription,
}

/// A platform game and, when it is not linked yet, the catalogue game with the same title.
struct Row {
    game: PlatformGame,
    same_title: Option<i64>,
    /// The linked game already has an entry in "Jogos Zerados".
    finished_here: bool,
}

impl PlatformView {
    pub fn new(platform: Platform, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar por título"));
        Self {
            platform,
            _search_changed: cx.subscribe(&search, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            search,
            list: None,
            only_new: false,
            syncing: false,
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let platform = self.platform;
        if std::mem::replace(&mut self.syncing, true) {
            return;
        }
        cx.notify();
        let view = cx.entity().downgrade();
        submit(
            window,
            cx,
            move |api| api.sync_platform(platform),
            move |result, window, cx| {
                view.update(cx, |view, cx| {
                    view.syncing = false;
                    cx.notify();
                })
                .ok();
                if let Ok(report) = result {
                    let message = format!(
                        "{}: {}",
                        format::platform(platform),
                        format::count(report.total, "jogo encontrado", "jogos encontrados")
                    );
                    window.push_notification(Notification::success(message), cx);
                    if let Some(error) = report.wishlist_error {
                        let message = format!("A wishlist não foi atualizada. {error}");
                        window.push_notification(Notification::warning(message), cx);
                    }
                    AppState::global(cx).update(cx, |state, cx| state.reload(cx));
                }
            },
        );
    }

    fn rows(&self, cx: &App) -> Vec<Row> {
        let state = AppState::get(cx);
        let query = self.search.read(cx).value();
        let by_title: std::collections::HashMap<String, i64> = state
            .library
            .games
            .iter()
            .map(|game| (format::fold(&game.data.title), game.id))
            .collect();
        state
            .library
            .platform_games
            .iter()
            .filter(|game| game.platform == self.platform)
            .filter(|game| self.list.is_none_or(|list| game.list == list))
            .filter(|game| !self.only_new || game.game_id.is_none())
            .filter(|game| format::matches(&game.name, &query))
            .map(|game| Row {
                finished_here: game
                    .game_id
                    .is_some_and(|id| state.finished_of(id).next().is_some()),
                same_title: by_title.get(&format::fold(&game.name)).copied(),
                game: game.clone(),
            })
            .collect()
    }
}

impl Render for PlatformView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let configured = match self.platform {
            Platform::Steam => state.integrations.steam,
            Platform::Playstation => state.integrations.playstation,
            Platform::Vndb => state.integrations.vndb,
        };
        let count = |list: Option<AccountList>| {
            let games = state.library.platform_games.iter();
            games
                .filter(|game| game.platform == self.platform)
                .filter(|game| list.is_none_or(|list| game.list == list))
                .count()
        };
        let total = count(None);
        let lists: Vec<(Option<AccountList>, String)> = AccountList::ALL
            .into_iter()
            .map(|list| (list, count(Some(list))))
            // The list being shown stays, even if a sync has just emptied it.
            .filter(|(list, count)| *count > 0 || self.list == Some(*list))
            .map(|(list, count)| {
                let label = format::account_list(self.platform, list);
                (Some(list), format!("{label} {count}"))
            })
            .collect();
        // One list alone would only repeat the total.
        let lists = if lists.len() > 1 || self.list.is_some() {
            std::iter::once((None, format!("Todos {total}")))
                .chain(lists)
                .collect()
        } else {
            vec![]
        };
        let syncing = self.syncing;
        let disconnected = !configured && total == 0;
        let rows = self.rows(cx);

        let body = if disconnected {
            empty_state(
                IconName::Unplug,
                format!("{} não está conectado", format::platform(self.platform)),
                "Coloque as credenciais no servidor. O passo a passo está em Configurações.",
            )
            .child(
                Button::new("open-settings")
                    .label("Abrir configurações")
                    .on_click(|_, _, cx| AppState::navigate(Route::Settings, cx)),
            )
            .into_any_element()
        } else if rows.is_empty() {
            let text = if total == 0 {
                "Sincronize para ver os jogos da sua conta."
            } else {
                "Nenhum jogo combina com esse filtro."
            };
            empty_state(IconName::Gamepad2, "Nada para mostrar", text).into_any_element()
        } else {
            let rows = std::rc::Rc::new(rows);
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list("platform-games", rows.len(), move |range, _, cx| {
                        range
                            .map(|index| render_row(index, &rows[index], cx))
                            .collect()
                    })
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .vertical_scrollbar(&self.scroll)
                .into_any_element()
        };

        v_flex()
            .size_full()
            .pt_4()
            .px_8()
            .gap_5()
            .child(
                page_header(
                    format::platform(self.platform),
                    if self.platform == Platform::Vndb {
                        "Sua lista de visual novels. Só entra no catálogo o que você adicionar."
                    } else {
                        "Jogos da sua conta. Só entra no catálogo o que você adicionar."
                    },
                )
                .child(
                    Button::new("sync")
                        .primary()
                        .icon(IconName::RefreshCw)
                        .label("Sincronizar")
                        .loading(syncing)
                        .disabled(syncing || !configured)
                        .on_click(cx.listener(|this, _, window, cx| this.sync(window, cx))),
                ),
            )
            .when(!disconnected, |this| {
                this.child(
                    h_flex()
                        .flex_none()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div().w(px(240.)).child(
                                Input::new(&self.search)
                                    .prefix(Icon::new(IconName::Search).size_4())
                                    .cleanable(true),
                            ),
                        )
                        .children(lists.into_iter().enumerate().map(|(index, (list, label))| {
                            chip(("list", index), label, self.list == list).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.list = list;
                                    cx.notify();
                                },
                            ))
                        }))
                        .child(div().w(px(1.)).h(px(20.)).bg(color(theme::BORDER)))
                        .child(
                            chip("only-new", "Fora do catálogo", self.only_new).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.only_new = !this.only_new;
                                    cx.notify();
                                }),
                            ),
                        ),
                )
            })
            .child(body)
    }
}

fn render_row(index: usize, row: &Row, cx: &mut App) -> AnyElement {
    let game = &row.game;
    let hidden = game.image_explicit && !AppState::get(cx).config.show_explicit_covers;
    let image = game
        .image_url
        .as_deref()
        .filter(|_| !hidden)
        .and_then(|url| images::load(url, ImageSize::Cover, cx));
    // Steam images are banners, PlayStation ones are square, VNDB ones are covers.
    let image_width = match game.platform {
        Platform::Steam => px(102.),
        Platform::Playstation => px(48.),
        Platform::Vndb => px(34.),
    };
    h_flex()
        .h(ROW_HEIGHT)
        .w_full()
        .pr_4()
        .gap_4()
        .border_b_1()
        .border_color(color(theme::BORDER))
        .child(
            div()
                .flex_none()
                .w(image_width)
                .h(px(48.))
                .rounded(px(4.))
                .overflow_hidden()
                .bg(color(theme::RAISED))
                .children(image.map(|image| {
                    img(image)
                        .size_full()
                        .rounded(px(4.))
                        .object_fit(ObjectFit::Cover)
                })),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(game.name.clone()),
                        )
                        .children(
                            game.system
                                .clone()
                                .filter(|_| game.platform == Platform::Playstation)
                                .map(tag),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .text_sm()
                        .text_color(color(theme::MUTED))
                        .children(account_details(game)),
                ),
        )
        .children(row_actions(index, row))
        .into_any_element()
}

/// What the account knows about a game, in words.
pub fn account_details(game: &PlatformGame) -> Vec<String> {
    let mut details = Vec::new();
    // Steam and PlayStation only tell a wishlist from the rest, and the rest has play time.
    if game.platform == Platform::Vndb || game.list == AccountList::Wishlist {
        details.push(match game.list {
            AccountList::Library => "Na sua lista".to_owned(),
            AccountList::Playing => "Lendo".to_owned(),
            AccountList::Finished => "Terminado".to_owned(),
            AccountList::Paused => "Pausado".to_owned(),
            AccountList::Dropped => "Largado".to_owned(),
            AccountList::Wishlist => match game.added_at {
                Some(date) => format!("Na wishlist desde {}", format::date(date.date_naive())),
                None => "Na wishlist".to_owned(),
            },
        });
    } else {
        details.push(format::playtime(game.playtime_minutes));
    }
    details.extend(
        game.trophy_progress
            .map(|progress| format!("{progress}% dos troféus")),
    );
    details.extend(
        game.last_played_at
            .map(|date| format!("Última vez em {}", format::date(date.date_naive()))),
    );
    details.extend(match (game.started_on, game.finished_on) {
        (Some(start), Some(finish)) => Some(format!(
            "{} a {}",
            format::date(start),
            format::date(finish)
        )),
        (Some(start), None) => Some(format!("Desde {}", format::date(start))),
        (None, Some(finish)) => Some(format!("Em {}", format::date(finish))),
        (None, None) => None,
    });
    details.extend(game.rating.map(|rating| format!("Nota {rating}")));
    details
}

fn row_actions(index: usize, row: &Row) -> Vec<Button> {
    let finished_there = row.game.list == AccountList::Finished;
    if let Some(id) = row.game.game_id {
        let open = Button::new(("open", index))
            .ghost()
            .label("Ver no catálogo")
            .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx));
        if !finished_there || row.finished_here {
            return vec![open];
        }
        return vec![open, add_finished(index, &row.game)];
    }
    let add = |id: &'static str, label: &'static str, game_id, status| {
        let request = add_request(&row.game, game_id, status);
        Button::new((id, index))
            .label(label)
            .on_click(move |_, window, cx| {
                let request = request.clone();
                change(window, cx, "Catálogo atualizado", move |api| {
                    api.add_platform_game(request)
                });
            })
    };
    if let Some(id) = row.same_title {
        return vec![add("link", "Vincular ao catálogo", Some(id), None)];
    }
    let main = match row.game.list {
        AccountList::Finished => add_finished(index, &row.game),
        AccountList::Wishlist => add(
            "wishlist",
            "Pôr nos desejos",
            None,
            Some(GameStatus::Wishlist),
        ),
        AccountList::Playing => add("playing", "Pôr em jogando", None, Some(GameStatus::Playing)),
        AccountList::Paused => add("paused", "Pôr em pausados", None, Some(GameStatus::Paused)),
        AccountList::Dropped => add(
            "dropped",
            "Pôr em largados",
            None,
            Some(GameStatus::Dropped),
        ),
        AccountList::Library => add("backlog", "Pôr no backlog", None, Some(GameStatus::Backlog)),
    };
    vec![add("add", "Só catalogar", None, None).ghost(), main]
}

/// Opens the form for the user to confirm the playthrough.
fn add_finished(index: usize, game: &PlatformGame) -> Button {
    let source = game.clone();
    Button::new(("finish", index))
        .label("Adicionar aos zerados")
        .on_click(move |_, window, cx| FinishedForm::open_from_account(&source, window, cx))
}

fn add_request(
    game: &PlatformGame,
    game_id: Option<i64>,
    status: Option<GameStatus>,
) -> AddPlatformGame {
    AddPlatformGame {
        platform: game.platform,
        external_id: game.external_id.clone(),
        game_id,
        status,
    }
}
