//! The in-memory copy of the library and the actions shared by every screen.

mod actions;
mod friends;
mod game_page;
mod matching;
mod navigation;
mod prices;

pub use actions::{
    add_to_catalogue, change, save_logo_place, set_hidden, show_all_hidden, submit, sync_account,
    sync_accounts,
};

use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Global, SharedString, Task, Window,
};
use uroboros_backend::{Backend, config::ProviderSettings};
use uroboros_shared::{
    AccountFriends, AccountProfile, AchievementReport, BoxArt, FinishedEntry, FriendOwner, Game,
    GameStatus, IntegrationStatus, Library, LogoPlace, NewsItem, PageArt, Platform, PlatformGame,
    Showcase, StorePrice,
};

use crate::{
    api::{Api, ApiError, ApiResult, Subject, runtime},
    backup,
    config::{self, Config},
    edit::{self, Edit},
    index::Index,
    nav::{History, Route},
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
    // Boxed: it is far larger than the other two.
    Ready(Box<Showcase>),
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
    reading_profiles: Option<Task<()>>,
    pub friends: Friends,
    /// Achievements of the games opened since the app started.
    pub achievements: HashMap<Subject, Achievements>,
    /// The logos and banners looked up for the pages opened since the app started, by what they are
    /// looked up by: the title and the Steam app.
    pub page_art: HashMap<(String, Option<i64>), Loaded<PageArt>>,
    /// The boxes found for the games whose page was opened, by their id.
    boxes: HashMap<i64, Vec<BoxArt>>,
    /// The first local edition, available before the page is opened.
    box_previews: HashMap<i64, BoxArt>,
    box_revision: u64,
    pub box_index: uroboros_backend::sync::BoxIndex,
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
    /// The PlayStation friends who played a title, by its title id.
    pub players: HashMap<String, Loaded<Vec<FriendOwner>>>,
    /// Grows whenever the library or the prices change, so that what is worked out from them
    /// can be kept until then.
    pub revision: u64,
    api: Option<Api>,
}

struct GlobalState(Entity<AppState>);

impl Global for GlobalState {}

impl AppState {
    pub fn init(config: Config, profiles: Vec<AccountProfile>, cx: &mut App) {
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
            profiles,
            reading_profiles: None,
            friends: Friends::Pending,
            achievements: HashMap::new(),
            page_art: HashMap::new(),
            boxes: HashMap::new(),
            box_previews: HashMap::new(),
            box_revision: 0,
            box_index: Default::default(),
            news: HashMap::new(),
            placing_logo: None,
            presentations: HashMap::new(),
            translations: HashMap::new(),
            owners: HashMap::new(),
            players: HashMap::new(),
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
                    this.look_again_for_boxes(backend.boxes_read(), cx);
                    backend.enable_boxes(this.config.show_3d_boxes);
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
        self.box_revision += 1;
        self.boxes.clear();
        crate::images::forget_failures(cx);
        self.friends = Friends::Pending;
        self.reading_profiles = None;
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

    /// Refresh the names and pictures in the background. A failed provider
    /// leaves the last good profile in place until its account is disconnected.
    fn load_profiles(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else { return };
        let request = api.spawn(|api| api.account_profiles());
        self.reading_profiles = Some(cx.spawn(async move |this, cx| {
            let Ok(mut profiles) = flatten(request.await) else {
                return;
            };
            this.update(cx, |this, cx| {
                for old in &this.profiles {
                    if this.is_configured(old.platform)
                        && !profiles.iter().any(|new| new.platform == old.platform)
                    {
                        profiles.push(old.clone());
                    }
                }
                if this.profiles != profiles {
                    this.profiles.clone_from(&profiles);
                    runtime().spawn_blocking(move || {
                        if let Err(error) = crate::profile::cache_accounts(&profiles) {
                            eprintln!("cannot cache account profiles: {error:#}");
                        }
                    });
                    cx.notify();
                }
            })
            .ok();
        }));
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
            .flat_map(|entry| [&entry.data.platform, &entry.data.played_on])
            .filter_map(|system| system.as_deref())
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
