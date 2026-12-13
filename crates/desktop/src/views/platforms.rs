//! Games reported by one connected account. Nothing here enters the catalogue until the user
//! adds it.

use gamelog_shared::{AddPlatformGame, GameStatus, Platform, PlatformGame};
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
    widgets::{chip, empty_state, page_header, tag},
};

const ROW_HEIGHT: Pixels = px(64.);

pub struct PlatformView {
    platform: Platform,
    search: Entity<InputState>,
    only_new: bool,
    syncing: bool,
    scroll: UniformListScrollHandle,
    _search_changed: Subscription,
}

/// A platform game and, when it is not linked yet, the catalogue game with the same title.
struct Row {
    game: PlatformGame,
    same_title: Option<i64>,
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
            .filter(|game| !self.only_new || game.game_id.is_none())
            .filter(|game| format::matches(&game.name, &query))
            .map(|game| Row {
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
        };
        let total = state
            .library
            .platform_games
            .iter()
            .filter(|game| game.platform == self.platform)
            .count();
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
                    "Jogos da sua conta. Só entra no catálogo o que você adicionar.",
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
                        .gap_2()
                        .child(
                            div().w(px(240.)).child(
                                Input::new(&self.search)
                                    .prefix(Icon::new(IconName::Search).size_4())
                                    .cleanable(true),
                            ),
                        )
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
    let image = game
        .image_url
        .as_deref()
        .and_then(|url| images::load(url, ImageSize::Cover, cx));
    // Steam images are banners, PlayStation ones are square.
    let image_width = match game.platform {
        Platform::Steam => px(102.),
        Platform::Playstation => px(48.),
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
                        .child(format::playtime(game.playtime_minutes))
                        .children(
                            game.trophy_progress
                                .map(|progress| format!("{progress}% dos troféus")),
                        )
                        .children(
                            game.last_played_at
                                .map(|date| format::date(date.date_naive())),
                        ),
                ),
        )
        .children(row_actions(index, row))
        .into_any_element()
}

fn row_actions(index: usize, row: &Row) -> Vec<Button> {
    if let Some(id) = row.game.game_id {
        return vec![
            Button::new(("open", index))
                .ghost()
                .label("Ver no catálogo")
                .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx)),
        ];
    }
    let add = |id: &'static str, label: &'static str, game_id, status| {
        let request = AddPlatformGame {
            platform: row.game.platform,
            external_id: row.game.external_id.clone(),
            game_id,
            status,
        };
        Button::new((id, index))
            .label(label)
            .on_click(move |_, window, cx| {
                let request = request.clone();
                change(window, cx, "Catálogo atualizado", move |api| {
                    api.add_platform_game(request)
                });
            })
    };
    match row.same_title {
        Some(id) => vec![add("link", "Vincular ao catálogo", Some(id), None)],
        None => vec![
            add("add", "Só catalogar", None, None).ghost(),
            add("backlog", "Pôr no backlog", None, Some(GameStatus::Backlog)),
        ],
    }
}
