//! The first screen: what is being played and what could come next.

use std::{cmp::Reverse, collections::HashSet};

use gamelog_shared::{Game, GameStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    state::{AppState, Loaded, Route},
    theme::{self, TypeScale as _, color},
    views::{
        backlog::shortest_first,
        banner::Banner,
        library,
        tiles::{self, PAGE_PADDING, Tile},
        wishlist::{Wish, wishes},
    },
    widgets::{Shape, empty_state, scroll_area, section_title},
};

pub struct HomeView {
    banner: Entity<Banner>,
    scroll: ScrollHandle,
}

impl HomeView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            banner: cx.new(Banner::new),
            scroll: ScrollHandle::new(),
        }
    }
}

impl Render for HomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        // Only a line of each is shown, however many there are.
        let (count, _) = tiles::columns(Shape::Portrait, window, cx);

        let mut backlog: Vec<&Game> = state.with_status(GameStatus::Backlog).collect();
        backlog.sort_by_key(|game| Reverse((game.created_at, game.id)));
        shortest_first(&mut backlog);
        let backlog: Vec<Tile> = backlog
            .into_iter()
            .take(count)
            .map(|game| Tile::to_play(game, state))
            .collect();

        // Nearly all come from the Steam wishlist, whose art is wide.
        let (wide_count, _) = tiles::columns(Shape::Wide, window, cx);
        let (on_sale, sale_count) = deals(state, wide_count);
        let on_sale: Vec<Tile> = on_sale
            .iter()
            .map(|wish| Tile::wished(wish, state).shaped(Shape::Wide))
            .collect();
        // Too few deals for a line: the cheapest wishes complete it, and the title says so.
        let (sale_title, sale_subtitle) = if sale_count < on_sale.len() {
            (
                "Desejados",
                Some("Em promoção primeiro, depois os mais baratos"),
            )
        } else {
            ("Desejados em promoção", None)
        };

        let trending: Vec<Tile> = match &state.trending {
            Some((_, Loaded::Ready(games))) => games
                .iter()
                .take(wide_count)
                .map(|game| Tile::trending(game, state))
                .collect(),
            _ => vec![],
        };

        // One added to the catalogue since they were read is no longer a suggestion.
        let catalogued: HashSet<String> = state
            .library
            .games
            .iter()
            .filter_map(|game| Some(game.data.igdb_id?.to_string()))
            .collect();
        let recommended: Vec<Tile> = match &state.recommendations {
            Some(Loaded::Ready(found)) => found
                .iter()
                .filter(|found| !catalogued.contains(&found.game.external_id))
                .take(count)
                .map(|found| Tile::recommended(found, state))
                .collect(),
            _ => vec![],
        };

        let finished: Vec<Tile> = library::latest(state)
            .take(count)
            .map(|(.., tile)| tile)
            .collect();

        let sections = [
            Section {
                id: "home-finished",
                title: "Zerados recentemente",
                subtitle: None,
                link: Some(("Ver biblioteca", Route::Library)),
                tiles: finished,
            },
            Section {
                id: "home-trending",
                title: "Em alta entre amigos",
                subtitle: Some("O que seus amigos da Steam mais jogaram nas últimas duas semanas"),
                link: None,
                tiles: trending,
            },
            Section {
                id: "home-on-sale",
                title: sale_title,
                subtitle: sale_subtitle,
                link: Some(("Ver desejados", Route::Wishlist)),
                tiles: on_sale,
            },
            Section {
                id: "home-recommended",
                title: "Recomendados para você",
                subtitle: Some("Parecidos com os que você deu nota alta"),
                link: None,
                tiles: recommended,
            },
            Section {
                id: "home-backlog",
                title: "Próximos do backlog",
                subtitle: Some("Os mais curtos primeiro"),
                link: Some(("Ver backlog", Route::Backlog)),
                tiles: backlog,
            },
        ];
        let sections: Vec<_> = sections
            .into_iter()
            .filter(|section| !section.tiles.is_empty())
            .collect();
        if sections.is_empty() && state.count_with_status(GameStatus::Playing) == 0 {
            return v_flex().size_full().child(empty_state(
                IconName::House,
                "Nada por aqui ainda",
                "Use a busca no topo para achar um jogo e colocar no backlog ou registrar como zerado.",
            ));
        }
        let sections: Vec<_> = sections
            .into_iter()
            .map(|section| section.render(window, cx))
            .collect();
        let content = v_flex()
            .px(PAGE_PADDING)
            .pt_6()
            .pb_8()
            .gap_8()
            .child(self.banner.clone())
            .children(sections);
        v_flex()
            .size_full()
            .child(scroll_area("home-scroll", &self.scroll, content))
    }
}

/// A line of wishes: those on sale, the biggest discount first, then, when they do not fill it, the
/// cheapest of the others. Answers how many of them are on sale; none on sale is no line.
fn deals(state: &AppState, count: usize) -> (Vec<Wish<'_>>, usize) {
    let mut wishes = wishes(state);
    let (mut on_sale, mut others): (Vec<Wish>, Vec<Wish>) = wishes
        .drain(..)
        .partition(|wish| wish.discount(state).is_some());
    if on_sale.is_empty() {
        return (vec![], 0);
    }
    on_sale.sort_by_key(|wish| Reverse(wish.discount(state)));
    on_sale.truncate(count);
    let sale_count = on_sale.len();
    others.retain(|wish| wish.price(state).is_some_and(|price| price.current > 0));
    others.sort_by_key(|wish| wish.price(state).map(|price| price.current));
    on_sale.extend(others.into_iter().take(count - sale_count));
    (on_sale, sale_count)
}

struct Section {
    id: &'static str,
    title: &'static str,
    subtitle: Option<&'static str>,
    /// The button to the page with all of them, and that page.
    link: Option<(&'static str, Route)>,
    tiles: Vec<Tile>,
}

impl Section {
    fn render(self, window: &Window, cx: &mut App) -> impl IntoElement + use<> {
        v_flex()
            // A game can be in two sections, and its tiles need different ids.
            .id(self.id)
            .flex_none()
            .gap_4()
            .child(
                h_flex()
                    .justify_between()
                    .gap_4()
                    .child(
                        h_flex()
                            .items_baseline()
                            .gap_3()
                            .child(section_title(self.title).text_step(theme::SECTION))
                            .children(self.subtitle.map(|subtitle| {
                                div()
                                    .text_sm()
                                    .text_color(color(theme::MUTED))
                                    .child(subtitle)
                            })),
                    )
                    .children(self.link.map(|(label, target)| {
                        Button::new("see-all")
                            .ghost()
                            .small()
                            .label(label)
                            .on_click(move |_, _, cx| AppState::navigate(target, cx))
                    })),
            )
            .child(tiles::line(self.tiles, window, cx))
    }
}
