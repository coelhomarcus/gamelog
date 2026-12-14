//! Where the user is: the pages, the tabs at the top of the window that group them, and the way
//! back through them.

use uroboros_shared::{Game, GameStatus, Platform, Store};

use crate::format;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    // Library: what this computer plays.
    Home,
    /// A game of the library, beside the list of them.
    Owned(Owned),
    /// What this computer can start.
    Installed,
    /// What is being downloaded, and what was.
    Downloads,
    // Store.
    /// The page of a store: what it sells, and only that store.
    Shop(Store),
    /// What the stores and the ratings have for this user: deals and releases among the wishes, and
    /// games like those rated well.
    ForYou,
    /// What is wished for, in the accounts and in the catalogue.
    Wishlist,
    /// The wished games not out yet.
    Upcoming,
    /// Results of the search bar.
    Search,
    // Diary: what the user plays, wants to play and finished.
    /// What happened, day by day.
    Activity,
    /// The whole catalogue, but for what is only wished for.
    Catalogue,
    Shelf(Shelf),
    Game(i64),
    /// The finished games.
    Finished(Period),
    Stats,
    // Accounts.
    Platform(Platform),
    /// In none of the tabs: a button of its own opens it.
    Settings,
}

/// A game of the library: this computer has it, or an account it can be installed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Owned {
    /// One of the catalogue, with its page.
    Game(i64),
    /// An app of the Steam account that is not in the catalogue.
    Steam(i64),
    /// A game bought on JAST Store that is not in the catalogue, by the store's id.
    Jast(i64),
}

/// Where a game of the diary stands. In the order they are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shelf {
    Playing,
    Backlog,
    Paused,
    Finished,
    Dropped,
    NoStatus,
}

impl Shelf {
    pub const ALL: [Self; 6] = [
        Self::Playing,
        Self::Backlog,
        Self::Paused,
        Self::Finished,
        Self::Dropped,
        Self::NoStatus,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Playing => format::status_group(GameStatus::Playing),
            Self::Backlog => format::status_group(GameStatus::Backlog),
            Self::Paused => format::status_group(GameStatus::Paused),
            Self::Dropped => format::status_group(GameStatus::Dropped),
            Self::Finished => "Zerados",
            Self::NoStatus => "Sem situação",
        }
    }

    /// What a game added to this shelf starts as. A game enters "Zerados" through the diary, and
    /// nobody adds one to have no status.
    pub fn status(self) -> Option<GameStatus> {
        match self {
            Self::Playing => Some(GameStatus::Playing),
            Self::Backlog => Some(GameStatus::Backlog),
            Self::Paused => Some(GameStatus::Paused),
            Self::Dropped => Some(GameStatus::Dropped),
            Self::Finished | Self::NoStatus => None,
        }
    }

    /// Whether a game is here. One being replayed is on two shelves; one that is only wished for
    /// is on none, for it belongs to the store.
    pub fn holds(self, game: &Game, is_finished: bool) -> bool {
        match self {
            Self::Finished => is_finished,
            Self::NoStatus => game.data.status.is_none() && !is_finished,
            _ => game.data.status == self.status(),
        }
    }
}

/// Which of the finished games are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Every,
    Year(i32),
    /// Nobody remembers when.
    Undated,
}

/// The parts of the app. Each has its own sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Store,
    Library,
    Diary,
    Accounts,
}

impl Tab {
    pub const ALL: [Self; 4] = [Self::Store, Self::Library, Self::Diary, Self::Accounts];

    /// Its place in [`Self::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Library => "Biblioteca",
            Self::Store => "Loja",
            Self::Diary => "Diário",
            Self::Accounts => "Contas",
        }
    }

    /// The pages its menu offers. The first one is where the tab starts.
    pub fn pages(self) -> &'static [(&'static str, Route)] {
        match self {
            Self::Library => &[
                ("Página inicial", Route::Home),
                ("Instalados", Route::Installed),
                ("Downloads", Route::Downloads),
            ],
            Self::Store => &[
                ("Steam", Route::Shop(Store::Steam)),
                ("JAST Store", Route::Shop(Store::Jast)),
                ("Para você", Route::ForYou),
                ("Desejados", Route::Wishlist),
                ("Lançamentos", Route::Upcoming),
            ],
            Self::Diary => &[
                ("Atividade", Route::Activity),
                ("Todos os jogos", Route::Catalogue),
                ("Backlog", Route::Shelf(Shelf::Backlog)),
                ("Zerados", Route::Finished(Period::Every)),
                ("Estatísticas", Route::Stats),
            ],
            Self::Accounts => &[
                ("Steam", Route::Platform(Platform::Steam)),
                ("PlayStation", Route::Platform(Platform::Playstation)),
                ("VNDB", Route::Platform(Platform::Vndb)),
                ("JAST Store", Route::Platform(Platform::Jast)),
            ],
        }
    }

    pub fn start(self) -> Route {
        self.pages()[0].1
    }
}

impl Route {
    pub fn tab(self) -> Option<Tab> {
        Some(match self {
            Self::Home | Self::Owned(_) | Self::Installed | Self::Downloads => Tab::Library,
            Self::Shop(_) | Self::ForYou | Self::Wishlist | Self::Upcoming | Self::Search => {
                Tab::Store
            }
            Self::Activity
            | Self::Catalogue
            | Self::Shelf(_)
            | Self::Game(_)
            | Self::Finished(_)
            | Self::Stats => Tab::Diary,
            Self::Platform(_) => Tab::Accounts,
            Self::Settings => return None,
        })
    }
}

/// Nobody goes back further than this.
const MAX_STEPS: usize = 50;

/// The pages behind and ahead of the current one, as a browser keeps them.
#[derive(Debug, Default)]
pub struct History {
    back: Vec<Route>,
    forward: Vec<Route>,
    /// The page each tab was left at, to return to it.
    left_at: Vec<(Tab, Route)>,
}

impl History {
    /// The user left `from` for a page of their choice.
    pub fn leave(&mut self, from: Route) {
        self.forward.clear();
        self.back.push(from);
        if self.back.len() > MAX_STEPS {
            self.back.remove(0);
        }
        self.note(from);
    }

    /// The page before `current`, which becomes the one ahead.
    pub fn back(&mut self, current: Route) -> Option<Route> {
        let previous = self.back.pop()?;
        self.forward.push(current);
        self.note(current);
        Some(previous)
    }

    /// The page gone back from.
    pub fn forward(&mut self, current: Route) -> Option<Route> {
        let next = self.forward.pop()?;
        self.back.push(current);
        self.note(current);
        Some(next)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Where a click on `tab` goes: the page it was left at, or its first one when it is already
    /// the current tab.
    pub fn target(&self, tab: Tab, current: Route) -> Route {
        if current.tab() == Some(tab) {
            return tab.start();
        }
        self.left_at
            .iter()
            .find_map(|(other, route)| (*other == tab).then_some(*route))
            .unwrap_or(tab.start())
    }

    /// Takes out a page that has nothing to show any more. What is left never repeats the page it
    /// is next to.
    pub fn forget(&mut self, gone: Route, current: Route) {
        for steps in [&mut self.back, &mut self.forward] {
            steps.retain(|route| *route != gone);
            steps.dedup();
            while steps.last() == Some(&current) {
                steps.pop();
            }
        }
        self.left_at.retain(|(_, route)| *route != gone);
    }

    fn note(&mut self, route: Route) {
        if let Some(tab) = route.tab() {
            self.left_at.retain(|(other, _)| *other != tab);
            self.left_at.push((tab, route));
        }
    }
}

#[cfg(test)]
mod tests {
    use uroboros_shared::Store;

    use super::{History, Route, Tab};

    #[test]
    fn goes_back_and_forward_until_another_page_is_chosen() {
        let mut history = History::default();
        assert_eq!(history.back(Route::Home), None);
        history.leave(Route::Home);
        history.leave(Route::Catalogue);
        // Now at a game.
        assert_eq!(history.back(Route::Game(1)), Some(Route::Catalogue));
        assert_eq!(history.forward(Route::Catalogue), Some(Route::Game(1)));
        assert_eq!(history.back(Route::Game(1)), Some(Route::Catalogue));
        history.leave(Route::Catalogue);
        assert!(!history.can_go_forward());
        assert_eq!(history.back(Route::Stats), Some(Route::Catalogue));
    }

    #[test]
    fn returns_to_the_page_a_tab_was_left_at() {
        let mut history = History::default();
        let first = Route::Shop(Store::Steam);
        assert_eq!(history.target(Tab::Store, Route::Home), first);
        history.leave(Route::Wishlist);
        assert_eq!(history.target(Tab::Store, Route::Home), Route::Wishlist);
        assert_eq!(history.target(Tab::Store, Route::Wishlist), first);
    }

    #[test]
    fn forgets_a_removed_game_and_the_steps_it_joined() {
        let mut history = History::default();
        history.leave(Route::Catalogue);
        history.leave(Route::Game(1));
        history.leave(Route::Catalogue);
        // At the game, which was then removed.
        history.forget(Route::Game(1), Route::Game(1));
        assert_eq!(history.back(Route::Game(1)), Some(Route::Catalogue));
        history.forget(Route::Game(1), Route::Catalogue);
        assert!(!history.can_go_forward());
        assert_eq!(history.back(Route::Catalogue), None);
        assert_eq!(history.target(Tab::Diary, Route::ForYou), Route::Activity);
    }

    #[test]
    fn every_page_of_a_menu_belongs_to_its_tab() {
        for tab in Tab::ALL {
            assert!(tab.pages().iter().all(|(_, page)| page.tab() == Some(tab)));
        }
    }

    #[test]
    fn the_menu_of_the_store_tab_has_every_store() {
        for store in Store::ALL {
            let pages = Tab::Store.pages();
            assert!(pages.iter().any(|(_, page)| *page == Route::Shop(store)));
        }
    }
}
