//! "Downloads": what is coming from JAST Store, what waits for its turn and what is already here.

use std::{
    collections::HashSet,
    path::PathBuf,
    time::{Duration, Instant},
};

use chrono::Utc;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon,
    button::{Button, ButtonVariants as _},
    h_flex,
    progress::Progress,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{AddPlatformGame, GameStatus, Platform, StoreFileKind};

use crate::{
    api::runtime,
    downloads::{self, Download, HISTORY, Meter, Outcome, Stage, disk},
    format,
    launcher::Installed,
    nav::Route,
    state::{AppState, SettingsTab, add_to_catalogue},
    theme::{self, TypeScale as _, color},
    views::{add_pc_game::AddPcGame, launch_dialog::LaunchDialog, tiles::PAGE_PADDING},
    widgets::{
        Shape, Soft as _, artwork, confirm_removal, empty_state, group_heading, icon_only,
        page_header, panel, platform_icon, play_button, scroll_area, tag,
    },
};

/// How long the free space of the disk is believed.
const DISK_MEMORY: Duration = Duration::from_secs(5);
const GRAPH_HEIGHT: Pixels = px(64.);
const ROW_COVER: Pixels = px(40.);
const ACTION: f32 = 25.;

pub struct DownloadsView {
    scroll: ScrollHandle,
    free: Option<u64>,
    measured: Option<(PathBuf, Instant)>,
}

impl DownloadsView {
    pub fn new() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            free: None,
            measured: None,
        }
    }

    /// Asks the disk again when what is known is old. It may be a slow one, so not while drawing.
    fn measure(&mut self, cx: &mut Context<Self>) {
        let root = downloads::root(&AppState::get(cx).config);
        let is_fresh = self
            .measured
            .as_ref()
            .is_some_and(|(of, at)| *of == root && at.elapsed() < DISK_MEMORY);
        if is_fresh {
            return;
        }
        self.measured = Some((root.clone(), Instant::now()));
        let free = runtime().spawn_blocking(move || disk::free_space(&root));
        cx.spawn(async move |this, cx| {
            let free = free.await.ok().flatten();
            this.update(cx, |this, cx| {
                if this.free != free {
                    this.free = free;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn header(&self, cx: &App) -> Div {
        let meter = &AppState::get(cx).downloads.meter;
        let is_idle = AppState::get(cx).downloads.current().is_none();
        let figure = |label: &'static str, value: String| {
            v_flex()
                .items_end()
                .child(
                    div()
                        .text_step(theme::MICRO)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::MUTED))
                        .child(label),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(value),
                )
        };
        let speed = if is_idle { 0 } else { meter.speed() };
        page_header("Downloads", "Jogos, patches e extras da JAST Store").child(
            h_flex()
                .flex_none()
                .gap_6()
                .child(figure("REDE", format!("{}/s", format::bytes(speed))))
                .child(figure("MÁXIMA", format!("{}/s", format::bytes(meter.peak))))
                .children(
                    self.free
                        .map(|free| figure("ESPAÇO LIVRE", format::bytes(free))),
                )
                .child(
                    icon_only(
                        Button::new("settings").secondary(),
                        IconName::Settings,
                        ACTION,
                    )
                    .tooltip("Pasta e opções dos downloads")
                    .on_click(|_, _, cx| AppState::open_settings(SettingsTab::Downloads, cx)),
                ),
        )
    }
}

impl Render for DownloadsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.measure(cx);
        let header = self.header(cx);
        let state = AppState::get(cx);
        let queue = &state.downloads;
        let current = queue.current().cloned();
        let waiting: Vec<Download> = queue.waiting().cloned().collect();
        let done: Vec<Download> = queue.done().into_iter().cloned().collect();
        let on_steam = waiting_on_steam(state);

        let is_empty = queue.items.is_empty() && on_steam.is_empty();
        let body = if is_empty {
            nothing(state.is_configured(Platform::Jast)).into_any_element()
        } else {
            let is_busy = current.is_some();
            let current = current.map(|item| now(&item, cx));
            let shows_queue = is_busy || !waiting.is_empty();
            let count = waiting.len();
            let rows: Vec<_> = waiting
                .iter()
                .enumerate()
                .map(|(index, item)| waiting_row(index, item, is_busy, cx))
                .collect();
            let finished: Vec<_> = done
                .iter()
                .enumerate()
                .map(|(index, item)| done_row(index, item, cx))
                .collect();
            let content = v_flex()
                .px(PAGE_PADDING)
                .pb_8()
                .gap_8()
                .children(current)
                .when(shows_queue, |this| {
                    this.child(
                        v_flex()
                            .gap_3()
                            .child(group_heading(None, "A seguir", count))
                            .children(rows)
                            .when(count == 0, |this| {
                                this.child(
                                    div()
                                        .text_color(color(theme::MUTED))
                                        .child("Não há downloads na fila."),
                                )
                            }),
                    )
                })
                .when(!on_steam.is_empty(), |this| this.child(steam(on_steam)))
                .when(!finished.is_empty(), |this| {
                    this.child(
                        v_flex()
                            .gap_3()
                            .child(group_heading(None, "Concluídos", finished.len()))
                            .children(finished),
                    )
                });
            scroll_area("downloads-scroll", &self.scroll, content).into_any_element()
        };
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(header.px(PAGE_PADDING))
            .child(body)
    }
}

/// What Steam has to download or update. Only the games the user has: Steam also keeps its own
/// tools up to date, and those are nobody's games.
fn waiting_on_steam(state: &AppState) -> Vec<Installed> {
    let in_account = (state.library.platform_games.iter())
        .filter(|game| game.platform == Platform::Steam)
        .filter_map(|game| game.external_id.parse().ok());
    let in_catalogue = (state.library.games.iter()).filter_map(|game| state.steam_app_of(game.id));
    let known: HashSet<i64> = in_account.chain(in_catalogue).collect();
    let mut games: Vec<_> = (state.installed.values())
        .filter(|game| game.is_pending && known.contains(&game.app_id))
        .cloned()
        .collect();
    games.sort_by_key(|game| format::fold(&game.name));
    games
}

fn nothing(is_connected: bool) -> impl IntoElement {
    if is_connected {
        empty_state(
            IconName::Download,
            "Nenhum download",
            "Escolha um jogo da sua conta da JAST Store e clique em Baixar.",
        )
        .child(
            Button::new("to-jast")
                .primary()
                .label("Ver meus jogos da JAST Store")
                .on_click(|_, _, cx| AppState::navigate(Route::Platform(Platform::Jast), cx)),
        )
    } else {
        empty_state(
            IconName::Download,
            "Nenhum download",
            "Conecte sua conta da JAST Store para baixar por aqui os jogos que você comprou.",
        )
        .child(
            Button::new("to-integrations")
                .soft()
                .label("Como conectar")
                .on_click(|_, _, cx| AppState::open_settings(SettingsTab::Integrations, cx)),
        )
    }
}

fn image(item: &Download, width: Pixels, cx: &mut App) -> Div {
    artwork(
        &item.game,
        item.image_url.as_deref(),
        item.image_explicit,
        Shape::of(Platform::Jast),
        width,
        cx,
    )
}

/// The name of the game and what the file is.
fn names(item: &Download) -> Div {
    let kind = match item.kind {
        StoreFileKind::Game => None,
        StoreFileKind::Patch => Some("Patch"),
        StoreFileKind::Extra => Some("Extra"),
    };
    v_flex()
        .min_w_0()
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(item.game.clone()),
                )
                .children(kind.map(tag)),
        )
        .child(
            div()
                .truncate()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child(match &item.version {
                    Some(version) => format!("{} · {version}", item.label),
                    None => item.label.clone(),
                }),
        )
}

/// "3,2 GB de 8,0 GB", or only what came while the size is not known.
fn amount(item: &Download) -> String {
    let received = format::bytes(item.received);
    match item.size {
        Some(size) => format!("{received} de {}", format::bytes(size)),
        None => received,
    }
}

/// The file being downloaded, with the speed of the last minute.
fn now(item: &Download, cx: &mut App) -> impl IntoElement + use<> {
    let cover = image(item, px(84.), cx);
    let queue = &AppState::get(cx).downloads;
    let file = item.file;
    let is_unpacking = item.stage == Stage::Unpacking;
    let details = if is_unpacking {
        vec!["Extraindo os arquivos".to_owned()]
    } else if item.is_connecting() {
        vec!["Conectando à loja".to_owned()]
    } else {
        [
            Some(amount(item)),
            item.share()
                .map(|share| format!("{}%", format::percent(share))),
            queue
                .seconds_left()
                .map(|left| format!("faltam {}", format::remaining(left))),
        ]
        .into_iter()
        .flatten()
        .collect()
    };
    let graph = (!is_unpacking).then(|| graph(&queue.meter));
    panel().child(
        h_flex().items_start().gap_5().child(cover).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .child(
                    h_flex()
                        .items_start()
                        .justify_between()
                        .gap_4()
                        .child(names(item).flex_1())
                        .child(
                            h_flex()
                                .flex_none()
                                .gap_2()
                                .when(!is_unpacking, |this| {
                                    this.child(
                                        Button::new("pause")
                                            .soft()
                                            .icon(IconName::Pause)
                                            .label("Pausar")
                                            .on_click(move |_, _, cx| {
                                                downloads::pause(file, cx);
                                            }),
                                    )
                                })
                                .child(cancel_button("cancel-now", item)),
                        ),
                )
                .children(graph)
                .child(
                    Progress::new("now-progress")
                        .value(item.share().unwrap_or(0.) * 100.)
                        .loading(is_unpacking || item.share().is_none()),
                )
                .child(
                    div()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(details.join(" · ")),
                ),
        ),
    )
}

/// One bar for each second of the last minute, the latest at the right.
fn graph(meter: &Meter) -> impl IntoElement + use<> {
    let top = meter.history.iter().copied().max().unwrap_or(0).max(1) as f32;
    let missing = HISTORY.saturating_sub(meter.history.len());
    let shares: Vec<f32> = std::iter::repeat_n(0., missing)
        .chain(meter.history.iter().map(|speed| *speed as f32 / top))
        .collect();
    h_flex()
        .w_full()
        .h(GRAPH_HEIGHT)
        .items_end()
        .gap_0p5()
        .children(shares.into_iter().map(|share| {
            div()
                .flex_1()
                .min_w_0()
                // A second without bytes still has its place on the line.
                .h((GRAPH_HEIGHT * share).max(px(1.)))
                .rounded_t(px(2.))
                .bg(color(theme::PRIMARY).opacity(if share > 0. { 0.55 } else { 0.2 }))
        }))
}

fn cancel_button(id: impl Into<ElementId>, item: &Download) -> Button {
    let item = item.clone();
    icon_only(Button::new(id).secondary(), IconName::X, ACTION)
        .tooltip("Cancelar o download")
        .on_click(move |_, window, cx| {
            let file = item.file;
            if item.received == 0 {
                return downloads::remove(file, cx);
            }
            confirm_removal(
                format!("Cancelar o download de {}?", item.game),
                format!("O que já foi baixado ({}) será apagado.", amount(&item)),
                window,
                cx,
                move |_, cx| downloads::remove(file, cx),
            );
        })
}

fn row(id: impl Into<ElementId>) -> Stateful<Div> {
    h_flex()
        .id(id)
        .px_3()
        .py_2()
        .gap_4()
        .rounded(theme::RADIUS_LG)
        .border_1()
        .border_color(color(theme::BORDER))
        .bg(color(theme::SURFACE))
}

fn waiting_row(
    index: usize,
    item: &Download,
    is_busy: bool,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let file = item.file;
    let (note, tint) = match &item.stage {
        Stage::Failed(message) => (message.clone(), theme::DANGER),
        Stage::Paused => (format!("Pausado · {}", amount(item)), theme::MUTED),
        _ if item.received > 0 => (format!("Na fila · {}", amount(item)), theme::MUTED),
        _ => ("Na fila".to_owned(), theme::MUTED),
    };
    let action = match item.stage {
        Stage::Paused => Some(
            Button::new(("resume", index))
                .soft()
                .icon(IconName::Play)
                .label("Continuar")
                .on_click(move |_, _, cx| downloads::resume(file, cx)),
        ),
        Stage::Failed(_) => Some(
            Button::new(("retry", index))
                .soft()
                .icon(IconName::RefreshCw)
                .label("Tentar de novo")
                .on_click(move |_, _, cx| downloads::resume(file, cx)),
        ),
        // With nothing before it, it is about to start anyway.
        _ if is_busy => Some(
            Button::new(("first", index))
                .soft()
                .icon(IconName::ArrowUp)
                .label("Baixar agora")
                .on_click(move |_, _, cx| downloads::prioritize(file, cx)),
        ),
        _ => None,
    };
    let cover = image(item, ROW_COVER, cx);
    row(("waiting", index))
        .child(cover)
        .child(
            names(item).flex_1().child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(tint))
                    .child(note),
            ),
        )
        .child(
            h_flex()
                .flex_none()
                .gap_2()
                .children(action)
                .child(cancel_button(("cancel", index), item)),
        )
}

fn done_row(index: usize, item: &Download, cx: &mut App) -> AnyElement {
    let Stage::Done {
        at,
        outcome,
        folder,
    } = &item.stage
    else {
        return Empty.into_any_element();
    };
    let cover = image(item, ROW_COVER, cx);
    let state = AppState::get(cx);
    let file = item.file;
    let game_id = state.catalogued(item);
    let can_play = game_id.is_some_and(|id| state.can_play(id));
    let is_game = item.kind == StoreFileKind::Game;

    // What the user has to know to go on, when the game does not simply start.
    let note = match outcome {
        Outcome::Choice(_) if is_game && !can_play => Some("Há mais de um programa na pasta"),
        Outcome::Installer(_) if is_game && !can_play => {
            Some(match state.downloads.is_installing(file) {
                true => "Instalando: termine no instalador",
                false => "Precisa ser instalado",
            })
        }
        Outcome::Archive(_) => Some("Este formato precisa ser extraído por outro programa"),
        Outcome::Program(_) | Outcome::Choice(_) | Outcome::Files
            if item.kind == StoreFileKind::Patch =>
        {
            Some("Aplique na pasta do jogo")
        }
        _ => None,
    };
    let mut details = vec![
        format::bytes(item.size.unwrap_or(item.received)),
        format::ago(*at, Utc::now()),
    ];
    details.extend(note.map(str::to_owned));

    let mut actions: Vec<AnyElement> = Vec::new();
    if is_game
        && game_id.is_none()
        && let Some(game) = state.store_game(item)
    {
        let request = AddPlatformGame {
            platform: game.platform,
            external_id: game.external_id.clone(),
            game_id: None,
            status: Some(GameStatus::Backlog),
        };
        actions.push(
            Button::new(("backlog", index))
                .soft()
                .icon(IconName::Layers)
                .label("Pôr no backlog")
                .on_click(move |_, window, cx| add_to_catalogue(request.clone(), window, cx))
                .into_any_element(),
        );
    }
    match outcome {
        // The game is looked for once its installer closes.
        Outcome::Installer(_) if is_game && !can_play => {
            let installing = state.downloads.is_installing(file);
            actions.push(
                Button::new(("install", index))
                    .soft()
                    .label(if installing { "Instalando" } else { "Instalar" })
                    .loading(installing)
                    .disabled(installing)
                    .on_click(move |_, window, cx| downloads::install(file, window, cx))
                    .into_any_element(),
            );
        }
        // Out of an account, a game that came reaches the library from its program.
        Outcome::Program(_) | Outcome::Choice(_)
            if is_game && game_id.is_none() && state.store_game(item).is_none() =>
        {
            let program = match outcome {
                Outcome::Program(program) => Some(program.clone()),
                _ => None,
            };
            let title = item.game.clone();
            actions.push(
                Button::new(("library", index))
                    .soft()
                    .icon(IconName::Plus)
                    .label("Adicionar à biblioteca")
                    .on_click(move |_, window, cx| {
                        AddPcGame::open_with(program.clone(), Some(title.clone()), window, cx);
                    })
                    .into_any_element(),
            );
        }
        Outcome::Installer(path) | Outcome::Archive(path) if !can_play => {
            let label = match outcome {
                Outcome::Installer(_) => "Abrir instalador",
                _ => "Abrir arquivo",
            };
            let path = path.clone();
            actions.push(
                Button::new(("open", index))
                    .soft()
                    .label(label)
                    // The shell asks for the rights an installer needs.
                    .on_click(move |_, _, cx| cx.open_with_system(&path))
                    .into_any_element(),
            );
        }
        _ => {}
    }
    let has_program = matches!(outcome, Outcome::Program(_));
    if is_game && (can_play || has_program) {
        let play = play_button(("play", index), state.played_download(item), cx);
        actions.push(play.into_any_element());
    } else if is_game
        && !has_program
        && let Some(id) = game_id
    {
        actions.push(
            Button::new(("program", index))
                .soft()
                .label("Escolher o programa")
                .on_click(move |_, window, cx| LaunchDialog::open(id, window, cx))
                .into_any_element(),
        );
    }
    let folder = folder.clone();
    row(("done", index))
        .child(cover)
        .child(
            names(item).flex_1().child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child(details.join(" · ")),
            ),
        )
        .child(
            h_flex()
                .flex_none()
                .gap_2()
                .children(actions)
                .child(
                    icon_only(
                        Button::new(("folder", index)).secondary(),
                        IconName::FolderOpen,
                        ACTION,
                    )
                    .tooltip("Abrir pasta")
                    .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                )
                .child(
                    icon_only(
                        Button::new(("forget", index)).secondary(),
                        IconName::X,
                        ACTION,
                    )
                    .tooltip("Tirar da lista, sem apagar os arquivos")
                    .on_click(move |_, _, cx| downloads::remove(file, cx)),
                ),
        )
        .into_any_element()
}

/// Steam downloads its own games: here is only which ones wait for it.
fn steam(games: Vec<Installed>) -> impl IntoElement {
    v_flex()
        .gap_3()
        .child(group_heading(
            Some(platform_icon(Platform::Steam)),
            "Na Steam",
            games.len(),
        ))
        .children(games.into_iter().enumerate().map(|(index, game)| {
            row(("steam", index))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(game.name),
                        )
                        .child(
                            div()
                                .text_step(theme::CAPTION)
                                .text_color(color(theme::MUTED))
                                .child("Download ou atualização pendente"),
                        ),
                )
                .child(
                    Button::new(("open-steam", index))
                        .soft()
                        .icon(Icon::new(IconName::ExternalLink))
                        .label("Ver na Steam")
                        .on_click(|_, _, cx| cx.open_url("steam://open/downloads")),
                )
        }))
}
