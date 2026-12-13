//! Window frame: title bar, navigation and the current screen.

use std::sync::{Arc, LazyLock};

use gamelog_shared::{GameStatus, Platform};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    spinner::Spinner,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format, images,
    state::{AppState, Phase, Route},
    theme::{self, color},
    views::{
        finished::FinishedView, game_form::text_input, game_page, library::LibraryView,
        platforms::PlatformView, search::SearchView, settings::SettingsView, stats::StatsView,
    },
    widgets::empty_state,
};

const SIDEBAR_WIDTH: Pixels = px(212.);
const TITLE_BAR_HEIGHT: Pixels = px(52.);

static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let svg = include_bytes!("../assets/logo.svg").to_vec();
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg))
});

pub struct Shell {
    search_input: Entity<InputState>,
    finished: Entity<FinishedView>,
    library: Entity<LibraryView>,
    search: Entity<SearchView>,
    steam: Entity<PlatformView>,
    playstation: Entity<PlatformView>,
    vndb: Entity<PlatformView>,
    stats: Entity<StatsView>,
    settings: Entity<SettingsView>,
    last_route: Route,
    _state_changed: Subscription,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = text_input("", "Buscar no catálogo ou adicionar um jogo", window, cx);
        Self {
            finished: cx.new(|_| FinishedView::default()),
            library: cx.new(|_| LibraryView::new()),
            search: cx.new(|cx| SearchView::new(search_input.clone(), cx)),
            steam: cx.new(|cx| PlatformView::new(Platform::Steam, window, cx)),
            playstation: cx.new(|cx| PlatformView::new(Platform::Playstation, window, cx)),
            vndb: cx.new(|cx| PlatformView::new(Platform::Vndb, window, cx)),
            stats: cx.new(|_| StatsView::default()),
            settings: cx.new(|cx| SettingsView::new(window, cx)),
            _state_changed: cx.observe_in(
                &AppState::global(cx),
                window,
                |this, state, window, cx| {
                    this.clear_stale_search(state.read(cx).route, window, cx);
                    // Every screen reads the state while rendering, so redraw them all.
                    cx.refresh_windows();
                },
            ),
            last_route: AppState::get(cx).route,
            search_input,
        }
    }

    /// Empties and leaves the search bar once the user moves on. A game opened from the results keeps
    /// the query, so that going back finds them again.
    fn clear_stale_search(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.last_route, route) == route {
            return;
        }
        if route != Route::Search && self.search_input.focus_handle(cx).is_focused(window) {
            window.blur(cx);
        }
        let in_use = matches!(route, Route::Search | Route::Game(_));
        if !in_use && !self.search_input.read(cx).value().is_empty() {
            self.search_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn title_bar(&self) -> impl IntoElement {
        TitleBar::new()
            .h(TITLE_BAR_HEIGHT)
            .pl_0()
            .bg(color(theme::SIDEBAR))
            .border_color(color(theme::SIDEBAR))
            .child(
                h_flex()
                    .flex_none()
                    .w(SIDEBAR_WIDTH)
                    .pl_6()
                    .gap_2p5()
                    .child(img(LOGO.clone()).size(px(24.)))
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("GameLog"),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .px_8()
                    .gap_2()
                    .child(
                        // Without this, Windows takes the clicks as window dragging.
                        div().occlude().flex_1().max_w(px(560.)).child(
                            Input::new(&self.search_input)
                                .prefix(Icon::new(IconName::Search).size_4())
                                .cleanable(true),
                        ),
                    )
                    .child(
                        div().occlude().child(
                            Button::new("reload")
                                .ghost()
                                .small()
                                .icon(Icon::new(IconName::RefreshCw).size_4())
                                .tooltip("Atualizar")
                                .on_click(|_, _, cx| reload(cx)),
                        ),
                    ),
            )
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let route = state.route;
        let finished = state.library.finished.len();
        let playing = state.count_with_status(GameStatus::Playing);
        let account = |platform: Platform, icon: IconName| {
            let games = state.library.platform_games.iter();
            let count = games.filter(|game| game.platform == platform).count();
            nav_item(
                Route::Platform(platform),
                icon,
                format::platform(platform),
                (count > 0).then_some(count),
                route,
            )
        };

        v_flex()
            .flex_none()
            .w(SIDEBAR_WIDTH)
            .h_full()
            .px_3()
            .pb_3()
            .gap_0p5()
            .bg(color(theme::SIDEBAR))
            .child(nav_heading("Coleção"))
            .child(nav_item(
                Route::Finished,
                IconName::Trophy,
                "Jogos Zerados",
                Some(finished),
                route,
            ))
            .child(nav_item(
                Route::Library,
                IconName::LibraryBig,
                "Biblioteca",
                (playing > 0).then_some(playing),
                route,
            ))
            .child(nav_item(
                Route::Stats,
                IconName::ChartColumn,
                "Estatísticas",
                None,
                route,
            ))
            .child(nav_heading("Contas").mt_4())
            .child(account(Platform::Steam, IconName::Monitor))
            .child(account(Platform::Playstation, IconName::Gamepad2))
            .child(account(Platform::Vndb, IconName::BookOpen))
            .child(div().flex_1())
            .child(nav_item(
                Route::Settings,
                IconName::Settings,
                "Configurações",
                None,
                route,
            ))
    }
    fn content(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let state = AppState::get(cx);
        let route = state.route;
        if route == Route::Settings {
            return self.settings.clone().into_any_element();
        }
        match state.phase.clone() {
            Phase::Setup => empty_state(
                IconName::ServerCog,
                "Conecte seu servidor",
                "Informe o endereço e o token do backend para carregar seu catálogo.",
            )
            .child(
                Button::new("open-settings")
                    .primary()
                    .label("Abrir configurações")
                    .on_click(|_, _, cx| AppState::navigate(Route::Settings, cx)),
            )
            .into_any_element(),
            Phase::Loading => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .child(Spinner::new())
                .into_any_element(),
            Phase::Failed(message) => {
                empty_state(IconName::ServerOff, "Catálogo indisponível", message)
                    .child(
                        Button::new("retry")
                            .primary()
                            .label("Tentar de novo")
                            .on_click(|_, _, cx| reload(cx)),
                    )
                    .into_any_element()
            }
            Phase::Ready => match route {
                Route::Finished => self.finished.clone().into_any_element(),
                Route::Library => self.library.clone().into_any_element(),
                Route::Search => self.search.clone().into_any_element(),
                Route::Platform(Platform::Steam) => self.steam.clone().into_any_element(),
                Route::Platform(Platform::Vndb) => self.vndb.clone().into_any_element(),
                Route::Platform(Platform::Playstation) => {
                    self.playstation.clone().into_any_element()
                }
                Route::Stats => self.stats.clone().into_any_element(),
                Route::Settings => self.settings.clone().into_any_element(),
                Route::Game(id) => game_page::render(id, window, cx),
            },
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(color(theme::BACKGROUND))
            .text_color(color(theme::TEXT))
            .child(self.title_bar())
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.sidebar(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.content(window, cx)),
                    ),
            )
    }
}

fn reload(cx: &mut App) {
    images::forget_failures(cx);
    AppState::global(cx).update(cx, |state, cx| state.reload(cx));
}

fn nav_heading(label: &'static str) -> Div {
    div()
        .px_3()
        .pt_2()
        .pb_1()
        .text_xs()
        .text_color(color(theme::MUTED))
        .child(label)
}

fn nav_item(
    target: Route,
    icon: IconName,
    label: &'static str,
    count: Option<usize>,
    current: Route,
) -> impl IntoElement {
    let active = target == current;
    h_flex()
        .id(label)
        .h(px(36.))
        .px_3()
        .gap_3()
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(color(if active { theme::TEXT } else { theme::MUTED }))
        .when(active, |this| {
            this.bg(color(theme::RAISED))
                .font_weight(FontWeight::MEDIUM)
        })
        .when(!active, |this| {
            this.hover(|this| {
                this.bg(color(theme::SURFACE))
                    .text_color(color(theme::TEXT))
            })
        })
        .on_click(move |_, _, cx| AppState::navigate(target, cx))
        .child(Icon::new(icon).size_4())
        .child(div().flex_1().child(label))
        .children(count.map(|count| {
            div()
                .text_xs()
                .text_color(color(theme::MUTED))
                .child(count.to_string())
        }))
}
