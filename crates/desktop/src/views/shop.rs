//! The page of one store: its deals, best sellers, releases and whatever else it lists. Uroboros
//! sells nothing, so a game opens here and is bought on the site. What the user already has in an
//! account is never shown.

use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{ShelfKind, Store, StoreShelf};

use crate::{
    format,
    state::{AppState, Loaded},
    theme::{self, color},
    views::{
        section::{Section, sections},
        tiles::{self, Display, GRID_GAP, PAGE_PADDING, Tile},
    },
    widgets::{
        ICON_BUTTON, Shape, empty_state, icon_only, page_header, placeholder, platform_icon,
    },
};

const TRENDING: &str = "trending";

/// A shelf with its games ready to draw.
struct Line {
    /// Unique on the page.
    id: &'static str,
    title: &'static str,
    subtitle: Option<&'static str>,
    display: Display,
    tiles: Vec<Tile>,
}

/// Each shelf is laid out by what it is for, which also tells them apart at a glance.
fn display_of(kind: ShelfKind) -> Display {
    match kind {
        ShelfKind::Deals => Display::Lines(2),
        // What matters is when one comes out, and that the other costs nothing.
        ShelfKind::Upcoming | ShelfKind::Free => Display::Rows,
        ShelfKind::Featured
        | ShelfKind::Hot
        | ShelfKind::TopSellers
        | ShelfKind::NewReleases
        | ShelfKind::HighlyRated => Display::Lines(1),
    }
}

pub struct ShopView {
    store: Store,
    scroll: ScrollHandle,
    /// The first game shown of each shelf moved along, by its id.
    firsts: HashMap<&'static str, usize>,
}

impl ShopView {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            scroll: ScrollHandle::new(),
            firsts: HashMap::new(),
        }
    }

    /// Stays in place while the shelves scroll, so it is always clear which store this is.
    fn header(&self) -> impl IntoElement + use<> {
        let store = self.store;
        let name = format::platform(store.platform());
        h_flex()
            .flex_none()
            .px(PAGE_PADDING)
            .py_4()
            .gap_4()
            .border_b_1()
            .border_color(color(theme::BORDER))
            .child(
                h_flex()
                    .flex_none()
                    .size(px(48.))
                    .justify_center()
                    .rounded(theme::RADIUS_LG)
                    .bg(color(theme::RAISED))
                    .text_color(color(theme::STRONG))
                    .child(platform_icon(store.platform()).size(px(28.))),
            )
            .child(
                page_header(
                    name,
                    format!("O que a {name} vende, sem os jogos que você já tem"),
                )
                .flex_1()
                .min_w_0(),
            )
            .child(
                Button::new("site")
                    .icon(IconName::ExternalLink)
                    .label("Abrir no site")
                    .on_click(move |_, _, cx| cx.open_url(site(store))),
            )
    }

    fn lines(&self, shelves: &[StoreShelf], state: &AppState) -> Vec<Line> {
        // Only Steam says what friends play.
        let trending = match &state.trending {
            Some(Loaded::Ready(games)) if self.store == Store::Steam => games.as_slice(),
            _ => &[],
        };
        // The shelves repeat no game, and neither does this line.
        let among_friends: HashSet<String> = (trending.iter())
            .map(|game| game.steam_app_id.to_string())
            .collect();
        let mut lines: Vec<Line> = shelves
            .iter()
            .enumerate()
            .map(|(index, shelf)| Line {
                id: format::shelf(shelf.kind),
                title: format::shelf(shelf.kind),
                subtitle: None,
                display: match index {
                    // The store opens with what it most wants seen.
                    0 => Display::Spotlight,
                    _ => display_of(shelf.kind),
                },
                tiles: (shelf.items.iter())
                    .filter(|item| !among_friends.contains(&item.id))
                    .map(|item| Tile::for_sale(item, state))
                    .collect(),
            })
            .collect();
        if !trending.is_empty() {
            let trending = Line {
                id: TRENDING,
                title: "Em alta entre amigos",
                subtitle: Some("O que seus amigos da Steam mais jogaram nas últimas duas semanas"),
                display: Display::Lines(1),
                tiles: (trending.iter())
                    .map(|game| Tile::trending(game, state))
                    .collect(),
            };
            lines.insert(lines.len().min(1), trending);
        }
        lines
    }

    /// As much of a shelf as fits, and the arrows to the rest of it.
    fn section(&self, line: Line, window: &Window, cx: &mut Context<Self>) -> Section {
        let total = line.tiles.len();
        let shape = Shape::of_store(self.store);
        let display = line.display.fitted(total, shape, window);
        let count = display.capacity(shape, window);
        // The last page is a full one too, also after the window grew.
        let last = total.saturating_sub(count);
        let first = self.firsts.get(line.id).copied().unwrap_or(0).min(last);
        let id = line.id;
        let arrow = |key: &'static str, icon, tooltip, target: usize| {
            icon_only(Button::new(key).ghost().small(), icon, ICON_BUTTON)
                .tooltip(tooltip)
                .disabled(target == first)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.firsts.insert(id, target);
                    cx.notify();
                }))
        };
        let arrows = (total > count).then(|| {
            h_flex()
                .flex_none()
                .gap_1()
                .child(arrow(
                    "previous",
                    IconName::ChevronLeft,
                    "Anteriores",
                    first.saturating_sub(count),
                ))
                .child(arrow(
                    "next",
                    IconName::ChevronRight,
                    "Próximos",
                    (first + count).min(last),
                ))
                .into_any_element()
        });
        let tiles = line.tiles.into_iter().skip(first).take(count).collect();
        Section::new(id, line.title, tiles)
            .subtitle(line.subtitle)
            .display(display)
            .action(arrows)
    }
}

impl Render for ShopView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let store = self.store;
        let shape = Shape::of_store(store);
        let body = match state.shelves.get(&store) {
            None | Some((_, Loaded::Pending)) => skeleton(shape, window).into_any_element(),
            Some((_, Loaded::Failed(message))) => empty_state(
                IconName::ServerOff,
                format!(
                    "Não deu para ler a loja {}",
                    format::platform(store.platform())
                ),
                message.clone(),
            )
            .child(
                Button::new("retry")
                    .primary()
                    .label("Tentar de novo")
                    .on_click(move |_, _, cx| {
                        AppState::global(cx)
                            .update(cx, |state, cx| state.load_shelves(store, true, cx));
                    }),
            )
            .into_any_element(),
            Some((_, Loaded::Ready(shelves))) => {
                let lines = self.lines(shelves, state);
                if lines.is_empty() {
                    empty_state(
                        IconName::Store,
                        "Nada para mostrar agora",
                        "A loja não listou nenhum jogo que você ainda não tenha.",
                    )
                    .into_any_element()
                } else {
                    let lines: Vec<Section> = lines
                        .into_iter()
                        .map(|line| self.section(line, window, cx))
                        .collect();
                    sections("shop-scroll", &self.scroll, None, lines, window, cx)
                        .into_any_element()
                }
            }
        };
        v_flex()
            .size_full()
            .child(self.header())
            .child(div().flex_1().min_h_0().child(body))
    }
}

fn site(store: Store) -> &'static str {
    match store {
        Store::Steam => "https://store.steampowered.com",
        Store::Jast => "https://jaststore.com",
    }
}

/// The shape of the page while the store answers.
fn skeleton(shape: Shape, window: &Window) -> Div {
    let (count, width) = tiles::columns(shape, window);
    let card = move |_| {
        v_flex()
            .w(width)
            .gap_2()
            .child(
                placeholder()
                    .w_full()
                    .h(shape.height(width))
                    .rounded(theme::RADIUS),
            )
            .child(placeholder().w(width * 0.7))
            .child(placeholder().w(width * 0.4).h_3())
    };
    let line = move |_| {
        v_flex()
            .flex_none()
            .gap_4()
            .child(placeholder().w(px(180.)).h(px(24.)))
            .child(h_flex().gap(GRID_GAP).children((0..count).map(card)))
    };
    v_flex()
        .size_full()
        .overflow_hidden()
        .px(PAGE_PADDING)
        .pt_6()
        .gap_8()
        .children((0..4).map(line))
}
