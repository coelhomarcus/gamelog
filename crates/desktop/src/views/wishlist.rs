//! "Wishlist": everything the user wants to have one day, whichever wishlist it is on. One page,
//! as a wall of covers, where what is on sale and what is not out yet are tabs.

use crate::widgets::Button;
use std::{cmp::Reverse, collections::HashMap};

use chrono::{DateTime, Local, NaiveDate, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, VirtualListScrollHandle, h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AccountList, DatePrecision, Game, GameStatus, Library, Platform, PlatformGame, Release,
    StorePrice,
};

use crate::{
    format,
    menu::{Dropdown, Menu, MenuItem},
    nav::{Route, Wishes},
    state::AppState,
    views::{
        game_form::text_input,
        page_head,
        tiles::{self, Group, Head, PAGE_PADDING, Tile},
    },
    widgets::{Glassy as _, empty_state, layout_toggle, platform_icon, sort_menu, tab, tab_bar},
};

/// A wished game, once however many wishlists it is on.
#[derive(Default)]
pub struct Wish<'a> {
    /// What it is on the wishlist of each account, in the order of `Platform::ALL`. Empty when only
    /// the catalogue says it is wished for.
    pub copies: Vec<&'a PlatformGame>,
    /// The game of the catalogue it is, when there is one.
    pub game: Option<&'a Game>,
}

impl Wish<'_> {
    pub fn title(&self) -> &str {
        match self.game {
            Some(game) => &game.data.title,
            None => self.copies.first().map_or("", |copy| &copy.name),
        }
    }

    /// Its box art and whether it is explicit. The one of the catalogue is what the user sees
    /// everywhere else.
    pub fn cover(&self) -> (Option<&str>, bool) {
        if let Some(game) = self.game
            && let Some(url) = game.data.cover_url.as_deref()
        {
            return (Some(url), game.data.cover_explicit);
        }
        // The squares of PlayStation do not fill a cover, and the banners of Steam even less.
        let misfit = |copy: &&&PlatformGame| match copy.platform {
            Platform::Vndb => 0,
            _ if copy.artwork.cover_url.is_some() => 0,
            Platform::Steam if copy.cover_url.is_some() => 0,
            Platform::Playstation => 1,
            Platform::Steam => 2,
        };
        let copy = (self.copies.iter())
            .filter(|copy| copy.cover().is_some())
            .min_by_key(misfit);
        copy.map_or((None, false), |copy| (copy.cover(), copy.cover_explicit()))
    }

    /// When it was first wished for. Not every account says.
    pub fn since(&self) -> Option<DateTime<Utc>> {
        if self.copies.is_empty() {
            return self.game.map(|game| game.created_at);
        }
        self.copies.iter().filter_map(|copy| copy.added_at).min()
    }

    /// What Steam charges. The other stores do not say.
    pub fn price<'s>(&self, state: &'s AppState) -> Option<&'s StorePrice> {
        (self.copies.iter())
            .find_map(|copy| account_price(copy, state))
            .or_else(|| state.price_of(self.game?))
    }

    /// Percent off right now.
    pub fn discount(&self, state: &AppState) -> Option<u8> {
        self.price(state)
            .map(|price| price.discount_percent)
            .filter(|percent| *percent > 0)
    }

    /// When it comes out, by the account that says it the most precisely. The catalogue has only a
    /// day, which the user or a provider gave.
    fn release(&self) -> Option<Release> {
        (self.copies.iter())
            .filter_map(|copy| copy.release)
            .min_by_key(|release| (release.date.is_none(), release.precision))
            .or_else(|| self.game?.data.release_date.map(Release::on))
    }

    /// When it comes out, for one that did not by `today`.
    pub fn coming(&self, today: NaiveDate) -> Option<Release> {
        self.release().filter(|release| release.is_upcoming(today))
    }

    fn is_on(&self, list: List) -> bool {
        match list {
            List::Account(platform) => self.copies.iter().any(|copy| copy.platform == platform),
            List::Catalogue => self.copies.is_empty(),
        }
    }
}

pub fn account_price<'s>(game: &PlatformGame, state: &'s AppState) -> Option<&'s StorePrice> {
    if game.platform != Platform::Steam {
        return None;
    }
    state.prices.get(&game.external_id.parse().ok()?)
}

/// Everything wished for, each game once. Two accounts wish for the same game when both are linked
/// to the same one of the catalogue, or when it has the same title on both.
pub fn wishes(library: &Library) -> Vec<Wish<'_>> {
    let games: HashMap<i64, &Game> = library.games.iter().map(|game| (game.id, game)).collect();
    let mut listed: Vec<(usize, &PlatformGame)> = (library.platform_games.iter().enumerate())
        .filter(|(_, game)| game.list == AccountList::Wishlist && !game.hidden)
        .collect();
    // Those the catalogue knows first, for the others to find them by title.
    listed.sort_by_key(|(_, game)| game.game_id.is_none());

    let mut wishes: Vec<Wish> = Vec::new();
    // Where each is in the accounts, so that joining the catalogue does not move a game.
    let mut order: Vec<usize> = Vec::new();
    let mut by_game: HashMap<i64, usize> = HashMap::new();
    let mut by_title: HashMap<String, usize> = HashMap::new();
    for (index, copy) in listed {
        let title = format::fold(&copy.name);
        let found = match copy.game_id {
            Some(id) => by_game.get(&id),
            // The user said it is not the game it looks like.
            None if copy.unlinked => None,
            None => by_title.get(&title),
        };
        let place = found.copied().unwrap_or_else(|| {
            wishes.push(Wish::default());
            order.push(index);
            wishes.len() - 1
        });
        order[place] = order[place].min(index);
        let wish = &mut wishes[place];
        wish.copies.push(copy);
        if let Some(id) = copy.game_id {
            wish.game = wish.game.or_else(|| games.get(&id).copied());
            by_game.insert(id, place);
        }
        if !copy.unlinked {
            by_title.entry(title).or_insert(place);
            if let Some(game) = wish.game {
                let title = format::fold(&game.data.title);
                by_title.entry(title).or_insert(place);
            }
        }
    }
    for game in &library.games {
        if game.data.status != Some(GameStatus::Wishlist) || by_game.contains_key(&game.id) {
            continue;
        }
        // Not linked yet, but the same game.
        let same = by_title.get(&format::fold(&game.data.title)).copied();
        match same.filter(|place| wishes[*place].game.is_none()) {
            Some(place) => wishes[place].game = Some(game),
            None => {
                wishes.push(Wish {
                    copies: Vec::new(),
                    game: Some(game),
                });
                order.push(usize::MAX);
            }
        }
    }
    for wish in &mut wishes {
        wish.copies
            .sort_by_key(|copy| Platform::ALL.iter().position(|each| *each == copy.platform));
    }
    let mut placed: Vec<(usize, Wish)> = order.into_iter().zip(wishes).collect();
    placed.sort_by_key(|(order, _)| *order);
    placed.into_iter().map(|(_, wish)| wish).collect()
}

pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

/// The wishes not out by `today`, the soonest first. Games whose store gives only a month, a quarter
/// or a year come after the days of that period; those with no date at all come last.
fn upcoming<'w, 'a: 'w>(
    wishes: impl Iterator<Item = &'w Wish<'a>>,
    today: NaiveDate,
) -> Vec<(&'w Wish<'a>, Release)> {
    let mut coming: Vec<_> = wishes
        .filter_map(|wish| Some((wish, wish.coming(today)?)))
        .collect();
    coming.sort_by_cached_key(|(wish, release)| {
        (
            release.last_day().is_none(),
            release.last_day(),
            release.precision,
            format::fold(wish.title()),
        )
    });
    coming
}

/// The next game to come out, for the line under the name of the page.
fn next_out(coming: &[(&Wish, Release)], today: NaiveDate) -> Option<String> {
    let (wish, release) = coming.first()?;
    let date = release.date?;
    let when = match (release.precision, (date - today).num_days()) {
        (DatePrecision::Day, 0) => "hoje".to_owned(),
        (DatePrecision::Day, 1) => "amanhã".to_owned(),
        (DatePrecision::Day, days @ 2..=30) => format!("em {days} dias"),
        _ => format::release(*release),
    };
    Some(format!("Próximo lançamento: {}, {when}", wish.title()))
}

/// The wishlists the page can be narrowed down to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum List {
    Account(Platform),
    /// Of the catalogue alone.
    Catalogue,
}

impl List {
    const ALL: [Self; 4] = [
        Self::Account(Platform::Steam),
        Self::Account(Platform::Playstation),
        Self::Account(Platform::Vndb),
        Self::Catalogue,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Account(platform) => format::platform(platform),
            Self::Catalogue => "Fora das contas",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Account(platform) => platform_icon(platform),
            Self::Catalogue => Icon::new(IconName::Heart),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Added,
    Discount,
    Cheapest,
    Title,
}

type Sorts = &'static [(Sort, &'static str, IconName)];

const EVERY: Sorts = &[
    (Sort::Added, "Adicionados por último", IconName::Plus),
    (Sort::Cheapest, "Menor preço", IconName::Tag),
    (Sort::Title, "Título", IconName::ArrowDownAZ),
];
const ON_SALE: Sorts = &[
    (Sort::Discount, "Maior desconto", IconName::Percent),
    (Sort::Cheapest, "Menor preço", IconName::Tag),
    (Sort::Title, "Título", IconName::ArrowDownAZ),
];

/// The orders that make sense on a tab. It starts with the first. The releases have only theirs.
fn sorts_of(shown: Wishes) -> Option<Sorts> {
    match shown {
        Wishes::All => Some(EVERY),
        Wishes::OnSale => Some(ON_SALE),
        Wishes::Upcoming => None,
    }
}

fn sort_wishes(wishes: &mut [&Wish], sort: Sort, state: &AppState) {
    match sort {
        Sort::Added => wishes.sort_by_cached_key(|wish| Reverse(wish.since())),
        Sort::Discount => wishes.sort_by_cached_key(|wish| Reverse(wish.discount(state))),
        Sort::Cheapest => wishes.sort_by_cached_key(|wish| {
            let price = wish.price(state).map(|price| price.current);
            (price.is_none(), price)
        }),
        Sort::Title => wishes.sort_by_cached_key(|wish| format::fold(wish.title())),
    }
}

pub struct WishlistView {
    search: Entity<InputState>,
    list: Option<List>,
    /// The order chosen for each tab.
    sorts: Vec<(Wishes, Sort)>,
    scroll: VirtualListScrollHandle,
    /// The tab on screen, to start each one at its top.
    shown: Wishes,
    _search_changed: Subscription,
}

/// What one tab shows.
struct Contents {
    tiles: Vec<Tile>,
    /// How many each tab has with the filters.
    counts: [(Wishes, usize); Wishes::ALL.len()],
    /// Whatever the filters.
    next_out: Option<String>,
    /// The wishlists with something on them.
    lists: Vec<List>,
    /// The tab has wishes, though the filters may leave none.
    has_any: bool,
}

impl WishlistView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = text_input("", "Buscar na Wishlist", window, cx);
        Self {
            _search_changed: cx.subscribe(&search, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.back_to_top(cx);
                }
            }),
            search,
            list: None,
            sorts: Vec::new(),
            scroll: VirtualListScrollHandle::new(),
            shown: Wishes::All,
        }
    }

    fn back_to_top(&mut self, cx: &mut Context<Self>) {
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    /// Takes every filter away.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.list = None;
        self.back_to_top(cx);
    }

    fn sort_of(&self, shown: Wishes, sorts: Sorts) -> Sort {
        (self.sorts.iter())
            .find(|(other, _)| *other == shown)
            .map_or(sorts[0].0, |(_, sort)| *sort)
    }

    fn set_sort(&mut self, shown: Wishes, sort: Sort, cx: &mut Context<Self>) {
        self.sorts.retain(|(other, _)| *other != shown);
        self.sorts.push((shown, sort));
        cx.notify();
    }

    fn contents(&self, shown: Wishes, cx: &App) -> Contents {
        let state = AppState::get(cx);
        let today = today();
        let every = wishes(&state.library);
        let holds = |tab: Wishes, wish: &Wish| match tab {
            Wishes::All => true,
            Wishes::OnSale => wish.discount(state).is_some(),
            Wishes::Upcoming => wish.coming(today).is_some(),
        };

        let query = self.search.read(cx).value();
        let is_searched = !query.trim().is_empty();
        let found: Vec<&Wish> = (every.iter())
            .filter(|wish| self.list.is_none_or(|list| wish.is_on(list)))
            .filter(|wish| !is_searched || format::matches(wish.title(), &query))
            .collect();
        let counts = Wishes::ALL.map(|tab| {
            let count = found.iter().filter(|wish| holds(tab, wish)).count();
            (tab, count)
        });
        let next_out = next_out(&upcoming(every.iter(), today), today);
        let lists = (List::ALL.into_iter())
            // The one being shown stays, even if a sync has just emptied it.
            .filter(|list| self.list == Some(*list) || every.iter().any(|wish| wish.is_on(*list)))
            .collect();

        let wishes: Vec<&Wish> = match sorts_of(shown) {
            None => (upcoming(found.into_iter(), today).into_iter())
                .map(|(wish, _)| wish)
                .collect(),
            Some(sorts) => {
                let mut wishes: Vec<&Wish> = (found.into_iter())
                    .filter(|wish| holds(shown, wish))
                    .collect();
                sort_wishes(&mut wishes, self.sort_of(shown, sorts), state);
                wishes
            }
        };
        Contents {
            tiles: (wishes.into_iter())
                .map(|wish| Tile::wished(wish, today, state))
                .collect(),
            counts,
            next_out,
            lists,
            has_any: every.iter().any(|wish| holds(shown, wish)),
        }
    }

    fn head(
        &self,
        shown: Wishes,
        counts: &[(Wishes, usize)],
        next_out: Option<String>,
        lists: &[List],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let details =
            next_out.unwrap_or_else(|| "As wishlists das suas contas em um lugar só".to_owned());
        let summary = h_flex()
            .h(page_head::SUMMARY)
            .child(page_head::names("Wishlist", details));
        let tabs = tab_bar(
            counts.iter().position(|(v, _)| *v == shown),
            counts.iter().map(|&(target, count)| {
                let title = target.title();
                let count = Some(count.to_string());
                tab(title, None, title, count, target == shown)
                    .on_click(move |_, _, cx| AppState::navigate(Route::Wishlist(target), cx))
            }),
        );
        let left = h_flex()
            .flex_none()
            .gap_2()
            .child(
                div().w(px(230.)).child(
                    Input::new(&self.search)
                        .prefix(Icon::new(IconName::Search).size_4())
                        .cleanable(true),
                ),
            )
            // With one wishlist there is nothing to choose.
            .when(lists.len() > 1, |this| this.child(self.lists(lists, cx)));
        let view = cx.entity().downgrade();
        let right = h_flex()
            .flex_none()
            .gap_2()
            .children(sorts_of(shown).map(|sorts| {
                sort_menu(sorts, self.sort_of(shown, sorts), move |sort, cx| {
                    view.update(cx, |view, cx| view.set_sort(shown, sort, cx))
                        .ok();
                })
            }))
            .child(layout_toggle(cx));
        page_head::layout(summary, tabs, page_head::filters(left, right))
    }

    /// One wishlist at a time.
    fn lists(&self, lists: &[List], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.list;
        let button = Button::new("list")
            .glassy()
            .icon(current.map_or_else(|| Icon::new(IconName::Heart), List::icon))
            .label(current.map_or("Todas as listas", List::title))
            .dropdown_caret(true);
        let view = cx.entity().downgrade();
        let lists = lists.to_vec();
        Dropdown::new(
            "list",
            move |is_open| button.glassy_open(is_open),
            move |_, _| {
                let pick = |list: Option<List>| {
                    let view = view.clone();
                    move |_: &mut Window, cx: &mut App| {
                        view.update(cx, |view, cx| {
                            view.list = list;
                            view.back_to_top(cx);
                        })
                        .ok();
                    }
                };
                let every = MenuItem::new("Todas as listas", IconName::Heart)
                    .checked(current.is_none())
                    .on_click(pick(None));
                let menu = Menu::new().item(every).separator();
                lists.iter().fold(menu, |menu, &list| {
                    menu.item(
                        MenuItem::new(list.title(), list.icon())
                            .checked(current == Some(list))
                            .on_click(pick(Some(list))),
                    )
                })
            },
        )
    }

    /// What is said where the covers would be.
    fn nothing(&self, shown: Wishes, has_any: bool, cx: &mut Context<Self>) -> Div {
        if has_any {
            return empty_state(
                IconName::Search,
                "Nada encontrado",
                "Nenhum jogo daqui combina com esses filtros.",
            )
            .child(
                Button::new("clear-filters")
                    .glassy()
                    .mt_2()
                    .label("Limpar filtros")
                    .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
            );
        }
        match shown {
            Wishes::All => empty_state(
                IconName::Heart,
                "Nenhum jogo desejado",
                "As wishlists das suas contas aparecem aqui depois de sincronizar. Os outros \
                 entram pelo + da barra do topo.",
            ),
            Wishes::OnSale => empty_state(
                IconName::Heart,
                "Nada em promoção agora",
                "Os desejados que a Steam vender com desconto aparecem aqui.",
            ),
            Wishes::Upcoming => empty_state(
                IconName::Calendar,
                "Nenhum lançamento à vista",
                "Os desejados que ainda não saíram aparecem aqui, com a data que a loja informa.",
            ),
        }
    }
}

impl Render for WishlistView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = match AppState::get(cx).route {
            Route::Wishlist(shown) => shown,
            _ => Wishes::All,
        };
        if std::mem::replace(&mut self.shown, shown) != shown {
            self.scroll.set_offset(Point::default());
        }
        let Contents {
            tiles,
            counts,
            next_out,
            lists,
            has_any,
        } = self.contents(shown, cx);
        if tiles.is_empty() {
            let head = self.head(shown, &counts, next_out, &lists, cx);
            return v_flex()
                .size_full()
                .child(div().flex_none().px(PAGE_PADDING).child(head))
                .child(self.nothing(shown, has_any, cx))
                .into_any_element();
        }
        let head = Head {
            query: self.search.read(cx).value(),
            height: page_head::height(1),
            gap: page_head::END,
            draw: Box::new(move |this: &mut Self, cx| {
                this.head(shown, &counts, next_out.clone(), &lists, cx)
            }),
        };
        let groups = vec![Group::untitled(tiles)];
        tiles::wall(cx.entity(), head, groups, &self.scroll, window, cx).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, NaiveDate};
    use uroboros_shared::{
        AccountList, DatePrecision, Game, GameInput, GameStatus, Library, Platform, PlatformGame,
        Release,
    };

    use super::{Wish, next_out, upcoming, wishes};

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn game(id: i64, title: &str, status: GameStatus) -> Game {
        Game {
            id,
            data: GameInput {
                title: title.into(),
                status: Some(status),
                ..GameInput::default()
            },
            time_to_beat: None,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        }
    }

    fn wished(platform: Platform, name: &str, game_id: Option<i64>) -> PlatformGame {
        PlatformGame {
            list: AccountList::Wishlist,
            game_id,
            ..PlatformGame::new(platform, name.into(), name.into())
        }
    }

    /// The title of each wish, the accounts it is on and whether the catalogue knows it.
    fn told<'a>(wishes: &'a [Wish]) -> Vec<(&'a str, Vec<Platform>, bool)> {
        (wishes.iter())
            .map(|wish| {
                let on = wish.copies.iter().map(|copy| copy.platform).collect();
                (wish.title(), on, wish.game.is_some())
            })
            .collect()
    }

    #[test]
    fn a_game_on_several_wishlists_is_here_once() {
        use Platform::{Playstation, Steam, Vndb};
        let library = Library {
            games: vec![
                game(1, "Linked", GameStatus::Wishlist),
                game(2, "Same Title", GameStatus::Wishlist),
                game(3, "Unlinked", GameStatus::Wishlist),
                game(4, "Hidden", GameStatus::Wishlist),
                game(5, "To Play", GameStatus::Backlog),
            ],
            platform_games: vec![
                // By its title, though it comes before the one it is the same as.
                wished(Vndb, "linked", None),
                wished(Steam, "Nowhere Else", None),
                wished(Playstation, "Known by another name", Some(1)),
                wished(Steam, "Linked", Some(1)),
                wished(Playstation, "same title", None),
                wished(Playstation, "Nowhere else", None),
                PlatformGame {
                    unlinked: true,
                    ..wished(Vndb, "Unlinked", None)
                },
                PlatformGame {
                    hidden: true,
                    ..wished(Steam, "Hidden", Some(4))
                },
                PlatformGame {
                    list: AccountList::Library,
                    ..wished(Steam, "Owned", None)
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            told(&wishes(&library)),
            [
                ("Linked", vec![Steam, Playstation, Vndb], true),
                ("Nowhere Else", vec![Steam, Playstation], false),
                ("Same Title", vec![Playstation], true),
                ("Unlinked", vec![Vndb], false),
                ("Unlinked", vec![], true),
                ("Hidden", vec![], true),
            ]
        );
    }

    #[test]
    fn orders_what_is_coming_and_leaves_out_what_is_out_or_unknown() {
        let released = |id: i64, title: &str, on: &str| {
            let mut game = game(id, title, GameStatus::Wishlist);
            game.data.release_date = Some(day(on));
            game
        };
        let coming = |name: &str, release: Release| PlatformGame {
            release: Some(release),
            ..wished(Platform::Steam, name, None)
        };
        let within = |date: &str, precision| Release::within(day(date), precision);
        let library = Library {
            games: vec![
                released(1, "Linked", "2027-01-10"),
                released(2, "Catalogue Only", "2027-02-01"),
                released(3, "Already Out", "2026-01-01"),
                game(4, "No Date Known", GameStatus::Wishlist),
            ],
            platform_games: vec![
                coming("year", within("2027-01-01", DatePrecision::Year)),
                coming("tba", Release::coming()),
                coming("quarter", within("2027-02-01", DatePrecision::Quarter)),
                coming("day", Release::on(day("2027-03-31"))),
                // The other store says only that it is coming.
                PlatformGame {
                    platform: Platform::Playstation,
                    ..coming("day", Release::coming())
                },
                coming("released", Release::on(day("2026-06-01"))),
                // No date of its own: the catalogue game it is linked to has one.
                wished(Platform::Steam, "linked", Some(1)),
                wished(Platform::Steam, "unknown", None),
            ],
            ..Default::default()
        };
        let today = day("2026-12-13");
        let wishes = wishes(&library);
        let found = upcoming(wishes.iter(), today);
        let titles: Vec<&str> = found.iter().map(|(wish, _)| wish.title()).collect();
        assert_eq!(
            titles,
            ["Linked", "Catalogue Only", "day", "quarter", "year", "tba"]
        );
        assert_eq!(
            next_out(&found, today).as_deref(),
            Some("Próximo lançamento: Linked, em 28 dias")
        );
        assert_eq!(next_out(&found[5..], today), None);
    }
}
