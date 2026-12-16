//! The in-memory copy of the library and the actions shared by every screen.

use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Global, SharedString, Task, Window,
};
use uroboros_backend::{Backend, config::ProviderSettings};
use uroboros_shared::{
    AccountFriends, AccountList, AccountProfile, AchievementReport, AddPlatformGame, FinishedEntry,
    FriendOwner, Game, GameStatus, HidePlatformGame, IntegrationStatus, Library, LogoPlace,
    NewsItem, PageArt, Platform, PlatformGame, Showcase, StorePrice, TranslationRequest,
};

use crate::{
    api::{Api, ApiError, ApiResult, Subject, runtime},
    backup,
    config::{self, Config},
    edit::{self, Edit, IntoEdits},
    format,
    index::Index,
    nav::{History, Route, Tab},
    theme, toast,
};

/// The backend keeps its answer for a little less.
const FRIENDS_INTERVAL: Duration = Duration::from_secs(60);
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
    /// The games hidden from their accounts, which leave everything but the catalogue.
    Hidden,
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
        let state = cx.new(|_| Self {
            config,
            phase: Phase::Loading,
            route: Route::Catalogue,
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
            revision: 0,
            api: None,
        });
        state.update(cx, |state, cx| {
            state.open_catalogue(cx);
            state.watch_friends(cx);
        });
        cx.set_global(GlobalState(state));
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

    /// Opens the page of a catalogue game: among the wishes when it is only wished for, else in
    /// the diary.
    pub fn open_game(id: i64, cx: &mut App) {
        let state = Self::get(cx);
        let is_only_wished = (state.game(id)).is_some_and(|game| {
            game.data.status == Some(GameStatus::Wishlist) && state.finished_of(id).next().is_none()
        });
        let page = match is_only_wished {
            true => Route::Wished(id),
            false => Route::Game(id),
        };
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
            for page in [Route::Game(id), Route::Wished(id)] {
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
        if self.route != route {
            self.route = route;
            // What was not saved of it stays behind.
            self.placing_logo = None;
            cx.notify();
        }
        if let Some(id) = self.page_game(route) {
            self.load_game_page(id, cx);
        }
    }

    /// The catalogue game whose page a route shows: in the diary or among the wishes.
    fn page_game(&self, route: Route) -> Option<i64> {
        match route {
            Route::Game(id) | Route::Wished(id) => Some(id),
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
        self.page_game(self.route).map(Subject::Game)
    }

    /// The logo on the page open now: the one the user chose, or the one found for the game.
    pub fn page_logo(&self) -> Option<String> {
        let Subject::Game(id) = self.page_subject()? else {
            return None;
        };
        let data = &self.game(id)?.data;
        let (title, app, chosen) = (&data.title, self.steam_app_of(id), &data.logo_url);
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
            Platform::Vndb => false,
        };
        let has_source = match &subject {
            Subject::Game(id) => self
                .platform_games_of(*id)
                .any(|game| game.list != AccountList::Wishlist && is_read(game.platform)),
            Subject::Account(platform, _) => is_read(*platform),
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
            Subject::Account(..) => true,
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
                        this.load_prices(cx);
                        this.load_profiles(cx);
                        this.load_friends(cx).detach();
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

    /// The minutes the user played a game, as its accounts count them.
    pub fn minutes_played(&self, game_id: i64) -> i64 {
        (self.platform_games_of(game_id))
            .map(|game| game.playtime_minutes)
            .sum()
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
        // Only a game of the catalogue has a page, and a logo to place.
        Subject::Account(..) => {}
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

/// The window of [`crate::shell::Shell`]. The friends have one of their own.
pub struct MainWindow(pub AnyWindowHandle);

impl Global for MainWindow {}

/// Dialogs and toasts are drawn inside the main window.
pub fn in_main_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) {
    if let Some(&MainWindow(handle)) = cx.try_global() {
        handle.update(cx, |_, window, cx| f(window, cx)).ok();
    }
}

pub fn notify_error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    toast::error(message, window, cx);
}

pub fn flatten<T>(result: Result<ApiResult<T>, tokio::task::JoinError>) -> ApiResult<T> {
    result.unwrap_or_else(|error| Err(ApiError::Other(error.to_string())))
}
