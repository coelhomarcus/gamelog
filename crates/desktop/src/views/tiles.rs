//! Games as a grid of covers or as a list.

use std::{ops::Range, rc::Rc};

use chrono::{Local, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, VirtualListScrollHandle, h_flex, scroll::ScrollableElement as _, v_flex, v_virtual_list,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    FinishedEntry, Game, GameStatus, Platform, PlatformGame, Release, StoreItem, TrendingGame,
};

use crate::{
    config::Layout,
    format,
    nav::{Route, Tab},
    owned,
    playing::Played,
    shell::page_width,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::{tile_menu::TileMenu, wish_dialog, wishlist::Wish},
    widgets::{
        Shape, artwork, discount_badge, group_heading, installed_badge, placeholder, platform_icon,
        platform_tag, play_button_small, stars, status_badge, system_tag, tag,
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
/// Between the covers of a [`wall`], and from a cover to what is said under it.
const WALL_GAP: Pixels = px(14.);
const WALL_LINE_GAP: Pixels = px(16.);
const WALL_NOTE_GAP: Pixels = px(6.);
/// The stars under a cover.
const WALL_STAR: Pixels = px(13.);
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
    /// A game of a store that is in none of the accounts.
    Store(Box<StoreItem>),
}

impl Opens {
    pub fn wish(wish: &Wish) -> Self {
        match (wish.game, wish.copies.first()) {
            (None, Some(copy)) => Self::Wish(Box::new((*copy).clone())),
            (game, _) => Self::Game(game.map(|game| game.id).unwrap_or_default()),
        }
    }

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
    /// A game of the backlog, where the status goes without saying.
    ToPlay {
        /// How long the story takes.
        time: Option<String>,
        released: Option<NaiveDate>,
    },
    /// A game of the diary and where the user stands with it.
    Standing {
        status: Option<GameStatus>,
        /// When it was last finished and the rating it got.
        finish: Option<(Option<NaiveDate>, Option<u8>)>,
        played: Option<NaiveDate>,
        /// The shelf it is on is not the one on screen, so its cover says which.
        is_named: bool,
    },
    Wished {
        price: Option<String>,
        /// Before the discount, when there is one.
        was: Option<String>,
        /// For one not out yet, as precise as the store says.
        release: Option<String>,
        /// When it was first wished for, where that is known.
        since: Option<NaiveDate>,
        /// The accounts on whose wishlist it is. None when only the catalogue wishes for it.
        on: Vec<Platform>,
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
        /// The user has it already, which a search of the store also shows.
        bought: bool,
    },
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

    /// A game of the diary, with the last time it was finished. `is_named`: its cover says where the
    /// user stands with it.
    pub fn standing(
        game: &Game,
        finish: Option<&FinishedEntry>,
        is_named: bool,
        state: &AppState,
    ) -> Self {
        let played = state.last_played(game.id);
        let details = Details::Standing {
            status: game.data.status,
            finish: finish.map(|entry| (entry.data.finished_on, entry.data.rating)),
            played: played.map(|at| at.with_timezone(&Local).date_naive()),
            is_named,
        };
        let key = ("game", game.id as u64).into();
        Self::new(key, game, game.data.platform.clone(), details)
    }

    /// A game of the backlog.
    pub fn to_play(game: &Game, state: &AppState) -> Self {
        let time = game.time_to_beat.as_ref().and_then(|time| time.main);
        let details = Details::ToPlay {
            time: time.map(format::hours),
            released: game.data.release_date,
        };
        let key = ("game", game.id as u64).into();
        Self {
            discount: state.discount(game),
            ..Self::new(key, game, game.data.platform.clone(), details)
        }
    }

    /// A wished game, with the wishlists it is on.
    pub fn wished(wish: &Wish, today: NaiveDate, state: &AppState) -> Self {
        let price = wish.price(state);
        let discount = wish.discount(state);
        let mut on: Vec<Platform> = wish.copies.iter().map(|copy| copy.platform).collect();
        on.dedup();
        let id = wish.game.map(|game| game.id);
        let (cover_url, cover_explicit) = wish.cover();
        let key = match wish.copies.first() {
            Some(copy) => format!("wish-{}-{}", copy.platform.as_str(), copy.external_id),
            None => format!("wish-{}", id.unwrap_or_default()),
        };
        Self {
            key: SharedString::from(key).into(),
            opens: Opens::wish(wish),
            // Most are covers of Steam, whose titles are often at the very top.
            shape: Shape::Tall,
            title: wish.title().to_owned(),
            developer: wish.game.and_then(|game| game.data.developer.clone()),
            cover_url: cover_url.map(str::to_owned),
            cover_explicit,
            system: None,
            discount,
            details: Details::Wished {
                price: price.map(|price| price.current_formatted.clone()),
                was: (price.filter(|_| discount.is_some()))
                    .map(|price| price.initial_formatted.clone()),
                release: wish.coming(today).map(coming),
                since: (wish.since()).map(|at| at.with_timezone(&Local).date_naive()),
                on,
            },
            menu: TileMenu::wished(id, &wish.copies),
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
                release: item.upcoming.map(coming),
                bought: false,
            },
            menu,
            play: None,
        }
    }

    /// A game of a store the user bought there, as `account` has it: it leads to that game, and says
    /// it was bought where the price would be.
    pub fn bought(item: &StoreItem, account: Option<&PlatformGame>, state: &AppState) -> Self {
        let mut tile = Self::for_sale(item, state);
        if let Some(account) = account {
            tile.opens = match account.game_id {
                Some(id) => Opens::Game(id),
                None => Opens::Wish(Box::new(account.clone())),
            };
            tile.menu = account.game_id.map(TileMenu::game).unwrap_or_default();
        }
        tile.discount = None;
        tile.details = Details::ForSale {
            was: None,
            price: Some("Comprado".to_owned()),
            release: None,
            bought: true,
        };
        tile
    }
}

/// When a game not out yet comes out, as precisely as the store says.
fn coming(release: Release) -> String {
    match release.date {
        Some(_) => format::release(release),
        None => "Em breve".to_owned(),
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

/// Tiles under a title of their own, in a [`wall`].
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

/// What takes the width of a [`wall`], one under the other.
#[derive(Debug, Clone, PartialEq)]
enum Line {
    Head,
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
/// Each comes with the space to leave under it. Without `columns` they are a list.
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
                (Line::Cards(cards), WALL_LINE_GAP)
            })),
            None => {
                lines.push((Line::Columns(start), px(0.)));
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

/// What a [`wall`] has over its covers, which scrolls with them.
pub struct Head<V> {
    pub height: Pixels,
    /// To the covers.
    pub gap: Pixels,
    #[allow(clippy::type_complexity)]
    pub draw: Box<dyn Fn(&mut V, &mut Context<V>) -> AnyElement>,
}

/// How many covers of a [`wall`] fit side by side, and how wide. They grow with the window, so that
/// a large screen shows larger ones and not only more.
fn wall_columns(window: &Window) -> (usize, Pixels) {
    let room = window.viewport_size().width - PAGE_PADDING * 2.;
    let narrowest = (room * 0.105).clamp(px(128.), px(168.));
    let columns = ((room + WALL_GAP) / (narrowest + WALL_GAP)).floor().max(1.);
    let width = (room + WALL_GAP) / columns - WALL_GAP;
    (columns as usize, width.floor())
}

/// The covers of a [`wall`] while they load.
pub fn waiting_wall(shape: Shape, window: &Window) -> Div {
    let (columns, width) = wall_columns(window);
    let height = shape.height(width);
    h_flex()
        .flex_wrap()
        .gap_x(WALL_GAP)
        .gap_y(WALL_LINE_GAP)
        .children((0..columns * 4).map(|_| {
            v_flex()
                .flex_none()
                .gap(WALL_NOTE_GAP)
                .child(placeholder().w(width).h(height).rounded(theme::RADIUS))
                .child(waiting_text(CARD_DETAILS, width * 0.5, px(10.)))
        }))
}

/// Groups of tiles, however many: only those in sight are built. It takes the whole window, with the
/// covers side by side and almost nothing between them: a name only shows under the pointer. What is
/// over them scrolls away with them. `view` is the screen it is on.
pub fn wall<V: Render>(
    view: Entity<V>,
    head: Head<V>,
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
    let (columns, width) = wall_columns(window);
    let is_grid = AppState::get(cx).config.layout == Layout::Grid;
    let mut lines = lines(&counts, is_grid.then_some(columns));
    lines.insert(0, (Line::Head, head.gap));
    let heights = lines.iter().map(|(line, gap)| {
        let height = match line {
            Line::Head => head.height,
            Line::Title(..) => theme::SUBHEADING.line,
            Line::Columns(_) => LIST_HEADING,
            Line::Cards(_) => shape.height(width) + WALL_NOTE_GAP + CARD_DETAILS,
            Line::Row(_) => row_height(shape),
            Line::End => px(0.),
        };
        // The list gives every line the width there is.
        size(px(0.), height + *gap)
    });
    let heights = Rc::new(heights.collect::<Vec<_>>());
    let end = lines.len() - 1;
    let list = v_virtual_list(view, "tiles", heights, move |view, range, _, cx| {
        (lines[range].iter())
            .map(|(line, _)| {
                let frame = div().w_full().px(PAGE_PADDING);
                match line {
                    Line::Head => frame.child((head.draw)(view, cx)),
                    Line::Title(title, count) => {
                        frame.child(group_heading(None, title.clone(), *count))
                    }
                    Line::Columns(first) => frame.child(list_heading(&tiles[*first].details)),
                    Line::Cards(range) => {
                        let cards: Vec<_> = (tiles[range.clone()].iter())
                            .map(|tile| bare_cover(tile.clone(), width, cx))
                            .collect();
                        frame.child(h_flex().items_start().gap(WALL_GAP).children(cards))
                    }
                    Line::Row(index) => frame.child(row(tiles[*index].clone(), cx)),
                    Line::End => frame,
                }
            })
            .collect()
    })
    .with_item_to_measure_index(end)
    .track_scroll(scroll);
    div()
        .relative()
        .size_full()
        .child(list)
        .vertical_scrollbar(scroll)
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

/// A cover of a [`wall`]: the name is for the pointer, and under it only what the user made of it.
fn bare_cover(tile: Tile, width: Pixels, cx: &mut App) -> AnyElement {
    let menu = tile.menu.clone();
    let image = artwork(
        &tile.title,
        tile.cover_url.as_deref(),
        tile.cover_explicit,
        tile.shape,
        width,
        cx,
    );
    let badge = match &tile.details {
        Details::Finished { time, .. } => replay(*time),
        Details::Standing { .. } => None,
        _ => tile.discount.map(discount_badge),
    };
    let more = match &tile.details {
        Details::Finished { on, .. } => on.map(format::date),
        Details::Standing { finish, .. } => finish.and_then(|(on, _)| on).map(format::date),
        // What there is no room for under the cover.
        Details::Wished {
            price,
            was,
            release,
            since,
            ..
        } => (was.as_ref().map(|was| format!("Antes {was}")))
            .or_else(|| price.clone().filter(|_| release.is_some()))
            .or_else(|| since.map(|since| format!("Desde {}", format::date(since)))),
        _ => None,
    };
    let about: Vec<String> = tile.system.into_iter().chain(more).collect();
    let note = note(&tile.details);
    let title = tile.title;
    let shade = color(theme::BACKGROUND);
    menu.on(tile.key.clone(), move |is_open| {
        v_flex()
            .id(tile.key)
            .group("tile")
            .flex_none()
            .w(width)
            .gap(WALL_NOTE_GAP)
            .cursor_pointer()
            .on_click(move |_, window, cx| tile.opens.open(window, cx))
            .child(
                div()
                    .relative()
                    .child(image)
                    .children(badge.map(|badge| badge.absolute().top_2().left_2()))
                    .child(
                        v_flex()
                            // Without an id GPUI never repaints it when the pointer leaves.
                            .id("name")
                            .absolute()
                            .inset_0()
                            .justify_end()
                            .px_2p5()
                            .py_2()
                            .rounded(theme::RADIUS)
                            .border_2()
                            .border_color(color(theme::ACCENT))
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(shade.opacity(0.1), 0.3),
                                linear_color_stop(shade.opacity(0.95), 0.85),
                            ))
                            .when(!is_open, |this| this.invisible())
                            .group_hover("tile", |this| this.visible())
                            .child(
                                div()
                                    .text_step(theme::CAPTION)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(theme::STRONG))
                                    .line_clamp(3)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_step(theme::LABEL)
                                    .text_color(color(theme::TEXT))
                                    .truncate()
                                    .child(about.join(" · ")),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .h(CARD_DETAILS)
                    .text_step(theme::LABEL)
                    .text_color(color(theme::MUTED))
                    .children(note),
            )
    })
}

/// What is said under a cover of a wall: the stars of a finished game or where it stands, and the
/// wishlists of a wished one, with the date it comes out or else its price.
fn note(details: &Details) -> Option<Div> {
    match details {
        Details::Finished { on, rating, .. } => Some(finish_note(*on, *rating)),
        Details::ToPlay { time, .. } => time.clone().map(time_note),
        Details::Standing {
            status,
            finish,
            played,
            is_named,
        } => {
            let status = status.filter(|_| *is_named);
            // A replay going on says more than how the last one went.
            (status.filter(|status| *status == GameStatus::Playing))
                .map(status_badge)
                .or_else(|| finish.map(|(on, rating)| finish_note(on, rating)))
                .or_else(|| status.map(status_badge))
                .or_else(|| played.map(|on| time_note(format::date(on))))
        }
        Details::Wished {
            price, release, on, ..
        } => {
            let logos = (on.iter()).map(|platform| platform_icon(*platform).size_3().flex_none());
            // Better its name than a logo alone.
            let name = match on.as_slice() {
                [platform] => Some(format::platform(*platform).to_owned()),
                _ => None,
            };
            let text = release.clone().or_else(|| price.clone()).or(name);
            Some(h_flex().min_w_0().gap_1p5().children(logos).children(
                text.map(|text| div().truncate().text_color(color(theme::TEXT)).child(text)),
            ))
        }
        Details::ForSale { .. } | Details::Trending { .. } => None,
    }
}

/// The stars it got, or when it was finished for one without any.
fn finish_note(on: Option<NaiveDate>, rating: Option<u8>) -> Div {
    match rating {
        Some(rating) => stars(rating, WALL_STAR),
        None => finished_badge(on.map_or_else(|| "Zerado".to_owned(), format::date)),
    }
}

fn finished_badge(text: String) -> Div {
    h_flex()
        .flex_none()
        .gap_1p5()
        .child(
            Icon::new(IconName::Trophy)
                .size_3()
                .text_color(color(theme::GOLD)),
        )
        .child(text)
}

fn time_note(text: String) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .child(Icon::new(IconName::Clock).size_3())
        .child(text)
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
        Details::ToPlay { .. }
        | Details::Standing { .. }
        | Details::Wished { .. }
        | Details::ForSale { .. }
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
        Details::Finished { .. }
        | Details::ToPlay { .. }
        | Details::Standing { .. }
        | Details::Wished { .. } => line
            .children(note(&details))
            .children(system.map(system_tag)),
        Details::ForSale {
            price: Some(price),
            bought: true,
            ..
        } => line.child(
            h_flex()
                .flex_none()
                .gap_1()
                .text_color(color(theme::SUCCESS))
                .child(Icon::new(IconName::Check).size_3())
                .child(price),
        ),
        Details::ForSale {
            was,
            price,
            release,
            ..
        } => line
            .children(release.map(release_badge))
            .children(was.map(|was| div().line_through().child(was)))
            .children(price.map(|price| {
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(theme::STRONG))
                    .child(price)
            })),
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
    }
}

/// Only a game of the catalogue: the others have no page that offers to play them.
fn is_installed(tile: &Tile, cx: &App) -> bool {
    matches!(tile.opens, Opens::Game(id) if AppState::get(cx).can_play(id))
}

fn replay(time: usize) -> Option<Div> {
    (time > 1).then(|| tag(format!("{time}ª vez")).text_color(color(theme::ACCENT)))
}

/// The wishlists a game is on. Two names do not fit in a column: then only the logos say it.
fn wished_on(on: &[Platform]) -> Div {
    let is_named = on.len() < 2;
    h_flex()
        .flex_none()
        .gap_1()
        .children((on.iter()).map(|platform| platform_tag(*platform, is_named)))
}

fn release_badge(release: String) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .text_color(color(theme::TEXT))
        .child(Icon::new(IconName::Calendar).size_3())
        .child(release)
}

fn list_heading(details: &Details) -> impl IntoElement + use<> {
    let names = match details {
        Details::Finished { .. } => ["Plataforma", "Terminado em", "Duração", "Nota"],
        Details::ToPlay { .. } => ["Plataforma", "Tempo para zerar", "Lançamento", ""],
        Details::Standing { .. } => ["Plataforma", "Situação", "Última vez", "Nota"],
        Details::Wished { .. } => ["Lista", "Preço", "Lançamento", "Desejado desde"],
        Details::ForSale { .. } => ["Plataforma", "Preço", "Lançamento", ""],
        Details::Trending { .. } => ["Plataforma", "Amigos", "Em duas semanas", ""],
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
                    .children(match &tile.details {
                        Details::Wished { on, .. } => Some(wished_on(on)),
                        Details::Finished { time, .. } => replay(*time),
                        _ => None,
                    })
                    .children(
                        // The wishes have it beside the price.
                        (tile.discount)
                            .filter(|_| !matches!(tile.details, Details::Wished { .. }))
                            .map(discount_badge),
                    ),
            )
            .map(|this| match tile.details {
                Details::Finished {
                    on, days, rating, ..
                } => this
                    .child(cell().children(on.map(format::date)))
                    .child(cell().children(days.map(format::days)))
                    .child(cell().children(rating.map(|rating| stars(rating, px(14.))))),
                Details::ToPlay { time, released } => this
                    .child(cell().children(time.map(time_note)))
                    .child(cell().children(released.map(format::date))),
                Details::Standing {
                    status,
                    finish,
                    played,
                    ..
                } => {
                    let (finished_on, rating) = finish.unwrap_or_default();
                    let standing = (status.map(status_badge))
                        .or_else(|| finish.map(|_| finished_badge("Zerado".to_owned())));
                    this.child(cell().children(standing))
                        .child(cell().children(played.max(finished_on).map(format::date)))
                        .child(cell().children(rating.map(|rating| stars(rating, px(14.)))))
                }
                Details::Wished {
                    price,
                    release,
                    since,
                    ..
                } => this
                    .child(
                        cell()
                            .gap_2()
                            .text_color(color(theme::TEXT))
                            .children(price)
                            .children(tile.discount.map(discount_badge)),
                    )
                    .child(cell().children(release))
                    .child(cell().children(since.map(format::date))),
                Details::Trending { players, minutes } => this
                    .child(cell().child(format::count(players, "amigo", "amigos")))
                    .child(cell().child(format::playtime(minutes))),
                Details::ForSale { price, release, .. } => this
                    .child(cell().children(price))
                    .child(cell().children(release)),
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

    use super::{GROUP_GAP, Line, TITLE_GAP, WALL_LINE_GAP, lines};

    #[test]
    fn lays_groups_out_in_lines_of_cards() {
        let groups = [(Some("2026".into()), 3), (Some("2025".into()), 2)];
        assert_eq!(
            lines(&groups, Some(2)),
            [
                (Line::Title("2026".into(), 3), TITLE_GAP),
                (Line::Cards(0..2), WALL_LINE_GAP),
                (Line::Cards(2..3), GROUP_GAP),
                (Line::Title("2025".into(), 2), TITLE_GAP),
                (Line::Cards(3..5), GROUP_GAP),
                (Line::End, px(0.)),
            ]
        );
    }

    #[test]
    fn a_list_names_its_columns_in_each_group() {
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
            [
                (Line::Columns(0), px(0.)),
                (Line::Row(0), GROUP_GAP),
                (Line::End, px(0.)),
            ]
        );
    }
}
