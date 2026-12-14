//! "Destaques": the first page of the store. Uroboros sells nothing: this is what the stores and the
//! friends say about games the user does not have.

use std::{cmp::Reverse, collections::HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::{prelude::*, *};

use crate::{
    nav::Route,
    state::{AppState, Loaded},
    views::{
        section::{Section, sections},
        tiles::{self, Tile},
        upcoming::{today, upcoming},
        wishlist::{Wish, wishes},
    },
    widgets::{Shape, empty_state, page_header},
};

pub struct StoreView {
    scroll: ScrollHandle,
}

impl StoreView {
    pub fn new() -> Self {
        Self {
            scroll: ScrollHandle::new(),
        }
    }
}

impl Render for StoreView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        // Only a line of each is shown, however many there are. Nearly all come from Steam, whose
        // art is wide.
        let (count, _) = tiles::columns(Shape::Portrait, window);
        let (wide_count, _) = tiles::columns(Shape::Wide, window);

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

        let coming: Vec<Tile> = upcoming(state, today())
            .iter()
            .filter(|(_, release)| release.date.is_some())
            .take(wide_count)
            .map(|(wish, release)| Tile::upcoming(wish, *release, state).shaped(Shape::Wide))
            .collect();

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

        let lines = [
            Section {
                id: "store-on-sale",
                title: sale_title,
                subtitle: sale_subtitle,
                link: Some(("Ver desejados", Route::Wishlist)),
                tiles: on_sale,
            },
            Section {
                id: "store-trending",
                title: "Em alta entre amigos",
                subtitle: Some("O que seus amigos da Steam mais jogaram nas últimas duas semanas"),
                link: None,
                tiles: trending,
            },
            Section {
                id: "store-coming",
                title: "Saindo em breve",
                subtitle: Some("Da sua lista de desejados"),
                link: Some(("Ver lançamentos", Route::Upcoming)),
                tiles: coming,
            },
            Section {
                id: "store-recommended",
                title: "Recomendados para você",
                subtitle: Some("Parecidos com os que você deu nota alta"),
                link: None,
                tiles: recommended,
            },
        ];
        if lines.iter().all(|line| line.tiles.is_empty()) {
            return v_flex().size_full().child(empty_state(
                IconName::Store,
                "Nenhum destaque por enquanto",
                "Promoções e lançamentos vêm dos seus desejados, e as recomendações, das suas notas. Para achar um jogo, use a busca no topo.",
            ));
        }
        sections(
            "store-scroll",
            &self.scroll,
            page_header(
                "Destaques",
                "Promoções, lançamentos e o que combina com você",
            ),
            lines,
            window,
            cx,
        )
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
