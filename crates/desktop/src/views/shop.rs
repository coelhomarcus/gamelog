//! The page of one store: its deals, best sellers, releases and whatever else it lists. Uroboros
//! sells nothing, so a game opens here and is bought on the site. The shelves skip owned games.
//! Purchases from JAST Store have their own tab, independent of the public storefront.

mod jast;
mod purchases;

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
    theme::{self, TypeScale as _, color},
    views::{
        section::{self, Section, sections, waiting_sections},
        tiles::{Display, PAGE_PADDING, Tile},
    },
    widgets::{ICON_BUTTON, Shape, empty_state, icon_only, platform_icon},
};

const TRENDING: &str = "trending";
/// Of the bar with the name of the store.
const BAR_HEIGHT: Pixels = px(60.);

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
    /// Created on the first visit, so its search and scroll survive switching tabs.
    purchases: Option<Entity<purchases::Purchases>>,
    show_purchases: bool,
    /// The search of the store, where it has one.
    search: jast::Search,
}

impl ShopView {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            scroll: ScrollHandle::new(),
            firsts: HashMap::new(),
            purchases: None,
            show_purchases: false,
            search: jast::Search::default(),
        }
    }

    /// The bar of the store: its name, its pages and the ways out of it, on one line. It stays in
    /// place while the shelves scroll, so it is always clear which store this is.
    fn header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let platform = self.store.platform();
        // Over the purchases, their own filter takes its place.
        let search = (self.store == Store::Jast && !self.show_purchases)
            .then(|| self.search_field(window, cx));
        let pages = match self.store {
            Store::Jast => self.jast_tabs(cx).into_any_element(),
            Store::Steam => div()
                .min_w_0()
                .truncate()
                .text_color(color(theme::MUTED))
                .child("O que a loja vende, sem os jogos que você já tem")
                .into_any_element(),
        };
        let downloads = (self.store == Store::Jast).then(|| jast::downloads_button(cx));
        let store = self.store;
        let site = Button::new("site")
            .secondary()
            .icon(IconName::ExternalLink)
            .tooltip("Abrir o site da loja")
            .on_click(move |_, _, cx| cx.open_url(site(store)));
        h_flex()
            .flex_none()
            .h(BAR_HEIGHT)
            .px(PAGE_PADDING)
            .gap_4()
            .border_b_1()
            .border_color(color(theme::BORDER))
            .child(
                h_flex()
                    .flex_none()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_none()
                            .size(px(34.))
                            .justify_center()
                            .rounded(theme::RADIUS)
                            .bg(color(theme::RAISED))
                            .text_color(color(theme::STRONG))
                            .child(platform_icon(platform).size(px(20.))),
                    )
                    .child(
                        div()
                            .text_step(theme::SUBHEADING)
                            .font_weight(FontWeight::BOLD)
                            .text_color(color(theme::STRONG))
                            .child(format::platform(platform)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w(theme::HAIRLINE)
                    .h(px(20.))
                    .bg(color(theme::BORDER)),
            )
            .child(h_flex().flex_1().min_w_0().h_full().child(pages))
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .children(search)
                    .children(downloads)
                    .child(site),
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
                    0 if self.store == Store::Steam => Display::Spotlight,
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
            icon_only(Button::new(key).secondary().small(), icon, ICON_BUTTON)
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
        let page = v_flex().size_full().child(self.header(window, cx));
        if let Some(purchases) = self.purchases.as_ref().filter(|_| self.show_purchases) {
            return page.child(purchases.clone());
        }
        // While the field has a phrase, what the store found takes the place of its shelves.
        if let Some(results) = self.results(window, cx) {
            return page.child(div().flex_1().min_h_0().child(results));
        }
        let state = AppState::get(cx);
        let store = self.store;
        let body = match state.shelves.get(&store) {
            None | Some((_, Loaded::Pending)) => skeleton(store, state, window).into_any_element(),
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
                let (featured, shelves) = self.split_feature(shelves);
                let lines = self.lines(shelves, state);
                if featured.is_none() && lines.is_empty() {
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
                    let top = featured.map(|feature| feature.render(window, cx));
                    sections("shop-scroll", &self.scroll, top, lines, window, cx).into_any_element()
                }
            }
        };
        page.child(div().flex_1().min_h_0().child(body))
    }
}

fn site(store: Store) -> &'static str {
    match store {
        Store::Steam => "https://store.steampowered.com",
        Store::Jast => "https://jaststore.com",
    }
}

/// The page while the store answers: its shelves in the order they come, each laid out as it will
/// be. One the user owns every game of is left out when they come, which nothing can tell before.
fn skeleton(store: Store, state: &AppState, window: &Window) -> Div {
    let shape = Shape::of_store(store);
    let mut displays: Vec<Display> = (store.shelves().iter().enumerate())
        .filter(|(_, kind)| store != Store::Jast || **kind != ShelfKind::Featured)
        .map(|(index, kind)| match index {
            0 if store == Store::Steam => Display::Spotlight,
            _ => display_of(*kind),
        })
        .collect();
    let has_trending = matches!(&state.trending, Some(Loaded::Ready(games)) if !games.is_empty());
    if store == Store::Steam && has_trending {
        displays.insert(displays.len().min(1), Display::Lines(1));
    }
    let hero = (store == Store::Jast).then(|| jast::waiting(window));
    waiting_sections(hero.into_iter().chain(displays.into_iter().map(|display| {
        let display = display.fitted(display.capacity(shape, window), shape, window);
        section::waiting(display, shape, window)
    })))
}
