//! Games reported by one connected account. Nothing here enters the catalogue until the user
//! adds it.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{AccountList, AddPlatformGame, GameStatus, Platform, PlatformGame};

use crate::{
    config::Layout,
    format,
    state::{AppState, SettingsTab, add_to_catalogue, set_hidden, sync_account},
    theme::{self, TypeScale as _, color},
    views::{
        download_dialog::Offer,
        finished_form::FinishedForm,
        link::LinkDialog,
        tiles::{GRID_GAP, PAGE_PADDING, columns},
        wish_dialog,
    },
    widgets::{
        ICON_BUTTON, Shape, Soft as _, artwork, choice, choices, empty_state, icon_only,
        layout_toggle, panel, platform_header, system_tag, toggle, toolbar,
    },
};

/// Shows the `npsso` of whoever is signed in to playstation.com.
pub const NPSSO_PAGE: &str = "https://ca.account.sony.com/api/v1/ssocookie";

const ROW_HEIGHT: Pixels = px(64.);

pub struct PlatformView {
    platform: Platform,
    search: Entity<InputState>,
    /// `None` shows the games the user has played, see [`in_overview`].
    list: Option<AccountList>,
    only_new: bool,
    syncing: bool,
    scroll: UniformListScrollHandle,
    _search_changed: Subscription,
}

/// What "Todos" shows. The other lists are only seen by choosing them.
fn in_overview(list: AccountList) -> bool {
    matches!(
        list,
        AccountList::Library | AccountList::Playing | AccountList::Finished
    )
}

/// Games of an account that count as the user's.
pub fn overview(platform: Platform, state: &AppState) -> usize {
    let games = state.library.platform_games.iter();
    games
        .filter(|game| game.platform == platform && !game.hidden && in_overview(game.list))
        .count()
}

/// An account game and what the catalogue says about it.
struct Row {
    game: PlatformGame,
    /// Not linked, but the catalogue has a game with this title.
    same_title: bool,
    /// The linked game already has an entry in "Zerados".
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
        if std::mem::replace(&mut self.syncing, true) {
            return;
        }
        cx.notify();
        let view = cx.entity().downgrade();
        sync_account(self.platform, window, cx, move |cx| {
            view.update(cx, |view, cx| {
                view.syncing = false;
                cx.notify();
            })
            .ok();
        });
    }

    /// Whether the filter besides the list keeps a game.
    fn passes(&self, game: &PlatformGame) -> bool {
        !self.only_new || game.game_id.is_none()
    }

    fn rows(&self, cx: &App) -> Vec<Row> {
        let state = AppState::get(cx);
        let query = self.search.read(cx).value();
        let titles: std::collections::HashSet<String> = state
            .library
            .games
            .iter()
            .map(|game| format::fold(&game.data.title))
            .collect();
        state
            .library
            .platform_games
            .iter()
            .filter(|game| game.platform == self.platform && !game.hidden)
            .filter(|game| match self.list {
                Some(list) => game.list == list,
                None => in_overview(game.list),
            })
            .filter(|game| self.passes(game))
            .filter(|game| {
                std::iter::once(&game.name)
                    .chain(&game.alternative_titles)
                    .any(|name| format::matches(name, &query))
            })
            .map(|game| Row {
                finished_here: game
                    .game_id
                    .is_some_and(|id| state.finished_of(id).next().is_some()),
                same_title: titles.contains(&format::fold(&game.name)),
                game: game.clone(),
            })
            .collect()
    }
}

impl PlatformView {
    fn lists(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let games = &AppState::get(cx).library.platform_games;
        let lists: Vec<(Option<AccountList>, String)> = AccountList::ALL
            .into_iter()
            .map(|list| {
                let in_list = games.iter().filter(|game| {
                    game.platform == self.platform && !game.hidden && game.list == list
                });
                let total = in_list.clone().count();
                let shown = in_list.filter(|game| self.passes(game)).count();
                (list, total, shown)
            })
            // The list being shown stays, even if a sync has just emptied it.
            .filter(|(list, total, _)| *total > 0 || self.list == Some(*list))
            .map(|(list, _, count)| {
                let label = format::account_list(self.platform, list);
                (Some(list), format!("{label} {count}"))
            })
            .collect();
        // One list alone would only repeat "Todos", unless that leaves it out.
        let repeats = lists.len() == 1 && lists[0].0.is_some_and(in_overview);
        let lists = if !repeats || self.list.is_some() {
            let total = games
                .iter()
                .filter(|game| game.platform == self.platform && !game.hidden)
                .filter(|game| in_overview(game.list) && self.passes(game))
                .count();
            std::iter::once((None, format!("Todos {total}")))
                .chain(lists)
                .collect()
        } else {
            vec![]
        };
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                div().w(px(220.)).child(
                    Input::new(&self.search)
                        .prefix(Icon::new(IconName::Search).size_4())
                        .cleanable(true),
                ),
            )
            .when(!lists.is_empty(), |this| {
                this.child(choices(lists.into_iter().enumerate().map(
                    |(index, (list, label))| {
                        choice(("list", index), label, self.list == list).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.list = list;
                                cx.notify();
                            },
                        ))
                    },
                )))
            })
    }

    fn new_filter(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        toggle("only-new", "Fora do catálogo", self.only_new).on_click(cx.listener(
            |this, _, _, cx| {
                this.only_new = !this.only_new;
                cx.notify();
            },
        ))
    }

    /// Accounts can have thousands of games, so only the visible lines are built.
    fn games(&self, rows: Vec<Row>, window: &Window, cx: &App) -> AnyElement {
        let rows = Rc::new(rows);
        let shape = Shape::of(self.platform);
        let list = match AppState::get(cx).config.layout {
            Layout::List => uniform_list("account-list", rows.len(), move |range, _, cx| {
                range
                    .map(|index| render_row(index, &rows[index], cx))
                    .collect()
            }),
            Layout::Grid => {
                let (columns, width) = columns(shape, window);
                let lines = rows.len().div_ceil(columns);
                uniform_list("account-grid", lines, move |range, _, cx| {
                    range
                        .map(|line| {
                            let start = line * columns;
                            let end = (start + columns).min(rows.len());
                            let cards: Vec<_> = (start..end)
                                .map(|index| render_card(index, &rows[index], shape, width, cx))
                                .collect();
                            h_flex()
                                .items_start()
                                .px(PAGE_PADDING)
                                .pb(GRID_GAP)
                                .gap(GRID_GAP)
                                .children(cards)
                                .into_any_element()
                        })
                        .collect()
                })
            }
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                list.track_scroll(&self.scroll)
                    .size_full()
                    .pr(theme::SCROLL_GUTTER),
            )
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }
}

impl Render for PlatformView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let configured = state.is_configured(self.platform);
        let total = state
            .library
            .platform_games
            .iter()
            .filter(|game| game.platform == self.platform)
            .count();
        let syncing = self.syncing;
        let expired =
            self.platform == Platform::Playstation && state.integrations.playstation_expired;
        let disconnected = !configured && total == 0;
        let rows = self.rows(cx);

        let body = if disconnected {
            empty_state(
                IconName::Unplug,
                format!("{} não está conectado", format::platform(self.platform)),
                "Coloque as credenciais em Configurações > Integrações, onde está o passo a passo.",
            )
            .child(
                Button::new("open-settings")
                    .soft()
                    .label("Abrir configurações")
                    .on_click(|_, _, cx| AppState::open_settings(SettingsTab::Integrations, cx)),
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
            self.games(rows, window, cx)
        };

        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                platform_header(
                    self.platform,
                    match self.platform {
                        Platform::Vndb => {
                            "Sua lista de visual novels. Só entra no catálogo o que você adicionar."
                        }
                        Platform::Jast => "O que você comprou, para baixar e jogar por aqui.",
                        Platform::Steam | Platform::Playstation => {
                            "Jogos da sua conta. Só entra no catálogo o que você adicionar."
                        }
                    },
                )
                .px(PAGE_PADDING)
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
            .when(expired, |this| {
                this.child(div().px(PAGE_PADDING).child(expired_notice()))
            })
            .when(!disconnected, |this| {
                this.child(
                    toolbar(
                        self.lists(cx),
                        h_flex()
                            .gap_2()
                            .child(self.new_filter(cx))
                            .child(layout_toggle(cx)),
                    )
                    .px(PAGE_PADDING),
                )
            })
            .child(body)
    }
}

/// What to do once Sony stops accepting the sign-in. Only the user can get a new one.
fn expired_notice() -> impl IntoElement {
    const STEPS: [&str; 3] = [
        "1. Entre na sua conta em playstation.com, no navegador.",
        "2. Abra a página do npsso e copie o valor. Ele vale como uma senha.",
        "3. Em Configurações > Integrações, cole no campo NPSSO da PlayStation e salve.",
    ];
    panel()
        .border_color(color(theme::GOLD).opacity(0.5))
        .child(
            h_flex()
                .items_start()
                .gap_3()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size_5()
                        .text_color(color(theme::GOLD)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child("O acesso à PlayStation venceu"),
                        )
                        .child(div().text_color(color(theme::MUTED)).child(
                            "Seus jogos continuam aqui, mas param de atualizar até você trocar o código.",
                        ))
                        .children(STEPS.map(|step| div().child(step))),
                ),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("open-playstation").soft()
                        .label("Abrir playstation.com")
                        .on_click(|_, _, cx| cx.open_url("https://www.playstation.com")),
                )
                .child(
                    Button::new("open-npsso").soft()
                        .label("Página do npsso")
                        .on_click(|_, _, cx| cx.open_url(NPSSO_PAGE)),
                ),
        )
}

fn image(game: &PlatformGame, shape: Shape, width: Pixels, cx: &mut App) -> Div {
    artwork(
        &game.name,
        game.cover(),
        game.cover_explicit(),
        shape,
        width,
        cx,
    )
}

fn render_card(
    index: usize,
    row: &Row,
    shape: Shape,
    width: Pixels,
    cx: &mut App,
) -> impl IntoElement + use<> {
    const PADDING: Pixels = px(8.);
    let game = &row.game;
    v_flex()
        // Without an id GPUI never repaints the hover when the pointer leaves.
        .id(("account-card", index))
        .flex_none()
        .w(width)
        .p(PADDING)
        .gap_2()
        .rounded(theme::RADIUS_XL)
        .border_1()
        .border_color(color(theme::BORDER))
        .bg(color(theme::SURFACE))
        .hover(|this| this.border_color(color(theme::PRIMARY)))
        .cursor_pointer()
        .on_click(opens(game))
        // The border takes one pixel on each side.
        .child(image(game, shape, width - PADDING * 2. - px(2.), cx))
        .child(
            v_flex()
                .px_1()
                .child(
                    div()
                        .h(px(20.))
                        .truncate()
                        .text_step(theme::CAPTION)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(game.name.clone()),
                )
                .child(
                    div()
                        .h(px(18.))
                        .truncate()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(account_details(game).join(" · ")),
                ),
        )
        .child(
            h_flex()
                .id(("card-actions", index))
                .h(px(28.))
                .gap_1()
                .on_click(keep_click)
                .children(row_actions(index, row, true, cx)),
        )
}

fn render_row(index: usize, row: &Row, cx: &mut App) -> AnyElement {
    let game = &row.game;
    let shape = Shape::of(game.platform);
    div()
        .w_full()
        .px(PAGE_PADDING)
        .child(
            h_flex()
                .id(("account-row", index))
                .h(ROW_HEIGHT)
                .px_3()
                .gap_4()
                .border_b_1()
                .border_color(color(theme::BORDER))
                .hover(|this| this.bg(color(theme::SURFACE)))
                .cursor_pointer()
                .on_click(opens(game))
                .child(image(game, shape, shape.row_width(), cx))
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
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(theme::STRONG))
                                        .child(game.name.clone()),
                                )
                                .children(
                                    game.system
                                        .clone()
                                        .filter(|_| game.platform == Platform::Playstation)
                                        .map(system_tag),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_3()
                                .text_step(theme::CAPTION)
                                .text_color(color(theme::MUTED))
                                .children(account_details(game)),
                        ),
                )
                .child(
                    h_flex()
                        .id(("row-actions", index))
                        .flex_none()
                        .gap_4()
                        .on_click(keep_click)
                        .children(row_actions(index, row, false, cx)),
                ),
        )
        .into_any_element()
}

/// The buttons let their clicks through, and what is under them opens the game.
fn keep_click(_: &ClickEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// A click on a game of the account: the page of the catalogue game it is linked to, or, for one
/// only in the account, what the store says about it. The buttons on it keep their clicks.
fn opens(game: &PlatformGame) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let game = game.clone();
    move |_, window, cx| match game.game_id {
        Some(id) => AppState::open_game(id, cx),
        None => wish_dialog::open(game.clone(), window, cx),
    }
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
    } else if game.platform == Platform::Jast {
        // The store does not measure play, so "never played" would be a guess.
        details.push("Na sua conta".to_owned());
    } else {
        if game.shared {
            details.push("Família Steam".to_owned());
        }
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

/// The buttons of a game, with the one that hides it at the far end from the main action.
fn row_actions(index: usize, row: &Row, on_card: bool, cx: &App) -> Vec<Button> {
    let game = row.game.clone();
    let hide = Button::new(("hide", index))
        .tooltip("Ocultar desta conta")
        .on_click(move |_, window, cx| set_hidden(&game, true, window, cx));
    let hide = if on_card {
        icon_only(hide.secondary().small(), IconName::EyeOff, ICON_BUTTON)
    } else {
        hide.secondary().icon(IconName::EyeOff)
    };
    let mut actions = match Offer::of(&row.game, AppState::get(cx)) {
        Some(offer) => store_actions(index, row, offer, on_card),
        None => catalogue_actions(index, row, on_card),
    };
    if on_card {
        actions.push(hide);
    } else {
        actions.insert(0, hide);
    }
    actions
}

/// Here the games are to be downloaded and played, so that is the main action, and the catalogue
/// comes second.
fn store_actions(index: usize, row: &Row, offer: Offer, on_card: bool) -> Vec<Button> {
    let store = row.game.clone();
    let main = Button::new(("download", index))
        .soft()
        .icon(offer.icon())
        .label(offer.label())
        .on_click(move |_, window, cx| offer.act(&store, window, cx));
    let link = row.game.clone();
    let (icon, tooltip) = match (row.game.game_id, row.same_title) {
        (Some(_), _) => (IconName::ArrowRight, "Ver no catálogo"),
        (None, true) => (IconName::Link, "Vincular ao catálogo"),
        (None, false) => (IconName::Plus, "Pôr no backlog"),
    };
    let button = Button::new(("catalogue", index)).tooltip(tooltip);
    let button = if on_card {
        icon_only(button.secondary().small(), icon, ICON_BUTTON)
    } else {
        button.secondary().icon(icon)
    };
    let same_title = row.same_title;
    let catalogue = button.on_click(move |_, window, cx| match link.game_id {
        Some(id) => AppState::open_game(id, cx),
        None if same_title => LinkDialog::open(link.clone(), window, cx),
        None => {
            let request = AddPlatformGame {
                platform: link.platform,
                external_id: link.external_id.clone(),
                game_id: None,
                status: Some(GameStatus::Backlog),
            };
            add_to_catalogue(request, window, cx);
        }
    });
    if on_card {
        vec![main.small().compact().flex_1(), catalogue]
    } else {
        vec![catalogue, main]
    }
}

/// The buttons that bring a game into the catalogue. On a card there is room for one label, so
/// the main action comes first and the others are only icons.
fn catalogue_actions(index: usize, row: &Row, on_card: bool) -> Vec<Button> {
    let secondary = |button: Button, icon: IconName, label: &'static str| {
        if on_card {
            icon_only(button.secondary().small(), icon, ICON_BUTTON).tooltip(label)
        } else {
            button.soft().label(label)
        }
    };
    let arrange = |main: Button, others: Vec<Button>| -> Vec<Button> {
        if on_card {
            std::iter::once(main.small().compact().flex_1())
                .chain(others)
                .collect()
        } else {
            others.into_iter().chain([main]).collect()
        }
    };
    let open_link = |button: Button| {
        let item = row.game.clone();
        button.on_click(move |_, window, cx| LinkDialog::open(item.clone(), window, cx))
    };
    let link_icon = |tooltip: &'static str| {
        let button = Button::new(("link", index)).tooltip(tooltip);
        open_link(if on_card {
            icon_only(button.secondary().small(), IconName::Link, ICON_BUTTON)
        } else {
            button.secondary().icon(IconName::Link)
        })
    };

    let finished_there = row.game.list == AccountList::Finished;
    if let Some(id) = row.game.game_id {
        let open =
            Button::new(("open", index)).on_click(move |_, _, cx| AppState::open_game(id, cx));
        const LABEL: &str = "Ver no catálogo";
        // Finished there, and the user has not said which playthrough that was.
        if finished_there && row.game.finished_id.is_none() {
            let main = if row.finished_here {
                open_link(
                    Button::new(("which", index))
                        .soft()
                        .label("Qual registro é?"),
                )
            } else {
                add_finished(index, &row.game)
            };
            return arrange(main, vec![secondary(open, IconName::ArrowRight, LABEL)]);
        }
        return arrange(open.soft().label(LABEL), vec![link_icon("Mudar vínculo")]);
    }
    if row.same_title {
        let main = Button::new(("same-title", index))
            .soft()
            .label("Vincular ao catálogo");
        return arrange(open_link(main), vec![]);
    }
    let add = |id: &'static str, status| {
        let request = AddPlatformGame {
            platform: row.game.platform,
            external_id: row.game.external_id.clone(),
            game_id: None,
            status,
        };
        Button::new((id, index)).on_click(move |_, window, cx| {
            add_to_catalogue(request.clone(), window, cx);
        })
    };
    let with_status = |status, label: &'static str| add("add-to", Some(status)).soft().label(label);
    let main = match row.game.list {
        AccountList::Finished => add_finished(index, &row.game),
        AccountList::Wishlist => with_status(GameStatus::Wishlist, "Guardar no catálogo"),
        AccountList::Playing => with_status(GameStatus::Playing, "Pôr em jogando"),
        AccountList::Paused => with_status(GameStatus::Paused, "Pôr em pausados"),
        AccountList::Dropped => with_status(GameStatus::Dropped, "Pôr em largados"),
        AccountList::Library => with_status(GameStatus::Backlog, "Pôr no backlog"),
    };
    arrange(
        main,
        vec![
            link_icon("Já está no catálogo com outro nome"),
            secondary(add("add", None), IconName::Plus, "Só catalogar"),
        ],
    )
}

/// Opens the form for the user to confirm the playthrough.
fn add_finished(index: usize, game: &PlatformGame) -> Button {
    let source = game.clone();
    Button::new(("finish", index))
        .soft()
        .label("Zerei")
        .tooltip("Registrar como zerado")
        .on_click(move |_, window, cx| FinishedForm::open_from_account(&source, window, cx))
}
