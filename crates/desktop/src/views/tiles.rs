//! Games as a grid of covers or as a list.

use std::{ops::Range, rc::Rc};

use chrono::{Local, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, VirtualListScrollHandle, h_flex, scroll::ScrollableElement as _, v_flex, v_virtual_list,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, Game, GameStatus, Platform, PlatformGame, Release};

use crate::{
    config::Layout,
    format,
    shell::page_width,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::{tile_menu::TileMenu, wish_dialog, wishlist::Wish},
    widgets::{
        Shape, artwork, discount_badge, group_heading, placeholder, platform_icon, platform_tag,
        stars, status_badge, system_icon, system_tag, tag,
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
            Self::Game(id) => AppState::open_game(*id, cx),
            Self::Wish(game) => wish_dialog::open((**game).clone(), window, cx),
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
    pub fn standing(game: &Game, finish: Option<&FinishedEntry>, is_named: bool) -> Self {
        let details = Details::Standing {
            status: game.data.status,
            finish: finish.map(|entry| (entry.data.finished_on, entry.data.rating)),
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
        }
    }
}

/// When a game not out yet comes out, as precisely as the store says.
fn coming(release: Release) -> String {
    match release.date {
        Some(_) => format::release(release),
        None => "Em breve".to_owned(),
    }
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

/// A line of text of `height` while it loads: a block of `width`, as tall as `text` is.
fn waiting_text(height: Pixels, width: Pixels, text: Pixels) -> Div {
    h_flex().h(height).child(placeholder().w(width).h(text))
}

/// A card while it loads.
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
    // The drawing of its system, or its name for one without a drawing.
    let system = tile.system.map(|system| match system_icon(&system) {
        Some(icon) => icon.flex_none().into_any_element(),
        None => div().flex_none().child(system).into_any_element(),
    });
    let note = note(&tile.details);
    // Stars and shelves sit under the middle of the cover; the line of a wish is read from the left.
    let is_centered = !matches!(tile.details, Details::Wished { .. });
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
                                h_flex()
                                    .min_w_0()
                                    .gap_1p5()
                                    .text_step(theme::LABEL)
                                    .text_color(color(theme::TEXT))
                                    .children(system)
                                    .children(more.map(|more| div().truncate().child(more))),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .h(CARD_DETAILS)
                    .when(is_centered, |this| this.justify_center())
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
            is_named,
        } => {
            let status = status.filter(|_| *is_named);
            // A replay going on says more than how the last one went.
            (status.filter(|status| *status == GameStatus::Playing))
                .map(status_badge)
                .or_else(|| finish.map(|(on, rating)| finish_note(on, rating)))
                .or_else(|| status.map(status_badge))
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

fn list_heading(details: &Details) -> impl IntoElement + use<> {
    let names = match details {
        Details::Finished { .. } => ["Plataforma", "Terminado em", "Duração", "Nota"],
        Details::ToPlay { .. } => ["Plataforma", "Tempo para zerar", "Lançamento", ""],
        Details::Standing { .. } => ["Plataforma", "Situação", "Zerado em", "Nota"],
        Details::Wished { .. } => ["Lista", "Preço", "Lançamento", "Desejado desde"],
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
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(tile.title),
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
                Details::Standing { status, finish, .. } => {
                    let (finished_on, rating) = finish.unwrap_or_default();
                    let standing = (status.map(status_badge))
                        .or_else(|| finish.map(|_| finished_badge("Zerado".to_owned())));
                    this.child(cell().children(standing))
                        .child(cell().children(finished_on.map(format::date)))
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
