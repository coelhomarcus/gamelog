//! Games as a grid of covers or as a list.

use std::{ops::Range, rc::Rc};

use chrono::{DateTime, Local, NaiveDate, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, VirtualListScrollHandle, h_flex, scroll::ScrollableElement as _, v_flex, v_virtual_list,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    FinishedEntry, Game, GameStatus, PlatformGame, Recommendation, Release, SearchResult,
    StoreItem, TrendingGame,
};

use crate::{
    config::Layout,
    format,
    launcher::Installed,
    nav::{Route, Tab},
    owned,
    playing::Played,
    shell::page_width,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::{
        add_game::found_game, game_form::GameForm, tile_menu::TileMenu, wish_dialog, wishlist::Wish,
    },
    widgets::{
        Shape, artwork, discount_badge, group_heading, installed_badge, placeholder,
        play_button_small, rating_badge, stars, status_badge, system_tag, tag,
    },
};

/// Space on each side of a screen.
pub const PAGE_PADDING: Pixels = px(32.);
pub const GRID_GAP: Pixels = px(18.);
/// Between two lines of cards, which end in text.
const LINE_GAP: Pixels = px(22.);
/// Between the title of a group and its tiles, and between two groups.
const TITLE_GAP: Pixels = px(16.);
const GROUP_GAP: Pixels = px(32.);
/// The text under a cover: the name, the details, and the space over them. These heights are fixed
/// because a page has to know where each line is without building it.
const CARD_NAME: Pixels = px(22.);
const CARD_DETAILS: Pixels = px(20.);
const CARD_GAP: Pixels = px(8.);
/// The names of the columns of a list, with the line under them.
const LIST_HEADING: Pixels = px(28.);
/// Two lines of text, for a picture that is shorter.
const ROW_TEXT: Pixels = px(46.);
const ROW_PADDING: Pixels = px(8.);
const LIST_COVER: Pixels = px(36.);
const COLUMN: Pixels = px(120.);

/// What a click on a tile opens.
#[derive(Clone)]
pub enum Opens {
    Game(i64),
    /// A wished game of an account that is not in the catalogue, so it has no page.
    Wish(Box<PlatformGame>),
    /// A game of IGDB not in the catalogue: the form to add it, filled in.
    Found(Box<SearchResult>),
    /// A game of a store that is in none of the accounts.
    Store(Box<StoreItem>),
}

impl Opens {
    pub fn open(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Game(id) => AppState::navigate(owned::game_route(*id, AppState::get(cx)), cx),
            // The library has the account games it lists as pages of their own.
            Self::Wish(game) => match owned::owned_of(game) {
                Some(owned) if AppState::get(cx).route.tab() == Some(Tab::Library) => {
                    AppState::navigate(Route::Owned(owned), cx);
                }
                _ => wish_dialog::open((**game).clone(), window, cx),
            },
            Self::Found(result) => {
                GameForm::open_new(found_game(result, GameStatus::Wishlist), window, cx);
            }
            Self::Store(game) => wish_dialog::open_store((**game).clone(), window, cx),
        }
    }
}

/// What one tile shows, copied out of the state so rendering can load images.
#[derive(Clone)]
pub struct Tile {
    /// Unique on the screen. A game finished twice has two tiles, or three if it is being replayed.
    key: ElementId,
    opens: Opens,
    shape: Shape,
    pub title: String,
    developer: Option<String>,
    cover_url: Option<String>,
    cover_explicit: bool,
    system: Option<String>,
    /// Percent off right now, on Steam or in the store the tile is of.
    discount: Option<u8>,
    details: Details,
    /// What a right click offers.
    menu: TileMenu,
    /// A button to start it, where starting it is what the screen is for.
    play: Option<Played>,
}

#[derive(Clone)]
enum Details {
    Finished {
        on: Option<NaiveDate>,
        days: Option<i64>,
        rating: Option<u8>,
        /// 2 for the second time, and so on.
        time: usize,
    },
    Catalogued {
        about: About,
        released: Option<NaiveDate>,
    },
    Wished {
        price: Option<String>,
        /// When it entered the list, where that is known.
        since: Option<NaiveDate>,
    },
    /// A game the Steam friends played lately: how many of them, and for how long together.
    Trending { players: usize, minutes: i64 },
    /// A game a store sells.
    ForSale {
        /// Before the discount, when there is one.
        was: Option<String>,
        price: Option<String>,
        /// When it comes out, for one that did not yet.
        release: Option<String>,
    },
    /// A game the user may like, and why.
    Recommended { because: Option<String> },
    /// A game this computer can start: its size, where Steam says it, and when it was last played.
    Installed {
        size: Option<u64>,
        last_played: Option<DateTime<Utc>>,
    },
    /// A wished game not out yet.
    Upcoming {
        /// As precise as the store says.
        release: String,
        price: Option<String>,
    },
}

/// What matters about a game that is not finished, which depends on the page it is on.
#[derive(Clone)]
enum About {
    Status(Option<GameStatus>),
    /// How long the story takes.
    Time(Option<String>),
}

impl Tile {
    fn new(key: ElementId, game: &Game, system: Option<String>, details: Details) -> Self {
        Self {
            key,
            opens: Opens::Game(game.id),
            shape: Shape::Portrait,
            title: game.data.title.clone(),
            developer: game.data.developer.clone(),
            cover_url: game.data.cover_url.clone(),
            cover_explicit: game.data.cover_explicit,
            system,
            discount: None,
            details,
            menu: TileMenu::game(game.id),
            play: None,
        }
    }

    pub fn finished(entry: &FinishedEntry, game: &Game, time: usize) -> Self {
        let details = Details::Finished {
            on: entry.data.finished_on,
            days: format::duration(&entry.data),
            rating: entry.data.rating,
            time,
        };
        Self {
            menu: TileMenu::playthrough(game.id, entry.id),
            ..Self::new(
                ("playthrough", entry.id as u64).into(),
                game,
                entry.data.platform.clone(),
                details,
            )
        }
    }

    pub fn catalogued(game: &Game, state: &AppState) -> Self {
        Self::unfinished(game, About::Status(game.data.status), state)
    }

    /// A game of the backlog, where the status goes without saying.
    pub fn to_play(game: &Game, state: &AppState) -> Self {
        let time = game.time_to_beat.as_ref().and_then(|time| time.main);
        Self::unfinished(game, About::Time(time.map(format::hours)), state)
    }

    /// A game of an account comes with the art of that account, since those go together.
    pub fn wished(wish: &Wish, state: &AppState) -> Self {
        let details = Details::Wished {
            price: wish
                .price(state)
                .map(|price| price.current_formatted.clone()),
            since: wish.since(),
        };
        let tile = match wish {
            Wish::Catalogue(game) => {
                let key = ("game", game.id as u64).into();
                Self::new(key, game, game.data.platform.clone(), details)
            }
            Wish::Account(game) => Self {
                key: SharedString::from(format!(
                    "wish-{}-{}",
                    game.platform.as_str(),
                    game.external_id
                ))
                .into(),
                opens: match game.game_id {
                    Some(id) => Opens::Game(id),
                    None => Opens::Wish(Box::new((*game).clone())),
                },
                shape: Shape::in_store(game.platform),
                title: game.name.clone(),
                developer: None,
                cover_url: game.image_url.clone(),
                cover_explicit: game.image_explicit,
                system: None,
                discount: None,
                details,
                menu: TileMenu::account(game.platform, game.external_id.clone(), game.game_id),
                play: None,
            },
        };
        Self {
            discount: wish.discount(state),
            ..tile
        }
    }

    /// A wished game in the calendar of releases.
    pub fn upcoming(wish: &Wish, release: Release, state: &AppState) -> Self {
        let details = Details::Upcoming {
            release: format::release(release),
            price: wish
                .price(state)
                .map(|price| price.current_formatted.clone()),
        };
        Self {
            details,
            ..Self::wished(wish, state)
        }
    }

    /// A game of IGDB recommended from the games the user rated well.
    pub fn recommended(recommendation: &Recommendation, state: &AppState) -> Self {
        let found = &recommendation.game;
        let because = recommendation
            .because
            .first()
            .and_then(|id| state.game(*id))
            .map(|game| format!("Como {}", game.data.title));
        Self {
            key: SharedString::from(format!("found-{}", found.external_id)).into(),
            opens: Opens::Found(Box::new(found.clone())),
            shape: Shape::Portrait,
            title: found.title.clone(),
            developer: found.developer.clone(),
            cover_url: found.cover_url.clone(),
            cover_explicit: found.cover_explicit,
            system: None,
            discount: None,
            details: Details::Recommended { because },
            menu: TileMenu::default(),
            play: None,
        }
    }

    /// A game the Steam friends played in the last two weeks. It opens its page in the catalogue
    /// when it is there, and its page on the store when it is not.
    pub fn trending(game: &TrendingGame, state: &AppState) -> Self {
        let app = game.steam_app_id;
        let item = wish_dialog::on_steam(game);
        let (opens, menu) = way_to(&item, state);
        Self {
            key: SharedString::from(format!("trending-{app}")).into(),
            opens,
            shape: Shape::Wide,
            title: game.name.clone(),
            developer: None,
            cover_url: game.image_url.clone(),
            cover_explicit: false,
            system: None,
            discount: None,
            details: Details::Trending {
                players: game.players.len(),
                minutes: game.minutes(),
            },
            menu,
            play: None,
        }
    }

    /// A game on a shelf of a store.
    pub fn for_sale(item: &StoreItem, state: &AppState) -> Self {
        let (opens, menu) = way_to(item, state);
        let offer = item.offer.as_ref();
        let discount = offer
            .map(|offer| offer.discount_percent)
            .filter(|percent| *percent > 0);
        Self {
            key: SharedString::from(format!("sale-{}-{}", item.store.as_str(), item.id)).into(),
            opens,
            shape: Shape::of_store(item.store),
            title: item.name.clone(),
            developer: None,
            cover_url: item.image_url.clone(),
            cover_explicit: item.image_explicit,
            system: None,
            discount,
            details: Details::ForSale {
                was: offer
                    .filter(|_| discount.is_some())
                    .map(|offer| offer.initial_formatted.clone()),
                price: match offer {
                    Some(offer) => Some(offer.current_formatted.clone()),
                    None => item.is_free.then(|| "Gratuito".to_owned()),
                },
                release: item.upcoming.map(|release| match release.date {
                    Some(_) => format::release(release),
                    None => "Em breve".to_owned(),
                }),
            },
            menu,
            play: None,
        }
    }

    /// A game of the catalogue this computer can start.
    pub fn installed(game: &Game, state: &AppState) -> Self {
        let details = Details::Installed {
            size: state.installed_of(game.id).map(|installed| installed.size),
            last_played: state.last_played(game.id),
        };
        Self {
            play: Some(Played::Game(game.id)),
            ..Self::new(
                ("game", game.id as u64).into(),
                game,
                game.data.platform.clone(),
                details,
            )
        }
    }

    /// A game Steam has installed that the account has and the catalogue has not. It takes the
    /// shape of those of the catalogue, which it stands among.
    pub fn installed_app(game: &PlatformGame, installed: &Installed) -> Self {
        Self {
            key: SharedString::from(format!("app-{}", installed.app_id)).into(),
            opens: Opens::Wish(Box::new(game.clone())),
            shape: Shape::Portrait,
            title: game.name.clone(),
            developer: None,
            cover_url: game.cover().map(str::to_owned),
            cover_explicit: game.cover_explicit(),
            system: None,
            discount: None,
            details: Details::Installed {
                size: Some(installed.size),
                last_played: installed.last_played.or(game.last_played_at),
            },
            menu: TileMenu::account(game.platform, game.external_id.clone(), game.game_id),
            play: Some(Played::App(installed.app_id)),
        }
    }

    /// For a line where tiles of several shapes meet.
    pub fn shaped(self, shape: Shape) -> Self {
        Self { shape, ..self }
    }

    fn unfinished(game: &Game, about: About, state: &AppState) -> Self {
        let details = Details::Catalogued {
            about,
            released: game.data.release_date,
        };
        Self {
            discount: state.discount(game),
            ..Self::new(
                ("game", game.id as u64).into(),
                game,
                game.data.platform.clone(),
                details,
            )
        }
    }
}

/// Where a game of a store leads, and what its menu offers: to its page in the catalogue when it is
/// there, to the account that wishes for it, and to its page on the store when it is nowhere.
fn way_to(item: &StoreItem, state: &AppState) -> (Opens, TileMenu) {
    let library = &state.library;
    let account = (library.platform_games.iter())
        .find(|known| known.platform == item.store.platform() && known.external_id == item.id);
    let app = item.steam_app_id();
    let catalogued = (library.games.iter())
        .find(|known| app.is_some() && known.data.steam_app_id == app)
        .map(|known| known.id)
        .or_else(|| account?.game_id);
    let opens = match (catalogued, account) {
        (Some(id), _) => Opens::Game(id),
        // Adding it links it there.
        (None, Some(account)) => Opens::Wish(Box::new(account.clone())),
        (None, None) => Opens::Store(Box::new(item.clone())),
    };
    (opens, catalogued.map(TileMenu::game).unwrap_or_default())
}

/// Width of a screen without its padding.
pub fn content_width(window: &Window) -> Pixels {
    page_width(window) - PAGE_PADDING * 2.
}

/// How many cards fit side by side, and how wide they get to fill the line.
pub fn columns(shape: Shape, window: &Window) -> (usize, Pixels) {
    let available = content_width(window);
    let count = ((available + GRID_GAP) / (shape.min_card_width() + GRID_GAP))
        .floor()
        .max(1.);
    let width = (available + GRID_GAP) / count - GRID_GAP;
    (count as usize, width.floor())
}

/// Tiles shown together have the same shape.
fn shape_of(tiles: &[Tile]) -> Shape {
    tiles.first().map_or(Shape::Portrait, |tile| tile.shape)
}

fn card_height(shape: Shape, width: Pixels) -> Pixels {
    shape.height(width) + CARD_GAP + CARD_NAME + CARD_DETAILS
}

/// Width of the picture in a row of a list.
fn row_picture(shape: Shape) -> Pixels {
    match shape {
        Shape::Portrait => LIST_COVER,
        other => other.row_width(),
    }
}

fn row_height(shape: Shape) -> Pixels {
    let picture = shape.height(row_picture(shape));
    picture.max(ROW_TEXT) + ROW_PADDING * 2. + theme::HAIRLINE
}

/// For a few tiles: every one is built. A [`page`] takes any number.
pub fn render(tiles: Vec<Tile>, window: &Window, cx: &mut App) -> Div {
    match AppState::get(cx).config.layout {
        Layout::Grid => {
            let (_, width) = columns(shape_of(&tiles), window);
            let cards: Vec<_> = tiles
                .into_iter()
                .map(|tile| card(tile, width, cx))
                .collect();
            h_flex()
                .flex_none()
                .flex_wrap()
                .items_start()
                .gap_x(GRID_GAP)
                .gap_y(LINE_GAP)
                .children(cards)
        }
        Layout::List => {
            let heading = tiles.first().map(|tile| list_heading(&tile.details));
            let rows: Vec<_> = tiles.into_iter().map(|tile| row(tile, cx)).collect();
            v_flex().flex_none().children(heading).children(rows)
        }
    }
}

/// How many tiles fill `lines` lines of cards, or the rows that take about as much room.
pub fn tiles_in(lines: usize, shape: Shape, window: &Window, cx: &App) -> usize {
    match AppState::get(cx).config.layout {
        Layout::Grid => lines * columns(shape, window).0,
        Layout::List => lines * 3,
    }
}

/// Tiles under a title of their own, in a [`page`].
pub struct Group {
    /// None where the title of the page says it already.
    pub title: Option<SharedString>,
    pub tiles: Vec<Tile>,
}

impl Group {
    pub fn untitled(tiles: Vec<Tile>) -> Self {
        Self { title: None, tiles }
    }
}

/// What takes the width of a [`page`], one under the other.
#[derive(Debug, Clone, PartialEq)]
enum Line {
    /// The title of a group and how many tiles it has.
    Title(SharedString, usize),
    /// The names of the columns, for the tile that tells which they are.
    Columns(usize),
    Cards(Range<usize>),
    Row(usize),
    /// The last, with nothing in it. The list measures one line apart from those on screen, and this
    /// one costs nothing.
    End,
}

/// The lines of groups with as many tiles each, where the tiles are numbered through all of them.
/// Each comes with the space to leave under it.
fn lines(groups: &[(Option<SharedString>, usize)], columns: Option<usize>) -> Vec<(Line, Pixels)> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (title, count) in groups {
        let end = start + count;
        if let Some(title) = title {
            lines.push((Line::Title(title.clone(), *count), TITLE_GAP));
        }
        match columns {
            Some(columns) => lines.extend((start..end).step_by(columns).map(|first| {
                let cards = first..(first + columns).min(end);
                (Line::Cards(cards), LINE_GAP)
            })),
            None => {
                // Alone, they stay in sight over the list instead.
                if title.is_some() {
                    lines.push((Line::Columns(start), px(0.)));
                }
                lines.extend((start..end).map(|index| (Line::Row(index), px(0.))));
            }
        }
        if let Some((_, gap)) = lines.last_mut() {
            *gap = GROUP_GAP;
        }
        start = end;
    }
    lines.push((Line::End, px(0.)));
    lines
}

/// Whole groups of tiles, however many: only those in sight are built. It brings its own scrolling
/// and padding. `view` is the screen it is on.
pub fn page<V: Render>(
    view: Entity<V>,
    groups: Vec<Group>,
    scroll: &VirtualListScrollHandle,
    window: &Window,
    cx: &App,
) -> Div {
    let counts: Vec<_> = (groups.iter())
        .map(|group| (group.title.clone(), group.tiles.len()))
        .collect();
    let tiles: Vec<Tile> = groups.into_iter().flat_map(|group| group.tiles).collect();
    let shape = shape_of(&tiles);
    let layout = AppState::get(cx).config.layout;
    let (columns, width) = columns(shape, window);
    let lines = lines(&counts, (layout == Layout::Grid).then_some(columns));
    let heading = (layout == Layout::List && counts.iter().all(|(title, _)| title.is_none()))
        .then(|| tiles.first().map(|tile| list_heading(&tile.details)))
        .flatten();
    let heights = lines.iter().map(|(line, gap)| {
        let height = match line {
            Line::Title(..) => theme::SUBHEADING.line,
            Line::Columns(_) => LIST_HEADING,
            Line::Cards(_) => card_height(shape, width),
            Line::Row(_) => row_height(shape),
            Line::End => px(0.),
        };
        // The list gives every line the width there is.
        size(px(0.), height + *gap)
    });
    let heights = Rc::new(heights.collect::<Vec<_>>());
    let end = lines.len() - 1;
    let list = v_virtual_list(view, "tiles", heights, move |_, range, _, cx| {
        (lines[range].iter())
            .map(|(line, _)| {
                let frame = div().w_full().px(PAGE_PADDING);
                match line {
                    Line::Title(title, count) => {
                        frame.child(group_heading(None, title.clone(), *count))
                    }
                    Line::Columns(first) => frame.child(list_heading(&tiles[*first].details)),
                    Line::Cards(range) => {
                        let cards: Vec<_> = (tiles[range.clone()].iter())
                            .map(|tile| card(tile.clone(), width, cx))
                            .collect();
                        frame.child(h_flex().items_start().gap(GRID_GAP).children(cards))
                    }
                    Line::Row(index) => frame.child(row(tiles[*index].clone(), cx)),
                    Line::End => frame,
                }
            })
            .collect()
    })
    .with_item_to_measure_index(end)
    .track_scroll(scroll);
    v_flex()
        .flex_1()
        .min_h_0()
        .children(heading.map(|heading| div().flex_none().px(PAGE_PADDING).child(heading)))
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(list)
                .vertical_scrollbar(scroll),
        )
}

/// How a section lays its tiles out, all on the same columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    /// This many lines of cards.
    Lines(usize),
    /// The first one as large as four, and two lines of cards beside it.
    Spotlight,
    /// Compact, side by side, for games whose art matters less than their names and dates.
    Rows,
}

/// Lines of a section of [`Display::Rows`].
const ROWS: usize = 4;
const ROW_ART: Pixels = px(124.);

impl Display {
    /// This one, or a plainer one when the window is narrow or the tiles are few.
    pub fn fitted(self, tiles: usize, shape: Shape, window: &Window) -> Self {
        let (count, _) = columns(shape, window);
        match self {
            // It takes two columns, and beside it at least one is full.
            Self::Spotlight if count < 3 || tiles < 3 => Self::Lines(2),
            other => other,
        }
    }

    /// How many tiles it shows at once.
    pub fn capacity(self, shape: Shape, window: &Window) -> usize {
        let (count, _) = columns(shape, window);
        match self {
            Self::Lines(lines) => lines * count,
            Self::Spotlight => 1 + (count - 2) * 2,
            Self::Rows => ROWS * row_columns(count),
        }
    }

    /// How it looks while its games load: [`Self::render`] laid out with blocks, at the same sizes,
    /// so nothing moves when they come.
    pub fn waiting(self, shape: Shape, window: &Window) -> Div {
        let (count, width) = columns(shape, window);
        let tiles = self.capacity(shape, window);
        match self {
            Self::Lines(_) => h_flex()
                .flex_none()
                .items_start()
                .flex_wrap()
                .gap_x(GRID_GAP)
                .gap_y(LINE_GAP)
                .children((0..tiles).map(|_| waiting_card(shape, width))),
            Self::Spotlight => div()
                .flex()
                .flex_none()
                .items_stretch()
                .gap(GRID_GAP)
                .child(waiting_feature(shape, width * 2. + GRID_GAP))
                .child(
                    h_flex()
                        .flex_none()
                        .w((width + GRID_GAP) * (count - 2) as f32 - GRID_GAP)
                        .flex_wrap()
                        .items_start()
                        .gap_x(GRID_GAP)
                        .gap_y(LINE_GAP)
                        .children((1..tiles).map(|_| waiting_card(shape, width))),
                ),
            Self::Rows => {
                let columns = row_columns(count) as f32;
                let width = ((content_width(window) + GRID_GAP) / columns - GRID_GAP).floor();
                h_flex()
                    .flex_none()
                    .flex_wrap()
                    .gap_x(GRID_GAP)
                    .gap_y_2()
                    .children((0..tiles).map(|_| waiting_compact(shape, width)))
            }
        }
    }

    /// Give it at most as many as [`Self::capacity`] says.
    pub fn render(self, tiles: Vec<Tile>, window: &Window, cx: &mut App) -> Div {
        match self {
            Self::Lines(_) => line(tiles, window, cx).flex_wrap().gap_y(LINE_GAP),
            Self::Spotlight => spotlight(tiles, window, cx),
            Self::Rows => {
                let columns = row_columns(columns(shape_of(&tiles), window).0) as f32;
                let width = ((content_width(window) + GRID_GAP) / columns - GRID_GAP).floor();
                let rows: Vec<_> = tiles
                    .into_iter()
                    .map(|tile| compact(tile, width, cx))
                    .collect();
                h_flex()
                    .flex_none()
                    .flex_wrap()
                    .gap_x(GRID_GAP)
                    .gap_y_2()
                    .children(rows)
            }
        }
    }
}

/// A line of text of `height` while it loads: a block of `width`, as tall as `text` is.
fn waiting_text(height: Pixels, width: Pixels, text: Pixels) -> Div {
    h_flex().h(height).child(placeholder().w(width).h(text))
}

/// [`card`] while it loads.
fn waiting_card(shape: Shape, width: Pixels) -> Div {
    v_flex()
        .flex_none()
        .w(width)
        .gap(CARD_GAP)
        .child(
            placeholder()
                .w(width)
                .h(shape.height(width))
                .rounded(theme::RADIUS),
        )
        .child(
            v_flex()
                .child(waiting_text(CARD_NAME, width * 0.7, px(12.)))
                .child(waiting_text(CARD_DETAILS, width * 0.4, px(10.))),
        )
}

/// [`feature`] while it loads.
fn waiting_feature(shape: Shape, width: Pixels) -> Div {
    let inner = width - theme::HAIRLINE * 2.;
    v_flex()
        .flex_none()
        .w(width)
        .rounded(theme::RADIUS_LG)
        .border_1()
        .border_color(color(theme::BORDER))
        .bg(color(theme::SURFACE))
        .child(
            placeholder()
                .w(inner)
                .h(shape.height(inner))
                .rounded(theme::RADIUS),
        )
        .child(
            v_flex()
                .flex_1()
                .justify_center()
                .px_5()
                .py_3()
                .gap_1()
                .child(waiting_text(theme::SECTION.line, inner * 0.55, px(16.)))
                .child(waiting_text(CARD_DETAILS, inner * 0.25, px(12.))),
        )
}

/// [`compact`] while it loads.
fn waiting_compact(shape: Shape, width: Pixels) -> Div {
    h_flex()
        .flex_none()
        .w(width)
        .p_2()
        .gap_4()
        .rounded(theme::RADIUS_LG)
        .bg(color(theme::SURFACE))
        .child(
            placeholder()
                .flex_none()
                .w(ROW_ART)
                .h(shape.height(ROW_ART))
                .rounded(theme::RADIUS),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(waiting_text(CARD_NAME, px(150.), px(12.)))
                .child(waiting_text(CARD_DETAILS, px(90.), px(10.))),
        )
}

/// A compact row is as wide as two cards.
fn row_columns(cards: usize) -> usize {
    (cards / 2).max(1)
}

fn spotlight(tiles: Vec<Tile>, window: &Window, cx: &mut App) -> Div {
    let (count, width) = columns(shape_of(&tiles), window);
    let mut tiles = tiles.into_iter();
    let first = tiles
        .next()
        .map(|tile| feature(tile, width * 2. + GRID_GAP, cx));
    let cards: Vec<_> = tiles.map(|tile| card(tile, width, cx)).collect();
    let beside = (count - 2) as f32;
    div()
        .flex()
        .flex_none()
        // The large one is as tall as the two lines.
        .items_stretch()
        .gap(GRID_GAP)
        .children(first)
        .child(
            h_flex()
                .flex_none()
                .w((width + GRID_GAP) * beside - GRID_GAP)
                .flex_wrap()
                .items_start()
                .gap_x(GRID_GAP)
                .gap_y(LINE_GAP)
                .children(cards),
        )
}

/// A game with room to stand out: its art, and under it the name and the price in large.
fn feature(tile: Tile, width: Pixels, cx: &mut App) -> AnyElement {
    let menu = tile.menu.clone();
    let image = artwork(
        &tile.title,
        tile.cover_url.as_deref(),
        tile.cover_explicit,
        tile.shape,
        // Inside the border.
        width - theme::HAIRLINE * 2.,
        cx,
    );
    let details = h_flex()
        .h(CARD_DETAILS)
        .gap_2()
        .text_color(color(theme::MUTED))
        .children(
            tile.discount
                .map(|percent| discount_badge(percent).text_step(theme::CAPTION)),
        );
    menu.on(tile.key.clone(), move |is_open| {
        v_flex()
            .id(tile.key)
            .flex_none()
            .w(width)
            .rounded(theme::RADIUS_LG)
            .border_1()
            .border_color(color(theme::BORDER))
            .bg(color(theme::SURFACE))
            .cursor_pointer()
            .hover(|this| this.border_color(color(theme::ACCENT)))
            .on_click(move |_, window, cx| tile.opens.open(window, cx))
            .child(image)
            .child(
                v_flex()
                    .flex_1()
                    .justify_center()
                    .px_5()
                    .py_3()
                    .gap_1()
                    .child(
                        div()
                            .text_step(theme::SECTION)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .truncate()
                            .child(tile.title),
                    )
                    .child(caption(details, tile.details, tile.system)),
            )
            .when(is_open, |this| this.border_color(color(theme::ACCENT)))
    })
}

/// A small banner with the name and the details beside it.
fn compact(tile: Tile, width: Pixels, cx: &mut App) -> AnyElement {
    let menu = tile.menu.clone();
    let image = artwork(
        &tile.title,
        tile.cover_url.as_deref(),
        tile.cover_explicit,
        tile.shape,
        ROW_ART,
        cx,
    );
    // Lines of a known height, as [`waiting_compact`] draws them.
    let details = h_flex()
        .h(CARD_DETAILS)
        .gap_2()
        .text_step(theme::LABEL)
        .text_color(color(theme::MUTED));
    menu.on(tile.key.clone(), move |is_open| {
        h_flex()
            .id(tile.key)
            .flex_none()
            .w(width)
            .p_2()
            .gap_4()
            .rounded(theme::RADIUS_LG)
            .bg(color(theme::SURFACE))
            .cursor_pointer()
            .hover(|this| this.bg(color(theme::RAISED)))
            .on_click(move |_, window, cx| tile.opens.open(window, cx))
            .child(image)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .h(CARD_NAME)
                            .line_height(CARD_NAME)
                            .text_step(theme::CAPTION)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .truncate()
                            .child(tile.title),
                    )
                    .child(caption(details, tile.details, tile.system)),
            )
            .children(tile.discount.map(|percent| discount_badge(percent).mr_2()))
            .when(is_open, |this| this.bg(color(theme::RAISED)))
    })
}

/// Tiles side by side, always as cards. Give it at most as many as `columns` says.
fn line(tiles: Vec<Tile>, window: &Window, cx: &mut App) -> Div {
    let (_, width) = columns(shape_of(&tiles), window);
    let cards: Vec<_> = tiles
        .into_iter()
        .map(|tile| card(tile, width, cx))
        .collect();
    h_flex()
        .flex_none()
        .items_start()
        .gap(GRID_GAP)
        .children(cards)
}

fn card(tile: Tile, width: Pixels, cx: &mut App) -> impl IntoElement + use<> {
    let menu = tile.menu.clone();
    let play = tile.play;
    // The button says it already.
    let installed = is_installed(&tile, cx) && play.is_none();
    let play = play.map(|game| play_button_small("play", game, cx));
    let image = artwork(
        &tile.title,
        tile.cover_url.as_deref(),
        tile.cover_explicit,
        tile.shape,
        width,
        cx,
    );
    // On the cover: the line below has no room left for it on the narrowest cards.
    let badge = match tile.details {
        Details::Finished { time, .. } => replay(time),
        Details::Catalogued { .. }
        | Details::Wished { .. }
        | Details::Upcoming { .. }
        | Details::Installed { .. }
        | Details::ForSale { .. }
        | Details::Recommended { .. }
        | Details::Trending { .. } => tile.discount.map(discount_badge),
    };
    let details = h_flex()
        .h(CARD_DETAILS)
        .gap_2()
        .text_step(theme::LABEL)
        .text_color(color(theme::MUTED));
    let details = caption(details, tile.details, tile.system);
    let outline = move |is_open| match is_open {
        true => color(theme::ACCENT),
        false => transparent_black(),
    };
    menu.on(tile.key.clone(), move |is_open| {
        v_flex()
            .id(tile.key)
            .group("tile")
            .w(width)
            .gap(CARD_GAP)
            .cursor_pointer()
            .on_click(move |_, window, cx| tile.opens.open(window, cx))
            .child(
                div()
                    .relative()
                    .child(image)
                    .children(badge.map(|badge| badge.absolute().top_2().left_2()))
                    .children(
                        installed
                            .then(|| installed_badge("installed").absolute().top_2().right_2()),
                    )
                    .children(play.map(|play| div().absolute().bottom_2().right_2().child(play)))
                    // Drawn over the image, so it does not change size when the outline shows up.
                    .child(
                        div()
                            // Without an id GPUI never repaints it when the pointer leaves.
                            .id("outline")
                            .absolute()
                            .inset_0()
                            .rounded(theme::RADIUS)
                            .border_2()
                            .border_color(outline(is_open))
                            .group_hover("tile", |this| this.border_color(color(theme::ACCENT))),
                    ),
            )
            .child(
                v_flex()
                    .child(
                        div()
                            .h(CARD_NAME)
                            .line_height(CARD_NAME)
                            .text_step(theme::CAPTION)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .truncate()
                            .child(tile.title),
                    )
                    .child(details),
            )
    })
}

/// What is said under the name of a game, added to `line`.
fn caption(line: Div, details: Details, system: Option<String>) -> Div {
    match details {
        Details::Finished { on, rating, .. } => line
            .children(on.map(format::short_date))
            .children(system.map(system_tag))
            .child(div().flex_1())
            .children(rating.map(rating_badge)),
        Details::Catalogued { about, .. } => line
            .children(about_badge(about))
            .children(system.map(system_tag)),
        Details::Wished { price, since } => line
            // The day is worth the little room there is only when there is no price.
            .children(match (price, since) {
                (Some(price), _) => Some(price),
                (None, since) => since.map(|date| format!("Desde {}", format::date(date))),
            })
            .children(system.map(system_tag)),
        Details::Upcoming { release, price } => line
            .child(release_badge(release))
            .child(div().flex_1())
            .children(price),
        Details::ForSale {
            was,
            price,
            release,
        } => line
            .children(release.map(release_badge))
            .children(was.map(|was| div().line_through().child(was)))
            .children(price.map(|price| {
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(theme::STRONG))
                    .child(price)
            })),
        Details::Recommended { because } => {
            line.children(because.map(|because| div().truncate().child(because)))
        }
        Details::Trending { players, minutes } => line
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .text_color(color(theme::TEXT))
                    .child(Icon::new(IconName::Users).size_3())
                    .child(format::count(players, "amigo", "amigos")),
            )
            .child(div().flex_1())
            .child(format::playtime(minutes)),
        Details::Installed { size, last_played } => line
            .children(size.map(format::bytes))
            .child(div().flex_1())
            .children(last_played.map(|date| format::short_date(local_day(date)))),
    }
}

fn local_day(moment: DateTime<Utc>) -> NaiveDate {
    moment.with_timezone(&Local).date_naive()
}

/// Only a game of the catalogue: the others have no page that offers to play them.
fn is_installed(tile: &Tile, cx: &App) -> bool {
    matches!(tile.opens, Opens::Game(id) if AppState::get(cx).can_play(id))
}

fn replay(time: usize) -> Option<Div> {
    (time > 1).then(|| tag(format!("{time}ª vez")).text_color(color(theme::ACCENT)))
}

fn release_badge(release: String) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .text_color(color(theme::TEXT))
        .child(Icon::new(IconName::Calendar).size_3())
        .child(release)
}

fn about_badge(about: About) -> Option<Div> {
    match about {
        About::Status(status) => status.map(status_badge),
        About::Time(time) => time.map(|time| {
            h_flex()
                .flex_none()
                .gap_1()
                .child(Icon::new(IconName::Clock).size_3())
                .child(time)
        }),
    }
}

fn list_heading(details: &Details) -> impl IntoElement + use<> {
    let names = match details {
        Details::Finished { .. } => ["Plataforma", "Terminado em", "Duração", "Nota"],
        Details::Catalogued { about, .. } => {
            let about = match about {
                About::Status(_) => "Situação",
                About::Time(_) => "Tempo para zerar",
            };
            ["Plataforma", about, "Lançamento", ""]
        }
        Details::Wished { .. } => ["Plataforma", "Preço", "Desejado desde", ""],
        Details::Upcoming { .. } => ["Plataforma", "Lançamento", "Preço", ""],
        Details::ForSale { .. } => ["Plataforma", "Preço", "Lançamento", ""],
        Details::Recommended { .. } => ["Plataforma", "Por quê", "", ""],
        Details::Trending { .. } => ["Plataforma", "Amigos", "Em duas semanas", ""],
        // The last, a space, keeps the column of the button.
        Details::Installed { .. } => ["Plataforma", "Tamanho", "Jogado em", " "],
    };
    h_flex()
        .h(LIST_HEADING)
        .px_3()
        .pb_2()
        .gap_4()
        .border_b_1()
        .border_color(color(theme::BORDER))
        .text_step(theme::LABEL)
        .text_color(color(theme::MUTED))
        .child(div().flex_1().child("Jogo"))
        .children(
            names
                .into_iter()
                .filter(|name| !name.is_empty())
                .map(|name| div().flex_none().w(COLUMN).child(name)),
        )
}

fn row(tile: Tile, cx: &mut App) -> impl IntoElement + use<> {
    let menu = tile.menu.clone();
    let play = tile.play;
    let installed = is_installed(&tile, cx) && play.is_none();
    let cell = || {
        h_flex()
            .flex_none()
            .w(COLUMN)
            .text_step(theme::CAPTION)
            .text_color(color(theme::MUTED))
    };
    let height = row_height(tile.shape);
    let play = play.map(|game| play_button_small("play", game, cx));
    let image = artwork(
        &tile.title,
        tile.cover_url.as_deref(),
        tile.cover_explicit,
        tile.shape,
        row_picture(tile.shape),
        cx,
    );
    menu.on(tile.key.clone(), move |is_open| {
        h_flex()
            .id(tile.key)
            .h(height)
            .px_3()
            .gap_4()
            .border_b_1()
            .border_color(color(theme::BORDER))
            .cursor_pointer()
            .hover(|this| this.bg(color(theme::SURFACE)))
            .on_click(move |_, window, cx| tile.opens.open(window, cx))
            .child(
                h_flex().flex_1().min_w_0().gap_4().child(image).child(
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
                                        .child(tile.title),
                                )
                                .children(installed.then(|| installed_badge("installed"))),
                        )
                        .children(tile.developer.map(|developer| {
                            div()
                                .truncate()
                                .text_step(theme::LABEL)
                                .text_color(color(theme::MUTED))
                                .child(developer)
                        })),
                ),
            )
            .child(
                cell()
                    .gap_2()
                    .children(tile.system.map(system_tag))
                    .children(tile.discount.map(discount_badge))
                    .children(match tile.details {
                        Details::Finished { time, .. } => replay(time),
                        Details::Catalogued { .. }
                        | Details::Wished { .. }
                        | Details::Upcoming { .. }
                        | Details::Installed { .. }
                        | Details::ForSale { .. }
                        | Details::Recommended { .. }
                        | Details::Trending { .. } => None,
                    }),
            )
            .map(|this| match tile.details {
                Details::Finished {
                    on, days, rating, ..
                } => this
                    .child(cell().children(on.map(format::date)))
                    .child(cell().children(days.map(format::days)))
                    .child(cell().children(rating.map(|rating| stars(rating, px(14.))))),
                Details::Catalogued { about, released } => this
                    .child(cell().children(about_badge(about)))
                    .child(cell().children(released.map(format::date))),
                Details::Wished { price, since } => this
                    .child(cell().children(price))
                    .child(cell().children(since.map(format::date))),
                Details::Upcoming { release, price } => this
                    .child(cell().text_color(color(theme::TEXT)).child(release))
                    .child(cell().children(price)),
                Details::Trending { players, minutes } => this
                    .child(cell().child(format::count(players, "amigo", "amigos")))
                    .child(cell().child(format::playtime(minutes))),
                Details::Installed { size, last_played } => this
                    .child(cell().children(size.map(format::bytes)))
                    .child(cell().children(last_played.map(|date| format::date(local_day(date)))))
                    .child(cell().children(play)),
                Details::ForSale { price, release, .. } => this
                    .child(cell().children(price))
                    .child(cell().children(release)),
                Details::Recommended { because } => this
                    .child(cell().children(
                        because.map(|because| div().min_w_0().truncate().child(because)),
                    )),
            })
            .when(is_open, |this| this.bg(color(theme::SURFACE)))
    })
}

/// The shape of a screen of covers while the catalogue loads, so it does not pop in.
pub fn skeleton(window: &Window) -> Div {
    let (count, width) = columns(Shape::Portrait, window);
    let card = move |_| waiting_card(Shape::Portrait, width);
    v_flex()
        .size_full()
        .overflow_hidden()
        .px(PAGE_PADDING)
        .pt_6()
        .gap_5()
        .child(
            v_flex()
                .gap_2()
                .child(placeholder().w(px(200.)).h(px(30.)))
                .child(placeholder().w(px(340.))),
        )
        .child(
            h_flex()
                .flex_wrap()
                .gap_x(GRID_GAP)
                .gap_y(LINE_GAP)
                .children((0..count * 3).map(card)),
        )
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{GROUP_GAP, LINE_GAP, Line, TITLE_GAP, lines};

    #[test]
    fn lays_groups_out_in_lines_of_cards() {
        let groups = [(Some("2026".into()), 3), (Some("2025".into()), 2)];
        assert_eq!(
            lines(&groups, Some(2)),
            [
                (Line::Title("2026".into(), 3), TITLE_GAP),
                (Line::Cards(0..2), LINE_GAP),
                (Line::Cards(2..3), GROUP_GAP),
                (Line::Title("2025".into(), 2), TITLE_GAP),
                (Line::Cards(3..5), GROUP_GAP),
                (Line::End, px(0.)),
            ]
        );
    }

    #[test]
    fn a_list_names_its_columns_under_each_title() {
        assert_eq!(
            lines(&[(Some("2026".into()), 2)], None),
            [
                (Line::Title("2026".into(), 2), TITLE_GAP),
                (Line::Columns(0), px(0.)),
                (Line::Row(0), px(0.)),
                (Line::Row(1), GROUP_GAP),
                (Line::End, px(0.)),
            ]
        );
        assert_eq!(
            lines(&[(None, 1)], None),
            [(Line::Row(0), GROUP_GAP), (Line::End, px(0.))]
        );
    }
}
