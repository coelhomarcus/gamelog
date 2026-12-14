//! Window frame: title bar, navigation and the current screen.

use std::sync::{Arc, LazyLock};

use chrono::{DateTime, NaiveDate, Utc};
use gamelog_shared::{GameInput, GameStatus, Platform};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _, TitleBar, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format, images,
    state::{AppState, Phase, Route, SettingsTab, notify_error},
    theme::{self, TypeScale as _, color},
    toast,
    views::{
        backlog::BacklogView,
        friends::{self, FriendsBar, Mode},
        game_form::text_input,
        game_page,
        home::HomeView,
        installed::{self, InstalledView},
        library::LibraryView,
        platforms::{PlatformView, overview},
        search::SearchView,
        settings::SettingsView,
        stats::StatsView,
        tiles,
        upcoming::{UpcomingView, today, upcoming},
        wishlist::{WishlistView, wishes},
    },
    widgets::{
        ICON_BUTTON, REFRESH_TURN, avatar, cover, empty_state, platform_icon, refresh_button,
    },
};

const SIDEBAR_WIDTH: Pixels = px(228.);
const TITLE_BAR_HEIGHT: Pixels = px(44.);
const SEARCH_WIDTH: Pixels = px(520.);
/// The others are in the carousel of the home page.
const MAX_PLAYING: usize = 5;
const AVATAR_SIZE: Pixels = px(30.);
/// From one overlapped avatar to the next.
const AVATAR_STEP: Pixels = px(22.);

/// Width of the current screen: what the bars at both sides leave. The screens lay themselves out
/// from it.
pub fn page_width(window: &Window, cx: &App) -> Pixels {
    window.viewport_size().width - SIDEBAR_WIDTH - friends::width(window, cx)
}

static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let svg = include_bytes!("../assets/logo.svg").to_vec();
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg))
});

/// What the sidebar counts. The window redraws for every image that arrives, so these are worked
/// out again only when the library, the prices or the day change.
#[derive(Default)]
struct Counts {
    /// The revision of the state and the day they were counted for.
    key: Option<(u64, NaiveDate)>,
    playing: Vec<(i64, GameInput)>,
    total: usize,
    backlog: usize,
    /// What this computer can start.
    installed: usize,
    wished: usize,
    on_sale: usize,
    coming: usize,
    accounts: Vec<(Platform, usize)>,
}

impl Counts {
    fn of(state: &AppState, key: (u64, NaiveDate)) -> Self {
        let wishes = wishes(state);
        Self {
            key: Some(key),
            playing: state
                .library
                .games
                .iter()
                .filter(|game| game.data.status == Some(GameStatus::Playing))
                .take(MAX_PLAYING)
                .map(|game| (game.id, game.data.clone()))
                .collect(),
            total: state.library.games.len(),
            backlog: state.count_with_status(GameStatus::Backlog),
            installed: installed::catalogued(state).len() + installed::outside(state).len(),
            wished: wishes.len(),
            on_sale: wishes
                .iter()
                .filter(|wish| wish.discount(state).is_some())
                .count(),
            coming: upcoming(state, key.1).len(),
            accounts: Platform::ALL
                .into_iter()
                .map(|platform| (platform, overview(platform, state)))
                .collect(),
        }
    }

    fn account(&self, platform: Platform) -> usize {
        self.accounts
            .iter()
            .find_map(|(other, count)| (*other == platform).then_some(*count))
            .unwrap_or(0)
    }
}

pub struct Shell {
    /// Takes the focus on a click outside any field, so the search bar lets go of it.
    focus_handle: FocusHandle,
    search_input: Entity<InputState>,
    home: Entity<HomeView>,
    library: Entity<LibraryView>,
    backlog: Entity<BacklogView>,
    installed: Entity<InstalledView>,
    wishlist: Entity<WishlistView>,
    upcoming: Entity<UpcomingView>,
    search: Entity<SearchView>,
    steam: Entity<PlatformView>,
    playstation: Entity<PlatformView>,
    vndb: Entity<PlatformView>,
    jast: Entity<PlatformView>,
    stats: Entity<StatsView>,
    settings: Entity<SettingsView>,
    friends: Entity<FriendsBar>,
    last_route: Route,
    /// The account whose avatar the pointer is on, named beside the group.
    hovered_account: Option<Platform>,
    /// The user asked to reload the catalogue and the answer has not arrived.
    reloading: bool,
    counts: Counts,
    _state_changed: Subscription,
    _shortcuts: Subscription,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = text_input("", "Buscar no catálogo ou adicionar um jogo", window, cx);
        let input = search_input.downgrade();
        let shortcuts = cx.observe_keystrokes(move |_, event, window, cx| {
            let key = &event.keystroke;
            if key.key == "k" && key.modifiers.control && !window.has_active_dialog(cx) {
                input.update(cx, |input, cx| input.focus(window, cx)).ok();
            }
        });
        Self {
            focus_handle: cx.focus_handle(),
            home: cx.new(HomeView::new),
            backlog: cx.new(|_| BacklogView::new()),
            installed: cx.new(|_| InstalledView::new()),
            wishlist: cx.new(|_| WishlistView::new()),
            upcoming: cx.new(|_| UpcomingView::new()),
            library: cx.new(LibraryView::new),
            search: cx.new(|cx| SearchView::new(search_input.clone(), cx)),
            steam: cx.new(|cx| PlatformView::new(Platform::Steam, window, cx)),
            playstation: cx.new(|cx| PlatformView::new(Platform::Playstation, window, cx)),
            vndb: cx.new(|cx| PlatformView::new(Platform::Vndb, window, cx)),
            jast: cx.new(|cx| PlatformView::new(Platform::Jast, window, cx)),
            stats: cx.new(|_| StatsView::default()),
            settings: cx.new(|cx| SettingsView::new(window, cx)),
            friends: cx.new(|_| FriendsBar::default()),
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
            hovered_account: None,
            reloading: false,
            counts: Counts::default(),
            _shortcuts: shortcuts,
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

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // The search is centred in the window, not in what the logo and the window buttons leave.
        let side = ((window.viewport_size().width - SEARCH_WIDTH) / 2.).max(px(0.));
        let is_empty = self.search_input.read(cx).value().is_empty();
        let shortcut = || {
            div()
                .px_1p5()
                .rounded(theme::RADIUS_XS)
                .border_1()
                .border_color(color(theme::BORDER))
                .text_xs()
                .text_color(color(theme::MUTED))
                .child("Ctrl K")
        };
        TitleBar::new()
            .h(TITLE_BAR_HEIGHT)
            .pl_0()
            .bg(color(theme::BACKGROUND))
            .border_color(color(theme::BORDER))
            .child(
                h_flex()
                    .flex_none()
                    .w(side)
                    .pl_6()
                    .gap_2p5()
                    .child(img(LOGO.clone()).size(px(26.)))
                    .child(
                        div()
                            .text_step(theme::SECTION)
                            .font_weight(FontWeight::BOLD)
                            .text_color(color(theme::STRONG))
                            .child("GameLog"),
                    ),
            )
            .child(
                // Without this, Windows takes the clicks as window dragging.
                div().occlude().flex_none().w(SEARCH_WIDTH).child(
                    Input::new(&self.search_input)
                        .prefix(Icon::new(IconName::Search).size_4())
                        .cleanable(true)
                        .when(is_empty, |this| this.suffix(shortcut())),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .justify_end()
                    .pr_2()
                    .gap_2()
                    .children(
                        friends::open_button(window, cx)
                            .map(|button| div().occlude().child(button)),
                    )
                    .child(
                        div().occlude().child(
                            refresh_button(
                                Button::new("reload").small(),
                                self.reloading,
                                ICON_BUTTON,
                            )
                            .tooltip("Recarregar o catálogo do servidor")
                            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                        ),
                    ),
            )
    }

    /// Reads the catalogue again because the user asked, and says how it went.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if AppState::get(cx).api().is_none() {
            notify_error("Configure o servidor primeiro.", window, cx);
            return;
        }
        if std::mem::replace(&mut self.reloading, true) {
            return;
        }
        cx.notify();
        images::forget_failures(cx);
        let request = AppState::global(cx).update(cx, |state, cx| state.fetch(cx));
        // The answer may take less than a blink, so the icon always completes a turn.
        let turn = cx.background_executor().timer(REFRESH_TURN);
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            turn.await;
            this.update_in(cx, |this, window, cx| {
                this.reloading = false;
                cx.notify();
                match result {
                    Ok(()) => toast::success("Catálogo atualizado", window, cx),
                    Err(error) => notify_error(error.to_string(), window, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let route = state.route;
        let Counts {
            total,
            backlog,
            installed,
            wished,
            on_sale,
            coming,
            ..
        } = self.counts;
        let current = self.counts.playing.clone();
        let account = |platform: Platform| {
            let count = self.counts.account(platform);
            let expired =
                platform == Platform::Playstation && state.integrations.playstation_expired;
            nav_item(
                Route::Platform(platform),
                platform_icon(platform),
                format::platform(platform),
                (count > 0).then_some(count),
                route,
            )
            .when(expired, |this| {
                this.child(
                    Icon::new(IconName::TriangleAlert)
                        .size_4()
                        .text_color(color(theme::GOLD)),
                )
                .tooltip(|window, cx| {
                    Tooltip::new("O acesso à PlayStation venceu").build(window, cx)
                })
            })
        };

        let account_items = [
            account(Platform::Steam),
            account(Platform::Playstation),
            account(Platform::Vndb),
            account(Platform::Jast),
        ];
        let collection = [
            nav_item(
                Route::Library,
                IconName::LibraryBig,
                "Biblioteca",
                (total > 0).then_some(total),
                route,
            ),
            nav_item(
                Route::Backlog,
                IconName::Layers,
                "Backlog",
                (backlog > 0).then_some(backlog),
                route,
            ),
            nav_item(
                Route::Installed,
                IconName::Gamepad2,
                "Instalados",
                (installed > 0).then_some(installed),
                route,
            ),
            // The sales take the place of the count: they are what makes one open the page.
            nav_item(
                Route::Wishlist,
                IconName::Heart,
                "Desejados",
                (wished > 0 && on_sale == 0).then_some(wished),
                route,
            )
            .when(on_sale > 0, |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(color(theme::SUCCESS))
                        .child(format!("{on_sale} em promo")),
                )
            }),
            nav_item(
                Route::Upcoming,
                IconName::CalendarDays,
                "Lançamentos",
                (coming > 0).then_some(coming),
                route,
            ),
            nav_item(
                Route::Stats,
                IconName::ChartColumn,
                "Estatísticas",
                None,
                route,
            ),
        ];
        // What runs now comes first, whatever its status.
        let running: Vec<(i64, GameInput, Option<DateTime<Utc>>)> = (state.journal.running.iter())
            .filter_map(|(id, running)| {
                let game = state.game(*id)?;
                Some((*id, game.data.clone(), Some(running.started_at)))
            })
            .collect();
        let current = current
            .into_iter()
            .filter(|(id, _)| !state.journal.running.contains_key(id))
            .map(|(id, game)| (id, game, None));
        let listed: Vec<_> = running.into_iter().chain(current).collect();
        let shortcuts: Vec<_> = listed
            .into_iter()
            .map(|(id, game, since)| game_shortcut(id, game, since, route, cx))
            .collect();
        let has_shortcuts = !shortcuts.is_empty();

        v_flex()
            .flex_none()
            .w(SIDEBAR_WIDTH)
            .h_full()
            .py_3()
            .gap_0p5()
            .border_r_1()
            .border_color(color(theme::BORDER))
            .child(
                // A small window has no room for everything, so this part scrolls.
                v_flex()
                    .id("sidebar-nav")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .gap_0p5()
                    .child(nav_item(
                        Route::Home,
                        IconName::House,
                        "Início",
                        None,
                        route,
                    ))
                    .when(has_shortcuts, |this| {
                        this.child(nav_heading("Jogando agora").mt_3())
                    })
                    .children(shortcuts)
                    .child(nav_heading("Coleção").mt_3())
                    .children(collection)
                    .child(nav_heading("Contas").mt_3())
                    .children(account_items),
            )
            .child(
                v_flex()
                    .flex_none()
                    .px_3()
                    .gap_0p5()
                    .child(nav_item(
                        Route::Settings,
                        IconName::Settings,
                        "Configurações",
                        None,
                        route,
                    ))
                    .children(self.account_group(cx)),
            )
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
                    .on_click(|_, _, cx| AppState::open_settings(SettingsTab::Server, cx)),
            )
            .into_any_element(),
            Phase::Loading => tiles::skeleton(window, cx).into_any_element(),
            Phase::Failed(message) => {
                empty_state(IconName::ServerOff, "Catálogo indisponível", message)
                    .child(
                        Button::new("retry")
                            .primary()
                            .label("Tentar de novo")
                            .loading(self.reloading)
                            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                    )
                    .into_any_element()
            }
            Phase::Ready => match route {
                Route::Home => self.home.clone().into_any_element(),
                Route::Library => self.library.clone().into_any_element(),
                Route::Backlog => self.backlog.clone().into_any_element(),
                Route::Installed => self.installed.clone().into_any_element(),
                Route::Wishlist => self.wishlist.clone().into_any_element(),
                Route::Upcoming => self.upcoming.clone().into_any_element(),
                Route::Search => self.search.clone().into_any_element(),
                Route::Platform(Platform::Steam) => self.steam.clone().into_any_element(),
                Route::Platform(Platform::Vndb) => self.vndb.clone().into_any_element(),
                Route::Platform(Platform::Jast) => self.jast.clone().into_any_element(),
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
        images::begin_frame(cx);
        let state = AppState::get(cx);
        let key = (state.revision, today());
        if self.counts.key != Some(key) {
            self.counts = Counts::of(state, key);
        }
        let friends = friends::mode(window, cx);
        // GPUI moves the focus only to an element that tracks it, so without this a click on
        // empty space leaves the search bar focused.
        v_flex()
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(color(theme::BACKGROUND))
            .text_color(color(theme::TEXT))
            .child(self.title_bar(window, cx))
            .child(
                h_flex()
                    .relative()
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
                    )
                    .when(friends == Mode::Beside, |this| {
                        this.child(self.friends.clone())
                    })
                    .when(friends == Mode::Over, |this| {
                        this.child(
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .h_full()
                                .occlude()
                                .shadow_lg()
                                .child(self.friends.clone()),
                        )
                    }),
            )
    }
}

fn nav_heading(label: &'static str) -> Div {
    div()
        .flex_none()
        .px_3()
        .pt_2()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::MUTED))
        .child(label)
}

/// A game being played, one click away from any screen.
/// `since` is when it started running, for a game open right now.
fn game_shortcut(
    id: i64,
    game: GameInput,
    since: Option<DateTime<Utc>>,
    current: Route,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let active = current == Route::Game(id);
    h_flex()
        .id(("playing", id as u64))
        .flex_none()
        .px_3()
        .py_1p5()
        .gap_3()
        .rounded(theme::RADIUS)
        .cursor_pointer()
        .text_sm()
        .when(active, |this| {
            this.bg(color(theme::RAISED))
                .text_color(color(theme::STRONG))
        })
        .hover(|this| {
            this.bg(color(theme::SURFACE))
                .text_color(color(theme::STRONG))
        })
        .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx))
        .child(cover(&game, px(24.), cx))
        .child(div().flex_1().min_w_0().truncate().child(game.title))
        .children(since.map(|since| {
            let minutes = (Utc::now() - since).num_minutes();
            h_flex()
                .flex_none()
                .gap_1p5()
                .text_xs()
                .text_color(color(theme::SUCCESS))
                .child(div().size_1p5().rounded_full().bg(color(theme::SUCCESS)))
                .child(format::minutes(minutes))
        }))
}

fn nav_item(
    target: Route,
    icon: impl Into<Icon>,
    label: &'static str,
    count: Option<usize>,
    current: Route,
) -> Stateful<Div> {
    let active = target == current;
    h_flex()
        .id(label)
        .flex_none()
        .h(px(38.))
        .px_3()
        .gap_3()
        .rounded(theme::RADIUS)
        .cursor_pointer()
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(if active { theme::STRONG } else { theme::MUTED }))
        .when(active, |this| this.bg(color(theme::PRIMARY).opacity(0.22)))
        // Set even when it changes nothing, or GPUI misses the pointer leaving the active item.
        .hover(|this| {
            if active {
                return this;
            }
            this.bg(color(theme::SURFACE))
                .text_color(color(theme::STRONG))
        })
        .on_click(move |_, _, cx| AppState::navigate(target, cx))
        .child(
            icon.into()
                .size_4()
                .when(active, |this| this.text_color(color(theme::ACCENT))),
        )
        .child(div().flex_1().child(label))
        .children(count.map(|count| {
            div()
                .text_xs()
                .text_color(color(theme::MUTED))
                .child(count.to_string())
        }))
}

impl Shell {
    /// The avatars of the connected accounts, overlapped, with the name of one beside them: the
    /// one under the pointer, or the first. A click opens that account.
    fn account_group(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let profiles = AppState::get(cx).profiles.clone();
        let named = self
            .hovered_account
            .and_then(|platform| profiles.iter().find(|p| p.platform == platform))
            .or(profiles.first())?
            .clone();
        let width = AVATAR_STEP * profiles.len().saturating_sub(1) as f32 + AVATAR_SIZE;
        let mut avatars: Vec<_> = profiles
            .iter()
            .enumerate()
            .map(|(index, profile)| {
                let platform = profile.platform;
                let face = avatar(profile.avatar_url.as_deref(), &profile.name, cx);
                div()
                    // Without an id GPUI never reports the pointer leaving.
                    .id(("account-avatar", index))
                    .absolute()
                    .top_0()
                    .left(AVATAR_STEP * index as f32)
                    // Where two overlap, the pointer is only on the one in front.
                    .occlude()
                    .size(AVATAR_SIZE)
                    .rounded_full()
                    .border_2()
                    .border_color(color(theme::BACKGROUND))
                    .bg(color(theme::RAISED))
                    .cursor_pointer()
                    .child(face)
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.hovered_account = Some(platform);
                        } else if this.hovered_account == Some(platform) {
                            this.hovered_account = None;
                        }
                        cx.notify();
                    }))
                    .on_click(move |_, _, cx| AppState::navigate(Route::Platform(platform), cx))
            })
            .collect();
        // GPUI paints in order, so the last one is in front.
        if let Some(front) = profiles
            .iter()
            .position(|profile| Some(profile.platform) == self.hovered_account)
        {
            let avatar = avatars.remove(front);
            avatars.push(avatar);
        }
        Some(
            h_flex()
                .flex_none()
                .mt_2()
                .px_3()
                .pt_3()
                .gap_3()
                .border_t_1()
                .border_color(color(theme::BORDER))
                .child(
                    div()
                        .relative()
                        .flex_none()
                        .w(width)
                        .h(AVATAR_SIZE)
                        .children(avatars),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(named.name),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color(theme::MUTED))
                                .child(format::platform(named.platform)),
                        ),
                ),
        )
    }
}
