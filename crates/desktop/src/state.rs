//! The in-memory copy of the library and the actions shared by every screen.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    env, fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::Context as _;

use chrono::{DateTime, Local, Utc};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Global, SharedString, Task, Window,
};
use uroboros_backend::{Backend, config::ProviderSettings};
use uroboros_shared::{
    AccountArtwork, AccountFriends, AccountList, AccountProfile, AchievementReport,
    AddPlatformGame, ArtworkKind, ArtworkSource, FinishedEntry, FriendOwner, Game, GameStatus,
    HidePlatformGame, IntegrationStatus, Library, LogoPlace, NewsItem, PageArt, Platform,
    PlatformGame, PlaySession, Showcase, Store, StorePrice, StoreShelf, TranslationRequest,
    TrendingGame,
};

use crate::{
    api::{Api, ApiError, ApiResult, Subject, runtime},
    backup,
    config::{self, Config, Emulator, IconSource, Launch},
    downloads::Downloads,
    edit::{self, Edit, IntoEdits},
    format, images,
    index::Index,
    instance,
    launcher::{self, Installed, InstalledGames, Run, Start},
    nav::{History, Owned, Route, Tab},
    owned::{self, Resolved},
    playing::{self, Played, Playing},
    sessions::{self, Found, Journal, Launched, Watch},
    shortcut, theme, toast, tray,
};

/// The backend keeps its answer for a little less.
const FRIENDS_INTERVAL: Duration = Duration::from_secs(60);
/// How often the Steam libraries are read again, to see games installed or removed meanwhile.
const INSTALLED_INTERVAL: Duration = Duration::from_secs(30);
/// How often it is asked whether the processes are due another look.
const SESSIONS_TICK: Duration = Duration::from_millis(500);
/// Between a game closing and the window coming back: while the game still leaves the screen, Windows
/// would keep the window behind.
const RETURN_WAIT: Duration = Duration::from_secs(1);
/// The shelves of a store are asked for again after this, when its page is opened. The backend
/// keeps them for as long.
const SHELVES_LIFETIME: Duration = Duration::from_secs(30 * 60);
/// What a game announced is asked for again after this, when its page is opened.
const NEWS_LIFETIME: Duration = Duration::from_secs(60 * 60);

/// The parts of the settings, one on screen at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    /// The name and picture of the user, over the accounts.
    Profile,
    General,
    /// The theme and what the title bar shows.
    Appearance,
    Integrations,
    /// Where the downloads of JAST Store go.
    Downloads,
    /// The emulators supported, one card each.
    Emulators,
    /// The games hidden from their accounts, which leave everything but the catalogue.
    Hidden,
    /// The games taken out of the library list only.
    HiddenFromLibrary,
    Backup,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// The catalogue is being opened or read.
    Loading,
    Ready,
    Failed(SharedString),
}

/// Progress of the "find covers" run.
#[derive(Debug, Clone, Copy, Default)]
pub struct MatchProgress {
    pub done: usize,
    pub total: usize,
    pub matched: usize,
}

/// The achievements of a game, as far as they have been read.
#[derive(Debug, Clone)]
pub enum Achievements {
    Pending,
    Ready(AchievementReport),
    Failed(SharedString),
}

/// The Portuguese of a description, as far as it is known.
#[derive(Debug, Clone, PartialEq)]
pub enum Translated {
    /// Looking for a translation made before.
    Checking,
    /// Never translated: it waits for the user to ask.
    Untranslated,
    Pending,
    Ready(String),
    Failed(SharedString),
}

/// The presentation of a game, as far as it has been read.
#[derive(Debug, Clone)]
pub enum Presentation {
    Pending,
    Ready(Showcase),
    Failed(SharedString),
}

/// Something read from the server on demand, as far as it has been read.
#[derive(Debug, Clone, PartialEq)]
pub enum Loaded<T> {
    Pending,
    Ready(T),
    Failed(SharedString),
}

/// The friends on the connected accounts, as last read.
#[derive(Debug, Clone, PartialEq)]
pub enum Friends {
    Pending,
    Ready(Vec<AccountFriends>),
    Failed(ApiError),
}

/// Where a request for the time to beat of a game stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Pending,
    Done,
    /// Why, as the server put it.
    Failed(SharedString),
}

pub struct AppState {
    pub config: Config,
    pub phase: Phase,
    pub route: Route,
    pub history: History,
    pub settings_tab: SettingsTab,
    /// Whoever changes it works out `index` again.
    pub library: Library,
    index: Index,
    pub integrations: IntegrationStatus,
    pub matching: Option<MatchProgress>,
    to_match: VecDeque<i64>,
    /// Games whose time to beat was looked up since the app started.
    pub time_lookups: HashMap<i64, Lookup>,
    /// Steam prices of the catalogue and the wishlist, by app id. Empty until they arrive.
    pub prices: HashMap<i64, StorePrice>,
    /// The prices were asked for and have not arrived.
    pub prices_pending: bool,
    /// The connected accounts as the sidebar shows them.
    pub profiles: Vec<AccountProfile>,
    pub friends: Friends,
    /// Achievements of the games opened since the app started.
    pub achievements: HashMap<Subject, Achievements>,
    /// The logos and banners looked up for the pages opened since the app started, by what they are
    /// looked up by: the title and the Steam app.
    pub page_art: HashMap<(String, Option<i64>), Loaded<PageArt>>,
    /// What the developer of each Steam game announced, and when it was asked for.
    pub news: HashMap<i64, (Instant, Loaded<Vec<NewsItem>>)>,
    /// The logo the user is placing on the page open now, and where it is so far.
    pub placing_logo: Option<(Subject, LogoPlace)>,
    /// Presentations of the games opened since the app started.
    pub presentations: HashMap<Subject, Presentation>,
    /// Descriptions put into Portuguese, by their original text.
    pub translations: HashMap<String, Translated>,
    /// The Steam friends who own each app looked at since the app started. Only in memory.
    pub owners: HashMap<i64, Loaded<Vec<FriendOwner>>>,
    /// What the Steam friends played lately, without what the user has. Only in memory.
    pub trending: Option<Loaded<Vec<TrendingGame>>>,
    /// The shelves of the stores opened since the app started, and when they were asked for.
    pub shelves: HashMap<Store, (Instant, Loaded<Vec<StoreShelf>>)>,
    /// The Steam games on this computer, by app id. Empty until the first reading, and on a
    /// computer without Steam.
    pub installed: InstalledGames,
    /// The games running now and the sessions the server has not taken yet.
    pub journal: Journal,
    pub downloads: Downloads,
    /// The games that are opening, running or closing now, for their buttons.
    pub playing: Playing,
    /// The game the window was minimised for.
    aside_for: Option<Played>,
    /// Processes Uroboros started, by game, so that games with no folder to watch are found too.
    launched: Vec<(Played, Launched)>,
    /// When the journal was last written down.
    journal_kept: Instant,
    sending_sessions: bool,
    /// A game to start once the library and the Steam games are read, for a shortcut that opened
    /// the app.
    pending_play: Option<i64>,
    /// The Steam libraries were read at least once.
    installed_read: bool,
    /// Grows whenever the library or the prices change, so that what is worked out from them
    /// can be kept until then.
    pub revision: u64,
    api: Option<Api>,
}

struct GlobalState(Entity<AppState>);

impl Global for GlobalState {}

impl AppState {
    pub fn init(cx: &mut App) {
        let config = Config::load();
        theme::apply(config.theme, cx);
        let journal = Journal::load();
        // A game still open from the last time is followed on.
        let launched = (journal.launched.iter())
            .map(|(game_id, launched)| (Played::Game(*game_id), *launched))
            .collect();
        // Without the library, the app opens on the diary.
        let route = match config.tabs_off.contains(&Tab::Library) {
            true => Route::Catalogue,
            false => Route::Home,
        };
        let state = cx.new(|_| Self {
            config,
            phase: Phase::Loading,
            route,
            history: History::default(),
            settings_tab: SettingsTab::General,
            library: Library::default(),
            index: Index::default(),
            integrations: IntegrationStatus::default(),
            matching: None,
            to_match: VecDeque::new(),
            time_lookups: HashMap::new(),
            prices: HashMap::new(),
            prices_pending: false,
            profiles: Vec::new(),
            friends: Friends::Pending,
            achievements: HashMap::new(),
            page_art: HashMap::new(),
            news: HashMap::new(),
            placing_logo: None,
            presentations: HashMap::new(),
            translations: HashMap::new(),
            owners: HashMap::new(),
            trending: None,
            shelves: HashMap::new(),
            installed: InstalledGames::new(),
            journal,
            downloads: Downloads::load(),
            playing: Playing::default(),
            aside_for: None,
            launched,
            journal_kept: Instant::now(),
            sending_sessions: false,
            pending_play: None,
            installed_read: false,
            revision: 0,
            api: None,
        });
        state.update(cx, |state, cx| {
            state.open_catalogue(cx);
            state.watch_friends(cx);
            state.watch_installed(cx);
            state.watch_sessions(cx);
        });
        cx.set_global(GlobalState(state));
        crate::views::rom_import::watch(cx);
    }

    /// A state holding `library`, with no server behind it.
    #[cfg(test)]
    pub fn for_tests(library: Library) -> Self {
        Self {
            config: Config::default(),
            phase: Phase::Ready,
            route: Route::Home,
            history: History::default(),
            settings_tab: SettingsTab::General,
            index: Index::of(&library),
            library,
            integrations: IntegrationStatus::default(),
            matching: None,
            to_match: VecDeque::new(),
            time_lookups: HashMap::new(),
            prices: HashMap::new(),
            prices_pending: false,
            profiles: Vec::new(),
            friends: Friends::Pending,
            achievements: HashMap::new(),
            page_art: HashMap::new(),
            news: HashMap::new(),
            placing_logo: None,
            presentations: HashMap::new(),
            translations: HashMap::new(),
            owners: HashMap::new(),
            trending: None,
            shelves: HashMap::new(),
            installed: InstalledGames::new(),
            journal: Journal::default(),
            downloads: Downloads::default(),
            playing: Playing::default(),
            aside_for: None,
            launched: Vec::new(),
            journal_kept: Instant::now(),
            sending_sessions: false,
            pending_play: None,
            installed_read: false,
            revision: 0,
            api: None,
        }
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalState>().0.clone()
    }

    pub fn get(cx: &App) -> &Self {
        cx.global::<GlobalState>().0.read(cx)
    }

    pub fn navigate(route: Route, cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            if state.route != route {
                state.history.leave(state.route);
            }
            state.show(route, cx);
        });
    }

    /// Opens a tab where it was left.
    pub fn open_tab(tab: Tab, cx: &mut App) {
        let state = Self::get(cx);
        let target = state.history.target(tab, state.route);
        Self::navigate(target, cx);
    }

    pub fn back(cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            if let Some(route) = state.history.back(state.route) {
                state.show(route, cx);
            }
        });
    }

    /// Opens the page of a catalogue game, in the diary or among the wishes.
    pub fn open_game(id: i64, cx: &mut App) {
        let page = owned::page_of(id, Self::get(cx));
        Self::navigate(page, cx);
    }

    /// From a game to the wall of covers of `tab` it was opened on, as the user left it.
    pub fn back_to_wall(tab: Tab, cx: &mut App) {
        match Self::get(cx).history.wall(tab) {
            (_, true) => Self::back(cx),
            (route, false) => Self::navigate(route, cx),
        }
    }

    pub fn forward(cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            if let Some(route) = state.history.forward(state.route) {
                state.show(route, cx);
            }
        });
    }

    /// Leaves the page of a game being removed, for good.
    pub fn leave_game(id: i64, cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            for page in [
                Route::Game(id),
                Route::Wished(id),
                Route::Owned(Owned::Game(id)),
            ] {
                state.history.forget(page, state.route);
                if state.route == page {
                    let fallback = page.tab().map_or(Route::Catalogue, Tab::start);
                    let previous = state.history.back(page).unwrap_or(fallback);
                    state.history.forget(page, previous);
                    state.show(previous, cx);
                }
            }
        });
    }

    fn show(&mut self, route: Route, cx: &mut Context<Self>) {
        let route = match route {
            // The history, a game started from the taskbar or a link may still lead to a tab the user
            // turned off.
            route if route.tab().is_some_and(|tab| !self.is_tab_on(tab)) => Route::Catalogue,
            Route::Home => owned::first(self).map_or(Route::Home, Route::Owned),
            route => route,
        };
        if self.route != route {
            self.route = route;
            // What was not saved of it stays behind.
            self.placing_logo = None;
            cx.notify();
        }
        if let Route::Shop(store) = route {
            self.load_shelves(store, false, cx);
        } else if let Some(id) = self.page_game(route) {
            self.load_game_page(id, cx);
        } else if let Route::Owned(owned) = route
            && let Some(Resolved::Account(game)) = owned::resolve(owned, self)
        {
            let subject = Subject::Account(game.platform, game.external_id.clone());
            let app = (game.platform == Platform::Steam)
                .then(|| game.external_id.parse().ok())
                .flatten();
            let title = game.name.clone();
            self.load_achievements(subject.clone(), false, cx);
            self.load_presentation(subject, cx);
            self.load_page_art(title, app, cx);
            if let Some(app_id) = app {
                self.load_owners(app_id, cx);
                self.load_news(app_id, cx);
            }
        }
    }

    /// The catalogue game whose page a route shows: in the diary, among the wishes, or in the
    /// library once the game of an account joined the catalogue.
    fn page_game(&self, route: Route) -> Option<i64> {
        match route {
            Route::Game(id) | Route::Wished(id) => Some(id),
            Route::Owned(owned) => match owned::resolve(owned, self)? {
                Resolved::Game(id) => Some(id),
                Resolved::Account(_) => None,
            },
            _ => None,
        }
    }

    /// What the page of a game shows besides the catalogue. Each is read once.
    fn load_game_page(&mut self, id: i64, cx: &mut Context<Self>) {
        self.look_up_time_to_beat(id, false, cx);
        self.load_achievements(Subject::Game(id), false, cx);
        self.load_presentation(Subject::Game(id), cx);
        let app = self.steam_app_of(id);
        if let Some(title) = self.game(id).map(|game| game.data.title.clone()) {
            self.load_page_art(title, app, cx);
        }
        if let Some(app_id) = app {
            self.load_owners(app_id, cx);
            self.load_news(app_id, cx);
        }
    }

    /// Looks for the logo and the banner of a game. Once per run, unless it failed.
    fn load_page_art(&mut self, title: String, app: Option<i64>, cx: &mut Context<Self>) {
        let key = (title, app);
        if let Some(Loaded::Pending | Loaded::Ready(_)) = self.page_art.get(&key) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.page_art.insert(key.clone(), Loaded::Pending);
        cx.notify();
        let title = key.0.clone();
        let request = api.spawn(move |api| api.page_art(title, app));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(art) => Loaded::Ready(art),
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                this.page_art.insert(key, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads what the developer of a Steam game announced, unless it was read a moment ago.
    fn load_news(&mut self, app_id: i64, cx: &mut Context<Self>) {
        let is_fresh = |(since, news): &(Instant, Loaded<_>)| match news {
            Loaded::Pending => true,
            Loaded::Ready(_) => since.elapsed() < NEWS_LIFETIME,
            Loaded::Failed(_) => false,
        };
        if self.news.get(&app_id).is_some_and(is_fresh) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        // What was shown stays until the new answer arrives.
        let shown = match self.news.remove(&app_id) {
            Some((_, news @ Loaded::Ready(_))) => news,
            _ => Loaded::Pending,
        };
        self.news.insert(app_id, (Instant::now(), shown));
        cx.notify();
        let request = api.spawn(move |api| api.steam_news(app_id));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let news = match result {
                    Ok(news) => Loaded::Ready(news),
                    Err(_) if matches!(this.news.get(&app_id), Some((_, Loaded::Ready(_)))) => {
                        return;
                    }
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                this.news.insert(app_id, (Instant::now(), news));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The game whose page is open.
    pub fn page_subject(&self) -> Option<Subject> {
        if let Some(id) = self.page_game(self.route) {
            return Some(Subject::Game(id));
        }
        let Route::Owned(owned) = self.route else {
            return None;
        };
        match owned::resolve(owned, self)? {
            Resolved::Account(game) => {
                Some(Subject::Account(game.platform, game.external_id.clone()))
            }
            Resolved::Game(id) => Some(Subject::Game(id)),
        }
    }

    /// The logo on the page open now: the one the user chose, or the one found for the game.
    pub fn page_logo(&self) -> Option<String> {
        let (title, app, chosen) = match self.page_subject()? {
            Subject::Game(id) => {
                let data = &self.game(id)?.data;
                (&data.title, self.steam_app_of(id), &data.logo_url)
            }
            Subject::Account(platform, external_id) => {
                let game = (self.library.platform_games.iter())
                    .find(|game| game.platform == platform && game.external_id == external_id)?;
                let app = (platform == Platform::Steam)
                    .then(|| external_id.parse().ok())
                    .flatten();
                (&game.name, app, &game.artwork.logo_url)
            }
            Subject::Store(..) => return None,
        };
        (chosen.clone()).or_else(|| self.art_found(title, app).logo_url)
    }

    /// What was found for a game the user chose nothing for, as far as it has been looked for.
    pub fn art_found(&self, title: &str, app: Option<i64>) -> PageArt {
        match self.page_art.get(&(title.to_owned(), app)) {
            Some(Loaded::Ready(art)) => art.clone(),
            _ => PageArt::default(),
        }
    }

    /// Lets the user place the logo on the page open now.
    pub fn place_logo(place: LogoPlace, cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            state.placing_logo = state.page_subject().map(|subject| (subject, place));
            cx.notify();
        });
    }

    pub fn stop_placing_logo(cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            state.placing_logo = None;
            cx.notify();
        });
    }

    /// Reads what the Steam friends played lately. Asked at every reload, for what the user owns
    /// may have changed; the backend keeps what the friends played for an hour.
    fn load_trending(&mut self, cx: &mut Context<Self>) {
        if !self.integrations.steam || self.trending == Some(Loaded::Pending) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        // What was shown stays until the new answer arrives.
        if !matches!(self.trending, Some(Loaded::Ready(_))) {
            self.trending = Some(Loaded::Pending);
        }
        let request = api.spawn(Api::friends_trending);
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                this.trending = Some(match result {
                    Ok(games) => Loaded::Ready(games),
                    Err(error) => Loaded::Failed(error.to_string().into()),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads the shelves of a store, unless they were read a moment ago. `again` asks anyway, when
    /// what the user owns may have changed or the last try failed.
    pub fn load_shelves(&mut self, store: Store, again: bool, cx: &mut Context<Self>) {
        let is_fresh = |(since, shelves): &(Instant, Loaded<_>)| match shelves {
            Loaded::Pending => true,
            Loaded::Ready(_) => !again && since.elapsed() < SHELVES_LIFETIME,
            Loaded::Failed(_) => false,
        };
        if self.shelves.get(&store).is_some_and(is_fresh) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        // What was shown stays until the new answer arrives.
        let shown = match self.shelves.remove(&store) {
            Some((_, shelves @ Loaded::Ready(_))) => shelves,
            _ => Loaded::Pending,
        };
        self.shelves.insert(store, (Instant::now(), shown));
        cx.notify();
        let request = api.spawn(move |api| api.store_shelves(store));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let shelves = match result {
                    Ok(shelves) => Loaded::Ready(shelves),
                    // A page a little old says more than an error.
                    Err(_) if matches!(this.shelves.get(&store), Some((_, Loaded::Ready(_)))) => {
                        return;
                    }
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                this.shelves.insert(store, (Instant::now(), shelves));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The Steam app of a catalogue game: its own, or that of a Steam game linked to it.
    pub fn steam_app_of(&self, game_id: i64) -> Option<i64> {
        self.game(game_id)?.data.steam_app_id.or_else(|| {
            self.platform_games_of(game_id)
                .filter(|game| game.platform == Platform::Steam)
                .find_map(|game| game.external_id.parse().ok())
        })
    }

    /// Reads which Steam friends own an app. Once per run unless it failed, and only with Steam
    /// connected.
    pub fn load_owners(&mut self, app_id: i64, cx: &mut Context<Self>) {
        if !self.integrations.steam
            || matches!(
                self.owners.get(&app_id),
                Some(Loaded::Pending | Loaded::Ready(_))
            )
        {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.owners.insert(app_id, Loaded::Pending);
        cx.notify();
        let request = api.spawn(move |api| api.friends_owning(app_id));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(found) => Loaded::Ready(found),
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                this.owners.insert(app_id, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn open_settings(tab: SettingsTab, cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            state.settings_tab = tab;
            cx.notify();
        });
        Self::navigate(Route::Settings, cx);
    }

    /// Reads the achievements of a game from its accounts. Once per run unless `again`,
    /// and only for a game linked to an account that has them.
    pub fn load_achievements(&mut self, subject: Subject, again: bool, cx: &mut Context<Self>) {
        // An account no longer connected would only answer that it is not.
        let is_read = |platform| match platform {
            Platform::Steam => self.integrations.steam,
            Platform::Playstation => self.integrations.playstation,
            Platform::Vndb | Platform::Jast => false,
        };
        let has_source = match &subject {
            Subject::Game(id) => self
                .platform_games_of(*id)
                .any(|game| game.list != AccountList::Wishlist && is_read(game.platform)),
            Subject::Account(platform, _) => is_read(*platform),
            Subject::Store(..) => false,
        };
        let known = self.achievements.get(&subject);
        if !has_source
            || matches!(known, Some(Achievements::Pending))
            || (!again && known.is_some())
        {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.achievements
            .insert(subject.clone(), Achievements::Pending);
        cx.notify();
        let asked = subject.clone();
        let request = api.spawn(move |api| api.achievements(asked));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(report) => Achievements::Ready(report),
                    Err(error) => Achievements::Failed(error.to_string().into()),
                };
                this.achievements.insert(subject, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads the screenshots and the description of a game. Once per run, unless it failed.
    pub fn load_presentation(&mut self, subject: Subject, cx: &mut Context<Self>) {
        if let Some(Presentation::Pending | Presentation::Ready(_)) =
            self.presentations.get(&subject)
        {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.presentations
            .insert(subject.clone(), Presentation::Pending);
        cx.notify();
        let asked = subject.clone();
        let request = api.spawn(move |api| api.showcase(asked));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(showcase) => Presentation::Ready(showcase),
                    Err(error) => Presentation::Failed(error.to_string().into()),
                };
                this.presentations.insert(subject, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Forgets the presentations of games that now point to another page of a store.
    fn forget_old_presentations(&mut self, before: &Library, cx: &mut Context<Self>) {
        let pages = |library: &Library, id: i64| {
            let game = library.games.iter().find(|game| game.id == id)?;
            let data = &game.data;
            Some((data.steam_app_id, data.igdb_id, data.vndb_id.clone()))
        };
        let library = &self.library;
        self.presentations.retain(|subject, _| match subject {
            Subject::Game(id) => pages(before, *id) == pages(library, *id),
            Subject::Account(..) | Subject::Store(..) => true,
        });
        // A game of an account the user just added to the diary has its page now.
        if let Some(id) = self.page_game(self.route) {
            self.load_game_page(id, cx);
        }
    }

    /// Looks for a translation of a text made before, which costs nothing.
    pub fn look_up_translation(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        if self.integrations.deepl && !self.translations.contains_key(text) {
            self.request_translation(text.to_owned(), true, cx);
        }
    }

    /// Puts a text into Portuguese, through the translator only if it never was.
    pub fn translate(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim().to_owned();
        if !matches!(
            self.translations.get(&text),
            Some(Translated::Ready(_) | Translated::Pending)
        ) {
            self.request_translation(text, false, cx);
        }
    }

    fn request_translation(&mut self, text: String, cached_only: bool, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else { return };
        let entry = if cached_only {
            Translated::Checking
        } else {
            Translated::Pending
        };
        self.translations.insert(text.clone(), entry);
        cx.notify();
        let request = TranslationRequest {
            text: text.clone(),
            cached_only,
        };
        let request = api.spawn(move |api| api.translate(request));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(Some(found)) => Translated::Ready(found.text),
                    Ok(None) => Translated::Untranslated,
                    // Only a look in the cache failed: the user can still ask.
                    Err(_) if cached_only => Translated::Untranslated,
                    Err(error) => Translated::Failed(error.to_string().into()),
                };
                this.translations.insert(text, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks the server for the time to beat of a game. Unless `again`, only once per run and
    /// only for a game without one, so that opening a page does not cost a lookup every time.
    pub fn look_up_time_to_beat(&mut self, id: i64, again: bool, cx: &mut Context<Self>) {
        let asked = self.time_lookups.get(&id);
        let known = self
            .game(id)
            .is_some_and(|game| game.time_to_beat.is_some());
        if asked == Some(&Lookup::Pending) || (!again && (asked.is_some() || known)) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.time_lookups.insert(id, Lookup::Pending);
        cx.notify();
        let request = api.spawn(move |api| async move { api.find_time_to_beat(id).await });
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let outcome = match result {
                    Ok(found) => {
                        if let Some(game) = this.library.games.iter_mut().find(|g| g.id == id) {
                            game.time_to_beat = found.time_to_beat;
                        }
                        Lookup::Done
                    }
                    Err(error) => Lookup::Failed(error.to_string().into()),
                };
                this.time_lookups.insert(id, outcome);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn api(&self) -> Option<Api> {
        self.api.clone()
    }

    /// The server has the credentials to sync this account.
    pub fn is_configured(&self, platform: Platform) -> bool {
        match platform {
            Platform::Steam => self.integrations.steam,
            Platform::Playstation => self.integrations.playstation,
            Platform::Vndb => self.integrations.vndb,
            Platform::Jast => self.integrations.jast,
        }
    }

    /// Opens the database file, creating it the first time, then reads it. The accounts sync
    /// from then on, for as long as the app runs.
    pub fn open_catalogue(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Loading;
        cx.notify();
        let opening = runtime().spawn(async {
            let path = config::database_path()?;
            if let Some(dir) = path.parent() {
                tokio::fs::create_dir_all(dir).await?;
            }
            Backend::open(&path, &config::load_providers()).await
        });
        cx.spawn(async move |this, cx| {
            let opened = opening
                .await
                .map_err(anyhow::Error::from)
                .and_then(|opened| opened);
            this.update(cx, |this, cx| match opened {
                Ok(backend) => {
                    let api = Api::new(backend.clone());
                    runtime().spawn(backend.run_syncs());
                    runtime().spawn(backup::run_daily(api.clone()));
                    this.api = Some(api);
                    this.friends = Friends::Pending;
                    this.reload(cx);
                }
                Err(error) => {
                    this.phase = Phase::Failed(
                        format!("Não foi possível abrir o catálogo: {error:#}").into(),
                    );
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Takes the keys and accounts the user saved, and reads again what depends on them.
    pub fn reconfigure(
        &mut self,
        settings: &ProviderSettings,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let Some(api) = self.api.clone() else {
            // Read when the catalogue opens.
            return Ok(());
        };
        api.backend().reconfigure(settings)?;
        self.friends = Friends::Pending;
        self.profiles.clear();
        self.trending = None;
        // The currency of Steam is one of the settings.
        self.shelves.clear();
        self.reload(cx);
        Ok(())
    }

    /// Fetches the library again. The current one stays on screen meanwhile.
    /// Applies changes the server confirmed, without reading the library again.
    pub fn apply(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) {
        let before = self.library.clone();
        for edit in edits {
            if let Edit::Game(game) = &edit
                && let Some(app_id) = game.data.steam_app_id
            {
                self.load_price(app_id, cx);
            }
            edit::apply(&mut self.library, edit);
        }
        self.index = Index::of(&self.library);
        self.revision += 1;
        self.forget_old_presentations(&before, cx);
        self.review_downloads(cx);
        cx.notify();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.fetch(cx).detach();
    }

    /// [`Self::reload`] for a caller that wants to know how it went.
    pub fn fetch(&mut self, cx: &mut Context<Self>) -> Task<ApiResult<()>> {
        let Some(api) = self.api.clone() else {
            return Task::ready(Ok(()));
        };
        let library = api.spawn(Api::library);
        let integrations = api.spawn(Api::integrations);
        cx.spawn(async move |this, cx| {
            let library = flatten(library.await);
            let integrations = flatten(integrations.await);
            let outcome = library.as_ref().map(|_| ()).map_err(ApiError::clone);
            this.update(cx, |this, cx| {
                // First: what is read next depends on which accounts are connected.
                if let Ok(integrations) = integrations
                    && this.integrations != integrations
                {
                    this.integrations = integrations;
                    // A source connected now may have the logo none of the others had.
                    this.page_art.clear();
                }
                match library {
                    Ok(library) => {
                        this.index = Index::of(&library);
                        let before = std::mem::replace(&mut this.library, library);
                        this.revision += 1;
                        this.forget_old_presentations(&before, cx);
                        this.phase = Phase::Ready;
                        // The library waited for its games to know which to open on.
                        if this.route == Route::Home {
                            this.show(Route::Home, cx);
                        }
                        this.play_pending(cx);
                        this.review_downloads(cx);
                        this.load_prices(cx);
                        this.load_profiles(cx);
                        this.load_friends(cx).detach();
                        this.load_trending(cx);
                        // The user may have since bought what a store shows.
                        let opened: Vec<Store> = this.shelves.keys().copied().collect();
                        for store in opened {
                            this.load_shelves(store, true, cx);
                        }
                        // The app may be at a store before the catalogue is open.
                        if let Route::Shop(store) = this.route {
                            this.load_shelves(store, false, cx);
                        }
                    }
                    Err(error) => this.phase = Phase::Failed(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
            outcome
        })
    }

    /// A bonus: without it the sidebar just has no avatars.
    fn load_profiles(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else { return };
        let request = api.spawn(|api| api.account_profiles());
        cx.spawn(async move |this, cx| {
            let Ok(profiles) = flatten(request.await) else {
                return;
            };
            this.update(cx, |this, cx| {
                this.profiles = profiles;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Keeps the friends up to date for as long as the app runs.
    /// Reads what Steam has installed now and then. Reading takes a few small files, and Steam
    /// tells nobody when it installs a game.
    fn watch_installed(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(installed) = runtime().spawn_blocking(launcher::scan).await else {
                    return;
                };
                let updated = this.update(cx, |this, cx| {
                    this.installed_read = true;
                    this.play_pending(cx);
                    if this.installed != installed {
                        this.installed = installed;
                        this.revision += 1;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return;
                }
                cx.background_executor().timer(INSTALLED_INTERVAL).await;
            }
        })
        .detach();
    }

    fn watch_sessions(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut looked: Option<Instant> = None;
            loop {
                // Asked again at each tick, so that a click on "Jogar" is followed at once.
                let Ok(watch) = this.update(cx, |this, _| {
                    let is_due = looked.is_none_or(|at| at.elapsed() >= this.playing.pause());
                    (is_due && this.knows_games()).then(|| this.watched())
                }) else {
                    return;
                };
                if let Some(watch) = watch {
                    let Ok(found) = runtime()
                        .spawn_blocking(move || sessions::running(&watch))
                        .await
                    else {
                        return;
                    };
                    if this.update(cx, |this, cx| this.saw(found, cx)).is_err() {
                        return;
                    }
                    looked = Some(Instant::now());
                }
                cx.background_executor().timer(SESSIONS_TICK).await;
            }
        })
        .detach();
    }

    /// The catalogue and what Steam has installed were both read. Until then every game would look
    /// closed, and the sessions kept from before the app opened would end.
    fn knows_games(&self) -> bool {
        self.phase == Phase::Ready && self.installed_read
    }

    /// Where the processes of the games this computer can start come from.
    pub fn watched(&self) -> Watch {
        // What the journal has running may have been open before the app was.
        let ongoing = self.journal.running.keys().map(|id| Played::Game(*id));
        let mut watch = Watch {
            launched: self.launched.clone(),
            open: self.playing.open().chain(ongoing).collect(),
            ..Watch::default()
        };
        // Two games may know the same Steam app: it is of the one open, or of the first.
        let mut catalogued: BTreeMap<i64, (Played, PathBuf)> = BTreeMap::new();
        for game in &self.library.games {
            let played = Played::Game(game.id);
            match self.launch_path(game.id) {
                Some(path) if launcher::is_program(path) && !launcher::is_shortcut(path) => {
                    watch.program(played, path);
                    // Ours, so every process in it is the game, wherever the user keeps it.
                    if let Some(dir) = self.downloads.folder_with(path) {
                        watch.dirs.push((played, dir.clone()));
                    }
                }
                Some(path) if launcher::is_shortcut(path) => {
                    watch.shortcuts.push((played, path.clone()));
                }
                // The file of an emulator: only what Uroboros starts for it.
                Some(_) => {}
                None => {
                    if let Some(installed) = self.installed_of(game.id) {
                        let owner = || (played, installed.dir.clone());
                        let known = catalogued.entry(installed.app_id).or_insert_with(owner);
                        if watch.open.contains(&played) && !watch.open.contains(&known.0) {
                            *known = owner();
                        }
                    }
                }
            }
        }
        // Out of the catalogue there is no session to measure, but there is a button to follow.
        let apps = (self.installed.values()).filter(|app| !catalogued.contains_key(&app.app_id));
        (watch.dirs).extend(apps.map(|app| (Played::App(app.app_id), app.dir.clone())));
        watch.dirs.extend(catalogued.into_values());
        for (item, program) in self.downloads.programs() {
            let played = self.played_download(item);
            if matches!(played, Played::Download(_)) {
                watch.program(played, program);
                watch.dirs.push((played, item.dir.clone()));
            }
        }
        watch
    }

    fn saw(&mut self, found: Found, cx: &mut Context<Self>) {
        self.launched = found.launched;
        let running: HashSet<Played> = found.processes.iter().map(|(game, _)| *game).collect();
        if self.playing.saw(&running, Instant::now()) {
            cx.notify();
        }
        // Gone, or it never opened.
        if (self.aside_for).is_some_and(|game| self.stage_of(game) == playing::Stage::Idle) {
            self.aside_for = None;
            return_to_screen(cx);
        }
        let games = running.iter().filter_map(|game| match game {
            Played::Game(id) => Some(*id),
            Played::App(_) | Played::Download(_) => None,
        });
        let before = self.journal.clone();
        let started = self.journal.saw(&games.collect(), Utc::now());
        self.journal.launched = (self.launched.iter())
            .filter_map(|(game, launched)| match game {
                Played::Game(id) => Some((*id, *launched)),
                Played::App(_) | Played::Download(_) => None,
            })
            .collect();
        let same_games = before.running.keys().eq(self.journal.running.keys());
        let is_news = !same_games
            || before.unsent != self.journal.unsent
            || before.launched != self.journal.launched;
        // Every look moves the end of what runs, which is not worth a write and a redraw each time.
        if !is_news && (self.journal == before || self.journal_kept.elapsed() < sessions::KEEP) {
            return;
        }
        self.journal_kept = Instant::now();
        // The sidebar counts the time of what runs.
        cx.notify();
        let journal = self.journal.clone();
        runtime().spawn_blocking(move || {
            if let Err(error) = journal.save() {
                eprintln!("cannot keep the play sessions: {error:#}");
            }
        });
        self.send_sessions(cx);
        // Not while this state is being updated: the toast reads it.
        cx.defer(move |cx| {
            for game_id in started {
                in_main_window(cx, |window, cx| offer_playing(game_id, window, cx));
            }
        });
    }

    /// Sends the sessions that ended. What fails is kept for the next look.
    fn send_sessions(&mut self, cx: &mut Context<Self>) {
        if self.sending_sessions || self.journal.unsent.is_empty() || self.phase != Phase::Ready {
            return;
        }
        let Some(api) = self.api.clone() else {
            return;
        };
        self.sending_sessions = true;
        let sessions = self.journal.unsent.clone();
        let request = api.spawn(|api| async move {
            let mut answers = Vec::new();
            for session in sessions {
                let answer = api.record_session(session.clone()).await;
                answers.push((session, answer));
            }
            Ok(answers)
        });
        cx.spawn(async move |this, cx| {
            let answers = flatten(request.await).unwrap_or_default();
            this.update(cx, |this, cx| {
                this.sending_sessions = false;
                let mut edits = Vec::new();
                for (session, answer) in answers {
                    match answer {
                        Ok(recorded) => edits.push(Edit::Session(recorded)),
                        // The game left the catalogue: nowhere to keep it.
                        Err(ApiError::NotFound) if this.game(session.game_id).is_none() => {}
                        // Refused as it is, it would be refused again.
                        Err(ApiError::Rejected(_)) => {}
                        Err(_) => continue,
                    }
                    this.journal.unsent.retain(|unsent| *unsent != session);
                }
                let journal = this.journal.clone();
                runtime().spawn_blocking(move || journal.save().ok());
                this.apply(edits, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Starts a game as soon as the app knows how, which takes a moment right after it opens.
    pub fn play_when_ready(&mut self, game_id: i64, cx: &mut Context<Self>) {
        self.pending_play = Some(game_id);
        self.play_pending(cx);
    }

    fn play_pending(&mut self, cx: &mut Context<Self>) {
        if !self.knows_games() {
            return;
        }
        if let Some(game_id) = self.pending_play.take() {
            cx.defer(move |cx| in_main_window(cx, |window, cx| play(game_id, window, cx)));
        }
    }

    /// Remembers a process Uroboros started for a game.
    pub fn launched(&mut self, game: Played, pid: u32) {
        let launched = Launched {
            pid,
            started_at: None,
            is_restored: false,
        };
        self.launched.push((game, launched));
    }

    fn watch_friends(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FRIENDS_INTERVAL).await;
                let Ok(request) = this.update(cx, |this, cx| this.load_friends(cx)) else {
                    return;
                };
                request.await;
            }
        })
        .detach();
    }

    fn load_friends(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let Some(api) = self.api.clone() else {
            return Task::ready(());
        };
        let request = api.spawn(|api| api.friends());
        cx.spawn(async move |this, cx| {
            let friends = match flatten(request.await) {
                Ok(accounts) => Friends::Ready(accounts),
                Err(error) => Friends::Failed(error),
            };
            this.update(cx, |this, cx| {
                // Every change draws the whole window again.
                if this.friends != friends {
                    this.friends = friends;
                    cx.notify();
                }
            })
            .ok();
        })
    }

    /// Asks for the Steam prices of the catalogue, then of the Steam wishlist. Prices are a bonus, so
    /// a failure leaves the ones already known and says nothing.
    fn load_prices(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else { return };
        let catalogue: Vec<i64> = self
            .library
            .games
            .iter()
            .filter_map(|game| game.data.steam_app_id)
            .collect();
        let wished: Vec<i64> = self
            .library
            .platform_games
            .iter()
            .filter(|game| game.platform == Platform::Steam && game.list == AccountList::Wishlist)
            .filter_map(|game| game.external_id.parse().ok())
            .filter(|id| !catalogue.contains(id))
            // As many as the server takes at once.
            .take(2000)
            .collect();
        self.prices_pending = !catalogue.is_empty();
        cx.spawn(async move |this, cx| {
            // Apart, so that a long wishlist the store refuses to price does not cost the rest.
            for app_ids in [catalogue, wished] {
                if app_ids.is_empty() {
                    continue;
                }
                let asked = app_ids.clone();
                let request = api.spawn(move |api| api.steam_prices(app_ids));
                let result = flatten(request.await);
                let shown = this.update(cx, |this, cx| {
                    this.prices_pending = false;
                    if let Ok(found) = result {
                        // The answer leaves out what the store no longer sells.
                        this.prices.retain(|id, _| !asked.contains(id));
                        let found = found.into_iter();
                        this.prices
                            .extend(found.map(|price| (price.steam_app_id, price)));
                        this.revision += 1;
                    }
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Asks for the price of a Steam game outside the catalogue and the wishlist, such as one the
    /// friends are playing. A failure only leaves it without a price.
    pub fn load_price(&mut self, app_id: i64, cx: &mut Context<Self>) {
        if self.prices.contains_key(&app_id) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        let request = api.spawn(move |api| api.steam_prices(vec![app_id]));
        cx.spawn(async move |this, cx| {
            let Ok(found) = flatten(request.await) else {
                return;
            };
            this.update(cx, |this, cx| {
                this.prices
                    .extend(found.into_iter().map(|price| (price.steam_app_id, price)));
                this.revision += 1;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn price_of(&self, game: &Game) -> Option<&StorePrice> {
        self.prices.get(&game.data.steam_app_id?)
    }

    /// A game being sold for less than usual.
    pub fn on_sale(&self, game: &Game) -> Option<&StorePrice> {
        self.price_of(game)
            .filter(|price| price.discount_percent > 0)
    }

    /// Percent off right now.
    pub fn discount(&self, game: &Game) -> Option<u8> {
        self.on_sale(game).map(|price| price.discount_percent)
    }

    /// Looks up metadata for every game without a cover.
    pub fn match_missing_covers(&mut self, cx: &mut Context<Self>) {
        if self.matching.is_some() {
            return;
        }
        let ids: Vec<i64> = self
            .library
            .games
            .iter()
            .filter(|game| game.data.cover_url.is_none())
            .map(|game| game.id)
            .collect();
        self.match_games(ids, cx);
    }

    /// Looks up metadata for some games, after those already waiting for it: one at a time, to stay
    /// within the rate limits of the providers.
    pub fn match_games(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone().filter(|_| !ids.is_empty()) else {
            return;
        };
        let is_running = self.matching.is_some();
        self.matching.get_or_insert_default().total += ids.len();
        self.to_match.extend(ids);
        cx.notify();
        if is_running {
            return;
        }
        cx.spawn(async move |this, cx| {
            while let Ok(Some(id)) = this.update(cx, |this, _| this.to_match.pop_front()) {
                let request = api.spawn(move |api| async move { api.match_game(id).await });
                let found = flatten(request.await).ok().and_then(|report| report.game);
                let keep_going = this
                    .update(cx, |this, cx| {
                        let Some(progress) = this.matching.as_mut() else {
                            return false;
                        };
                        progress.done += 1;
                        if let Some(found) = found {
                            progress.matched += 1;
                            // Not one removed in the meantime.
                            if let Some(game) = this.library.games.iter_mut().find(|g| g.id == id) {
                                *game = found;
                                this.revision += 1;
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    return;
                }
            }
            this.update(cx, |this, cx| {
                this.matching = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn stop_matching(&mut self, cx: &mut Context<Self>) {
        self.to_match.clear();
        self.matching = None;
        cx.notify();
    }

    pub fn game(&self, id: i64) -> Option<&Game> {
        self.index.game(&self.library, id)
    }

    pub fn finished_of(&self, game_id: i64) -> impl Iterator<Item = &FinishedEntry> {
        self.index.finished_of(&self.library, game_id)
    }

    /// The copy of a catalogue game Steam has on this computer.
    pub fn installed_of(&self, game_id: i64) -> Option<&Installed> {
        self.installed.get(&self.steam_app_of(game_id)?)
    }

    /// What a game is on this computer: the file that opens it, or the folder Steam has it in.
    pub fn place_of(&self, game_id: i64) -> Option<PathBuf> {
        let steam = || self.installed_of(game_id).map(|installed| &installed.dir);
        self.launch_path(game_id).or_else(steam).cloned()
    }

    /// The program, shortcut or file the user chose to open a game with.
    pub fn launch_path(&self, game_id: i64) -> Option<&PathBuf> {
        self.config.launches.get(&game_id)?.path.as_ref()
    }

    /// Keeps how this computer opens a game, in the config file.
    pub fn set_launch(
        &mut self,
        game_id: i64,
        launch: Launch,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        match launch.is_empty() {
            true => self.config.launches.remove(&game_id),
            false => self.config.launches.insert(game_id, launch),
        };
        // What can be played here changed.
        self.revision += 1;
        cx.notify();
        self.config.save()
    }

    pub fn is_tab_on(&self, tab: Tab) -> bool {
        !self.config.tabs_off.contains(&tab)
    }

    /// Turns a tab on or off, and leaves it if it was open.
    pub fn set_tab_on(&mut self, tab: Tab, on: bool, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.config.tabs_off.retain(|other| *other != tab);
        if !on {
            self.config.tabs_off.push(tab);
        }
        if self.route.tab() == Some(tab) {
            self.show(self.route, cx);
        }
        cx.notify();
        self.config.save()
    }

    pub fn is_hidden_from_library(&self, owned: Owned) -> bool {
        self.config.hidden_from_library.contains(&owned)
    }

    /// Takes a game out of the library list, or puts it back, in the config file. Nothing else
    /// changes: it still starts, its sessions are still measured, and its accounts keep it.
    pub fn set_hidden_from_library(
        &mut self,
        owned: Owned,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let list = &mut self.config.hidden_from_library;
        list.retain(|other| *other != owned);
        if hidden {
            list.push(owned);
        }
        self.revision += 1;
        cx.notify();
        self.config.save()
    }

    /// Puts back in the library list every game taken out of it.
    pub fn show_all_in_library(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.config.hidden_from_library.clear();
        self.revision += 1;
        cx.notify();
        self.config.save()
    }

    /// [`Self::set_launch`] for many games, written once.
    pub fn set_launches(
        &mut self,
        launches: Vec<(i64, Launch)>,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.config.launches.extend(launches);
        self.revision += 1;
        cx.notify();
        self.config.save()
    }

    /// How this computer starts a game: what the user set for it first, then Steam.
    pub fn start_of(&self, game_id: i64) -> Option<Start> {
        let Some(path) = self.launch_path(game_id) else {
            return self.installed_of(game_id).cloned().map(Start::Steam);
        };
        if launcher::is_program(path) {
            return Some(Start::Program(path.clone()));
        }
        let emulator = self.emulator_of(game_id)?.clone();
        Some(Start::Emulated {
            emulator,
            file: path.clone(),
        })
    }

    /// When the game was last played on this computer, by Steam or by the sessions.
    pub fn last_played(&self, game_id: i64) -> Option<DateTime<Utc>> {
        let steam = self.installed_of(game_id).and_then(|game| game.last_played);
        let session = (self.sessions_of(game_id))
            .map(|session| session.data.ended_at)
            .max();
        let now = self
            .journal
            .running
            .get(&game_id)
            .map(|running| running.last_seen);
        steam.max(session).max(now)
    }

    pub fn sessions_of(&self, game_id: i64) -> impl Iterator<Item = &PlaySession> {
        self.index.sessions_of(&self.library, game_id)
    }

    /// The minutes the user played a game, wherever they are counted. Steam also counts the sessions
    /// measured here, so adding the two would count them twice.
    pub fn minutes_played(&self, game_id: i64) -> i64 {
        let here: i64 = (self.sessions_of(game_id))
            .map(|session| session.data.minutes())
            .sum();
        let on_accounts: i64 = (self.platform_games_of(game_id))
            .map(|game| game.playtime_minutes)
            .sum();
        here.max(on_accounts)
    }

    /// [`Self::start_of`] without building the answer, for filters that ask it of every game.
    pub fn can_play(&self, game_id: i64) -> bool {
        match self.launch_path(game_id) {
            Some(path) => launcher::is_program(path) || self.emulator_of(game_id).is_some(),
            None => self.installed_of(game_id).is_some(),
        }
    }

    /// The emulator set for a system.
    pub fn emulator_for(&self, system: &str) -> Option<&Emulator> {
        (self.config.emulators.iter())
            .find(|(code, _)| code.eq_ignore_ascii_case(system.trim()))
            .map(|(_, emulator)| emulator)
    }

    /// The emulator set for the system the game is played on.
    pub fn emulator_of(&self, game_id: i64) -> Option<&Emulator> {
        self.emulator_for(self.game(game_id)?.data.platform.as_deref()?)
    }

    /// Steam would install `app_id`: the account owns it, or the Steam family lends it.
    pub fn can_install(&self, app_id: i64) -> bool {
        self.index.has_steam_app(app_id)
    }

    pub fn platform_games_of(&self, game_id: i64) -> impl Iterator<Item = &PlatformGame> {
        self.index.accounts_of(&self.library, game_id)
    }

    pub fn with_status(&self, status: GameStatus) -> impl Iterator<Item = &Game> {
        self.library
            .games
            .iter()
            .filter(move |game| game.data.status == Some(status))
    }

    /// Systems already used in the catalogue, most used first.
    pub fn known_systems(&self) -> Vec<SharedString> {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let systems = self
            .library
            .finished
            .iter()
            .filter_map(|entry| entry.data.platform.as_deref())
            .chain(
                self.library
                    .games
                    .iter()
                    .filter_map(|game| game.data.platform.as_deref()),
            );
        for system in systems {
            *counts.entry(system).or_default() += 1;
        }
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        counts
            .into_iter()
            .map(|(system, _)| system.to_owned().into())
            .collect()
    }
}

/// Sends a request, then runs `done` in the window. Failures become a notification.
pub fn submit<T, F>(
    window: &mut Window,
    cx: &mut App,
    request: impl FnOnce(Api) -> F,
    done: impl FnOnce(ApiResult<T>, &mut Window, &mut App) + 'static,
) where
    T: Send + 'static,
    F: Future<Output = ApiResult<T>> + Send + 'static,
{
    let Some(api) = AppState::get(cx).api() else {
        notify_error("O catálogo ainda não abriu.", window, cx);
        return;
    };
    let request = api.spawn(request);
    window
        .spawn(cx, async move |cx| {
            let result = flatten(request.await);
            cx.update(|window, cx| {
                if let Err(error) = &result {
                    notify_error(error.to_string(), window, cx);
                }
                done(result, window, cx);
            })
            .ok();
        })
        .detach();
}

/// [`submit`] for changes to the library: applies what the server answered to the copy in memory
/// and shows `message` on success.
pub fn change<T, F>(
    window: &mut Window,
    cx: &mut App,
    message: impl Into<SharedString>,
    request: impl FnOnce(Api) -> F,
) where
    T: IntoEdits + Send + 'static,
    F: Future<Output = ApiResult<T>> + Send + 'static,
{
    let message = message.into();
    submit(window, cx, request, move |result, window, cx| {
        if let Ok(changed) = result {
            toast::success(message, window, cx);
            AppState::global(cx).update(cx, |state, cx| state.apply(changed.into_edits(), cx));
        }
    });
}

/// Keeps where the user put the logo of a game. The page shows it as it was being placed until it
/// is saved, so that it does not jump back for a moment.
pub fn save_logo_place(subject: Subject, place: LogoPlace, window: &mut Window, cx: &mut App) {
    // The usual place is no choice.
    let place = (place != LogoPlace::default()).then_some(place);
    let state = AppState::get(cx);
    let finish = |result: ApiResult<Edit>, window: &mut Window, cx: &mut App| {
        if let Ok(edit) = result {
            toast::success("Logotipo ajustado", window, cx);
            AppState::global(cx).update(cx, |state, cx| {
                state.placing_logo = None;
                state.apply(vec![edit], cx);
            });
        }
    };
    match subject {
        Subject::Game(id) => {
            let Some(mut input) = state.game(id).map(|game| game.data.clone()) else {
                return;
            };
            input.logo_place = place;
            submit(
                window,
                cx,
                move |api| async move { api.update_game(id, input).await.map(Edit::Game) },
                finish,
            );
        }
        Subject::Account(platform, external_id) => {
            let game = (state.library.platform_games.iter())
                .find(|game| game.platform == platform && game.external_id == external_id);
            let Some(mut artwork) = game.map(|game| game.artwork.clone()) else {
                return;
            };
            artwork.logo_place = place;
            let request = AccountArtwork {
                platform,
                external_id,
                artwork,
            };
            submit(
                window,
                cx,
                move |api| async move { (api.set_account_artwork(request).await).map(Edit::Account) },
                finish,
            );
        }
        Subject::Store(..) => {}
    }
}

/// Adds an account game to the catalogue, as a new game linked to it.
pub fn add_to_catalogue(request: AddPlatformGame, window: &mut Window, cx: &mut App) {
    change(window, cx, "Catálogo atualizado", move |api| async move {
        let platform = request.platform;
        let external_id = request.external_id.clone();
        let game = api.add_platform_game(request).await?;
        let linked = Edit::Linked {
            platform,
            external_id,
            game_id: game.id,
        };
        Ok(vec![Edit::Game(game), linked])
    });
}

/// Syncs one account, tells how it went and reloads the library. `done` runs either way.
pub fn sync_account(
    platform: Platform,
    window: &mut Window,
    cx: &mut App,
    done: impl FnOnce(&mut App) + 'static,
) {
    submit(
        window,
        cx,
        move |api| api.sync_platform(platform),
        move |result, window, cx| {
            done(cx);
            if let Ok(report) = &result {
                let message = format!(
                    "{}: {}",
                    format::platform(platform),
                    format::count(report.total, "jogo encontrado", "jogos encontrados")
                );
                toast::success(message, window, cx);
                if let Some(error) = &report.wishlist_error {
                    let message = match platform {
                        Platform::Steam => "A lista de desejos da Steam não foi atualizada. Confira se o perfil e os detalhes dos jogos estão públicos.".into(),
                        _ => format!("A wishlist não foi atualizada. {error}"),
                    };
                    toast::warning(message, window, cx);
                }
                if let Some(error) = &report.family_error {
                    let message =
                        format!("Os jogos da Família Steam não foram atualizados. {error}");
                    toast::warning(message, window, cx);
                }
                AppState::global(cx).update(cx, |state, cx| state.reload(cx));
            } else if platform == Platform::Playstation
                && matches!(result, Err(ApiError::Upstream(_)))
            {
                // The server may have just learned that the PlayStation sign-in expired.
                AppState::global(cx).update(cx, |state, cx| state.reload(cx));
            }
        },
    );
}

/// [`sync_account`] for every account the server can sync.
pub fn sync_accounts(window: &mut Window, cx: &mut App) {
    let state = AppState::get(cx);
    let platforms: Vec<_> = Platform::ALL
        .into_iter()
        .filter(|&platform| state.is_configured(platform))
        .collect();
    if platforms.is_empty() {
        notify_error("Nenhuma conta está conectada.", window, cx);
        return;
    }
    for platform in platforms {
        sync_account(platform, window, cx, |_| {});
    }
}

/// Takes a game out of the library list, or puts it back, and says so with a way to undo.
pub fn hide_from_library(
    owned: Owned,
    name: String,
    hidden: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let saved = AppState::global(cx).update(cx, |state, cx| {
        state.set_hidden_from_library(owned, hidden, cx)
    });
    if let Err(error) = saved {
        return toast::error(format!("Não deu para salvar: {error}"), window, cx);
    }
    if !hidden {
        return toast::success(format!("{name} voltou para a biblioteca."), window, cx);
    }
    let message =
        format!("{name} saiu da biblioteca. Ele fica em Configurações > Ocultos da biblioteca.");
    let undo = move |window: &mut Window, cx: &mut App| {
        hide_from_library(owned, name.clone(), false, window, cx);
    };
    toast::success_with_undo(message, undo, window, cx);
}

/// Hides an account game from its account, or brings it back.
pub fn set_hidden(game: &PlatformGame, hidden: bool, window: &mut Window, cx: &mut App) {
    let request = HidePlatformGame {
        platform: game.platform,
        external_id: game.external_id.clone(),
        hidden,
    };
    let game = game.clone();
    let request = move |api: Api| async move { api.hide_platform_game(request).await };
    submit(window, cx, request, move |result, window, cx| {
        let Ok(changed) = result else { return };
        AppState::global(cx).update(cx, |state, cx| state.apply(changed.into_edits(), cx));
        if !hidden {
            return toast::success(format!("{} voltou a aparecer.", game.name), window, cx);
        }
        let message = format!(
            "{} foi ocultado da conta. Ele fica em Configurações > Ocultos das contas.",
            game.name
        );
        // A hidden game leaves the list, so undoing is the quick way to get it back.
        let shown = game.clone();
        let undo = move |window: &mut Window, cx: &mut App| set_hidden(&shown, false, window, cx);
        toast::success_with_undo(message, undo, window, cx);
    });
}

/// Brings back every game hidden from its account, with one message for them all. Should one fail,
/// those shown before it are still shown.
pub fn show_all_hidden(games: Vec<PlatformGame>, window: &mut Window, cx: &mut App) {
    let request = move |api: Api| async move {
        let mut shown = Vec::new();
        for game in games {
            let request = HidePlatformGame {
                platform: game.platform,
                external_id: game.external_id,
                hidden: false,
            };
            match api.hide_platform_game(request).await {
                Ok(game) => shown.push(game),
                Err(error) => return Ok((shown, Some(error.to_string()))),
            }
        }
        Ok((shown, None))
    };
    submit(window, cx, request, move |result, window, cx| {
        let Ok((shown, failed)) = result else { return };
        let count = shown.len();
        AppState::global(cx).update(cx, |state, cx| {
            for game in shown {
                state.apply(game.into_edits(), cx);
            }
        });
        match failed {
            Some(error) => notify_error(error, window, cx),
            None if count == 1 => toast::success("1 jogo voltou a aparecer.", window, cx),
            None => toast::success(format!("{count} jogos voltaram a aparecer."), window, cx),
        }
    });
}

/// Starts a game of the catalogue the way [`AppState::start_of`] says, with what the user set.
pub fn play(game_id: i64, window: &mut Window, cx: &mut App) {
    let state = AppState::get(cx);
    let Some(game) = state.game(game_id) else {
        return;
    };
    let name = game.data.title.clone();
    let launch = (state.config.launches.get(&game_id))
        .cloned()
        .unwrap_or_default();
    let extra = Some(launch.arguments.trim().to_owned()).filter(|extra| !extra.is_empty());
    let Some(start) = state.start_of(game_id) else {
        let problem = match launch.path.is_some() {
            true => format!("Defina em Configurações o emulador que abre {name}."),
            false => format!("{name} não tem como abrir neste computador."),
        };
        return notify_error(problem, window, cx);
    };
    let played = Played::Game(game_id);
    if !playing::opening(played, cx) {
        return;
    }
    let (program, file) = match start {
        Start::Steam(installed) => {
            // Steam first updates it, if it has to.
            cx.open_url(&launcher::play_url(installed.app_id));
            toast::success(format!("Abrindo {name} na Steam"), window, cx);
            return leave_screen(played, &launch, window, cx);
        }
        // Only the shell opens it, and it says nothing back when that fails.
        Start::Program(path) if launcher::is_shortcut(&path) => {
            cx.open_with_system(&path);
            toast::success(format!("Abrindo {name}"), window, cx);
            return leave_screen(played, &launch, window, cx);
        }
        Start::Program(path) => (path, None),
        Start::Emulated { emulator, file } => {
            let Some(supported) = crate::emulators::supported(&emulator.program) else {
                let problem = format!(
                    "O Uroboros não abre jogos em {}. Configure o PCSX2 em Configurações > \
                     Emuladores.",
                    launcher::title_of(&emulator.program)
                );
                playing::failed(played, cx);
                return notify_error(problem, window, cx);
            };
            let opens = (supported.arguments.to_owned(), file, emulator.bios);
            (emulator.program, Some(opens))
        }
    };
    let (folder, as_admin) = (launch.folder.clone(), launch.as_admin);
    let started = runtime().spawn_blocking(move || {
        let own = match file {
            Some((arguments, file, bios)) => {
                let file = launcher::anywhere(&file);
                // An emulator would open with nothing in it, and say nothing.
                if !file.exists() {
                    return Err(launcher::missing(&file));
                }
                // Nor would PCSX2 without a BIOS: it closes at once.
                let program = launcher::anywhere(&program);
                if crate::pcsx2::bios_dir(Some(&program), bios.as_deref()).is_none() {
                    return Err(std::io::Error::other(
                        "a BIOS do PS2 não foi encontrada. Adicione a pasta da BIOS em \
                         Configurações > Emuladores",
                    ));
                }
                Some(launcher::arguments(
                    &arguments,
                    &crate::pcsx2::boot_file(&file),
                ))
            }
            None => None,
        };
        launcher::run(&Run {
            program: launcher::anywhere(&program),
            // An emulator is given only what opens the game, as Hydra Launcher gives it.
            arguments: own.or(extra),
            folder: folder.map(|folder| launcher::anywhere(&folder)),
            as_admin,
        })
    });
    window
        .spawn(cx, async move |cx| {
            let started = started
                .await
                .map_err(std::io::Error::other)
                .and_then(|run| run);
            cx.update(|window, cx| match started {
                Ok(pid) => {
                    // No process to follow: the shell handed the program over to another one.
                    if pid != 0 {
                        AppState::global(cx).update(cx, |state, _| state.launched(played, pid));
                    }
                    toast::success(format!("Abrindo {name}"), window, cx);
                    leave_screen(played, &launch, window, cx);
                }
                Err(error) => {
                    playing::failed(played, cx);
                    let message = format!("Não foi possível abrir {name}: {error}");
                    notify_error(message, window, cx);
                }
            })
            .ok();
        })
        .detach();
}

/// The game takes the screen, when the user asked Uroboros to step aside for it.
fn leave_screen(game: Played, launch: &Launch, window: &mut Window, cx: &mut App) {
    if launch.minimize {
        window.minimize_window();
        AppState::global(cx).update(cx, |state, _| state.aside_for = Some(game));
    }
}

/// Shows the window again once the game it stepped aside for is gone, unless the user already did
/// something else with it.
fn return_to_screen(cx: &mut Context<AppState>) {
    cx.spawn(async move |_, cx| {
        cx.background_executor().timer(RETURN_WAIT).await;
        cx.update(|cx| {
            // Another game may have opened meanwhile.
            if AppState::get(cx).aside_for.is_some() {
                return;
            }
            in_main_window(cx, |window, _| {
                if tray::is_minimized(window) {
                    window.activate_window();
                }
            });
        });
    })
    .detach();
}

/// The games this computer can start, the last played first.
pub fn recent_games(state: &AppState) -> impl Iterator<Item = &Game> {
    let mut games: Vec<_> = (state.library.games.iter())
        .filter(|game| state.can_play(game.id))
        .map(|game| (Reverse(state.last_played(game.id)), game))
        .collect();
    games.sort_by_key(|(last, _)| *last);
    games.into_iter().map(|(_, game)| game)
}

/// Opens the folder `path` is in, with it selected, or the folder it is.
pub fn show_in_folder(path: PathBuf, window: &mut Window, cx: &mut App) {
    let found = runtime().spawn_blocking(move || {
        // The folder of a shortcut is the desktop: the game is where it points to.
        let target = launcher::is_shortcut(&path).then(|| shortcut::target(&path));
        let path = launcher::anywhere(&target.flatten().unwrap_or(path));
        let is_dir = path.is_dir();
        path.exists().then_some((path.clone(), is_dir)).ok_or(path)
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(found) = found.await else { return };
            cx.update(|window, cx| match found {
                Ok((dir, true)) => cx.open_with_system(&dir),
                Ok((file, false)) => cx.reveal_path(&file),
                Err(path) => {
                    let problem = format!("{} não existe mais.", path.display());
                    notify_error(problem, window, cx);
                }
            })
            .ok();
        })
        .detach();
}

/// Asks Steam to remove a game from this computer. Steam asks the user first.
pub fn uninstall_from_steam(app_id: i64, name: &str, window: &mut Window, cx: &mut App) {
    cx.open_url(&launcher::uninstall_url(app_id));
    let message = format!("A Steam vai perguntar se quer desinstalar {name}");
    toast::success(message, window, cx);
}

/// The icon of a game for what starts it out of the app: the last one made for it, or one made now
/// as [`put_on_desktop`] does.
pub fn shortcut_icon(
    game_id: i64,
    cx: &App,
) -> impl Future<Output = Option<PathBuf>> + Send + 'static {
    let state = AppState::get(cx);
    let data = state.game(game_id).map(|game| &game.data);
    let made = (
        game_id,
        data.map(|data| data.title.clone()).unwrap_or_default(),
        data.and_then(|data| data.cover_url.clone()),
        state.steam_app_of(game_id),
    );
    let source = (state.config.launches.get(&game_id)).and_then(|launch| launch.icon.clone());
    let api = state.api();
    async move {
        // One the user chose and a shortcut shows as it is was never written by us.
        if let Some(IconSource::File(path)) = &source
            && launcher::is_icon(path)
        {
            return Some(path.clone());
        }
        let known = runtime().spawn_blocking(move || last_icon(game_id));
        match known.await.ok().flatten() {
            Some(icon) => Some(icon),
            None => make_icon(made, source, api).await,
        }
    }
}

/// The last icon [`make_icon`] wrote for a game.
fn last_icon(game_id: i64) -> Option<PathBuf> {
    let start = format!("{game_id}-");
    (fs::read_dir(config::icon_dir()?).ok()?.flatten())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&start))
        .max_by_key(|entry| entry.metadata().and_then(|data| data.modified()).ok())
        .map(|entry| entry.path())
}

/// Puts on the desktop a shortcut that starts the game through Uroboros, so that its sessions are
/// measured. Its icon is the one the user chose or, without one, the first of SteamGridDB or the
/// cover.
pub fn put_on_desktop(game_id: i64, window: &mut Window, cx: &mut App) {
    let state = AppState::get(cx);
    let Some(game) = state.game(game_id) else {
        return;
    };
    let title = game.data.title.clone();
    let cover = game.data.cover_url.clone();
    let steam_app_id = state.steam_app_of(game_id);
    let api = state.api();
    let source = (state.config.launches.get(&game_id)).and_then(|launch| launch.icon.clone());
    let made = runtime().spawn({
        let title = title.clone();
        async move {
            let made = (game_id, title.clone(), cover, steam_app_id);
            let icon = make_icon(made, source, api).await;
            runtime()
                .spawn_blocking(move || {
                    let desktop = shortcut::desktop().context("cannot find the desktop")?;
                    let program = env::current_exe().context("cannot find the app")?;
                    shortcut::create(&shortcut::Shortcut {
                        path: desktop.join(format!("{}.lnk", shortcut::file_name(&title))),
                        program,
                        arguments: format!("{} {game_id}", instance::PLAY),
                        description: format!("Jogar {title} pelo Uroboros"),
                        icon,
                    })
                })
                .await?
        }
    });
    window
        .spawn(cx, async move |cx| {
            let made = made
                .await
                .map_err(anyhow::Error::from)
                .and_then(|made| made);
            cx.update(|window, cx| match made {
                Ok(()) => {
                    toast::success(format!("Atalho de {title} na área de trabalho"), window, cx)
                }
                Err(error) => notify_error(
                    format!("Não foi possível criar o atalho: {error:#}"),
                    window,
                    cx,
                ),
            })
            .ok();
        })
        .detach();
}

/// The icon file of a game's shortcut. `None` leaves it with the icon of Uroboros.
async fn make_icon(
    (game_id, title, cover, steam_app_id): (i64, String, Option<String>, Option<i64>),
    source: Option<IconSource>,
    api: Option<Api>,
) -> Option<PathBuf> {
    let image = match source {
        // What a shortcut can show as it is.
        Some(IconSource::File(path)) if launcher::is_icon(&path) => return Some(path),
        Some(IconSource::File(path)) => runtime()
            .spawn_blocking(move || image::open(path))
            .await
            .ok()?
            .ok()?,
        Some(IconSource::Url(url)) => images::download(url).await.ok()?,
        None => first_icon(title, cover, steam_app_id, api).await?,
    };
    // Named after what it shows: Windows keeps the icons it read by their path.
    let path = config::icon_dir()?.join(format!("{game_id}-{}.ico", image_tag(&image)));
    let written = path.clone();
    runtime()
        .spawn_blocking(move || shortcut::write_icon(&image, &written))
        .await
        .ok()?
        .ok()?;
    Some(path)
}

/// The first icon SteamGridDB has for the game, or its cover.
async fn first_icon(
    title: String,
    cover: Option<String>,
    steam_app_id: Option<i64>,
    api: Option<Api>,
) -> Option<image::DynamicImage> {
    let icon = match api {
        Some(api) => (api
            .artwork(
                ArtworkSource::Steamgriddb,
                ArtworkKind::Icon,
                None,
                title,
                steam_app_id,
            )
            .await)
            .ok()
            .and_then(|icons| icons.into_iter().next())
            .map(|icon| icon.url),
        None => None,
    };
    if let Some(image) = match icon {
        Some(url) => images::download(url).await.ok(),
        None => None,
    } {
        return Some(image);
    }
    images::download(cover?).await.ok()
}

/// Tells two pictures apart, to name their files.
fn image_tag(image: &image::DynamicImage) -> String {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    image.as_bytes().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// A game started: offers to move it to "Jogando", and to note the day it began.
fn offer_playing(game_id: i64, window: &mut Window, cx: &mut App) {
    let Some(game) = AppState::get(cx).game(game_id) else {
        return;
    };
    let title = &game.data.title;
    let (message, label) = match game.data.status {
        Some(GameStatus::Playing) if game.data.started_on.is_some() => return,
        Some(GameStatus::Playing) => (format!("Você começou {title} hoje?"), "Registrar"),
        Some(status) => (
            format!(
                "{title} está em {}. Mover para Jogando?",
                format::status(status)
            ),
            "Mover",
        ),
        None => (format!("Mover {title} para Jogando?"), "Mover"),
    };
    let mut input = game.data.clone();
    input.status = Some(GameStatus::Playing);
    input.started_on = input.started_on.or(Some(Local::now().date_naive()));
    toast::offer(
        message,
        label,
        move |window, cx| {
            let input = input.clone();
            change(window, cx, "Jogo atualizado", move |api| async move {
                api.update_game(game_id, input).await
            });
        },
        window,
        cx,
    );
}

/// The window of [`crate::shell::Shell`]. The friends have one of their own.
pub struct MainWindow(pub AnyWindowHandle);

impl Global for MainWindow {}

/// Dialogs and toasts are drawn inside the main window.
pub fn in_main_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) {
    if let Some(&MainWindow(handle)) = cx.try_global() {
        handle.update(cx, |_, window, cx| f(window, cx)).ok();
    }
}

/// Asks Steam to install a game. Steam asks where, and shows the download.
pub fn install_on_steam(app_id: i64, name: &str, window: &mut Window, cx: &mut App) {
    cx.open_url(&launcher::install_url(app_id));
    toast::success(format!("A Steam vai instalar {name}"), window, cx);
}

pub fn notify_error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    toast::error(message, window, cx);
}

pub fn flatten<T>(result: Result<ApiResult<T>, tokio::task::JoinError>) -> ApiResult<T> {
    result.unwrap_or_else(|error| Err(ApiError::Other(error.to_string())))
}
