//! Where the user is: the pages, the tabs at the top of the window that group them, and the way
//! back through them.

use serde::{Deserialize, Serialize};
use uroboros_shared::{Game, GameStatus, Platform, Store};

use crate::format;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    // Library: what this computer plays.
    /// The library before a game is chosen: it opens on the one played last.
    Home,
    /// A game of the library, beside the list of them.
    Owned(Owned),
    /// What is being downloaded, and what was.
    Downloads,
    // Store.
    /// The page of a store: what it sells, and only that store.
    Shop(Store),
    // Wishes: what the user wants to have one day. One page, and those of its games.
    /// What is wished for, in the accounts and in the catalogue, on one of its tabs.
    Wishlist(Wishes),
    /// The page of a game of the catalogue, opened from the wishes.
    Wished(i64),
    // Diary: what the user plays, wants to play and finished. One page, and those of its games.
    /// The whole catalogue, but for what is only wished for.
    Catalogue,
    /// The same page on one of its tabs.
    Shelf(Shelf),
    Game(i64),
    // Accounts.
    Platform(Platform),
    /// In none of the tabs: a button of its own opens it.
    Settings,
}

/// A game of the library: this computer has it, or an account it can be installed from. Kept in the
/// config for the games hidden from the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owned {
    /// One of the catalogue, with its page.
    Game(i64),
    /// An app of the Steam account that is not in the catalogue.
    Steam(i64),
    /// A game bought on JAST Store that is not in the catalogue, by the store's id.
    Jast(i64),
}

/// The tabs of the wishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wishes {
    All,
    OnSale,
    /// Not out yet.
    Upcoming,
}

impl Wishes {
    pub const ALL: [Self; 3] = [Self::All, Self::OnSale, Self::Upcoming];

    pub fn title(self) -> &'static str {
        match self {
            Self::All => "Todos",
            Self::OnSale => "Em promoção",
            Self::Upcoming => "Lançamentos",
        }
    }
}

/// Where a game of the diary stands. In the order of the tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    Playing,
    Finished,
    Backlog,
    Paused,
    Dropped,
    NoStatus,
}

impl Shelf {
    pub const ALL: [Self; 6] = [
        Self::Playing,
        Self::Finished,
        Self::Backlog,
        Self::Paused,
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
    /// is on none, for it belongs to the wishes.
    pub fn holds(self, game: &Game, is_finished: bool) -> bool {
        match self {
            Self::Finished => is_finished,
            Self::NoStatus => game.data.status.is_none() && !is_finished,
            _ => game.data.status == self.status(),
        }
    }
}

/// The parts of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    Store,
    Wishes,
    Library,
    Diary,
    Accounts,
}

impl Tab {
    #[cfg(test)]
    pub const ALL: [Self; 5] = [
        Self::Store,
        Self::Wishes,
        Self::Library,
        Self::Diary,
        Self::Accounts,
    ];

    /// Those named at the top. The accounts are looked at now and then, so they open from an icon
    /// beside the gear instead.
    pub const NAMED: [Self; 4] = [Self::Store, Self::Wishes, Self::Library, Self::Diary];

    /// The tabs the user may turn off. The diary and the wishes are what the app is for.
    pub const OPTIONAL: [Self; 2] = [Self::Store, Self::Library];

    /// The wishes and the diary are walls of covers, and have the whole window.
    pub fn has_sidebar(self) -> bool {
        !matches!(self, Self::Wishes | Self::Diary)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Library => "Biblioteca",
            Self::Store => "Loja",
            Self::Wishes => "Desejados",
            Self::Diary => "Diário",
            Self::Accounts => "Contas",
        }
    }

    /// The page it opens at.
    pub fn start(self) -> Route {
        match self {
            Self::Library => Route::Home,
            Self::Store => Route::Shop(Store::Steam),
            Self::Wishes => Route::Wishlist(Wishes::All),
            Self::Diary => Route::Catalogue,
            Self::Accounts => Route::Platform(Platform::Steam),
        }
    }
}

impl Route {
    pub fn tab(self) -> Option<Tab> {
        Some(match self {
            Self::Home | Self::Owned(_) | Self::Downloads => Tab::Library,
            Self::Shop(_) => Tab::Store,
            Self::Wishlist(_) | Self::Wished(_) => Tab::Wishes,
            Self::Catalogue | Self::Shelf(_) | Self::Game(_) => Tab::Diary,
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

    /// The wall of covers of `tab` the user last saw, which is the one a game was clicked on, and
    /// whether it is the very page before this one.
    pub fn wall(&self, tab: Tab) -> (Route, bool) {
        let is_wall = |route: &Route| {
            route.tab() == Some(tab) && !matches!(route, Route::Game(_) | Route::Wished(_))
        };
        let last = self.back.iter().rposition(is_wall);
        match last {
            Some(at) => (self.back[at], at + 1 == self.back.len()),
            None => (tab.start(), false),
        }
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

    use super::{History, Route, Shelf, Tab, Wishes};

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
        assert_eq!(history.back(Route::Downloads), Some(Route::Catalogue));
    }

    #[test]
    fn returns_to_the_page_a_tab_was_left_at() {
        let mut history = History::default();
        let first = Route::Shop(Store::Steam);
        assert_eq!(history.target(Tab::Store, Route::Home), first);
        let other = Route::Shop(Store::Jast);
        history.leave(other);
        assert_eq!(history.target(Tab::Store, Route::Home), other);
        assert_eq!(history.target(Tab::Store, other), first);
    }

    #[test]
    fn finds_the_wall_a_game_was_opened_from() {
        let mut history = History::default();
        let shelf = Route::Shelf(Shelf::Finished);
        let wishes = Route::Wishlist(Wishes::OnSale);
        history.leave(wishes);
        assert_eq!(history.wall(Tab::Diary), (Route::Catalogue, false));
        assert_eq!(history.wall(Tab::Wishes), (wishes, true));
        history.leave(shelf);
        assert_eq!(history.wall(Tab::Diary), (shelf, true));
        history.leave(Route::Game(1));
        assert_eq!(history.wall(Tab::Diary), (shelf, false));
        assert_eq!(history.wall(Tab::Wishes), (wishes, false));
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
        assert_eq!(
            history.target(Tab::Diary, Route::Downloads),
            Route::Catalogue
        );
    }

    #[test]
    fn a_tab_starts_at_a_page_of_its_own() {
        for tab in Tab::ALL {
            assert_eq!(tab.start().tab(), Some(tab));
        }
    }
}
