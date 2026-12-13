//! The first screen: what is being played and what could come next.

use std::cmp::Reverse;

use gamelog_shared::{Game, GameStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    state::{AppState, Route},
    theme::{self, color},
    views::{
        backlog::shortest_first,
        banner::Banner,
        library,
        tiles::{self, PAGE_PADDING, Tile},
        wishlist::wishes,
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

        let mut on_sale = wishes(state);
        on_sale.retain(|wish| wish.discount(state).is_some());
        on_sale.sort_by_key(|wish| Reverse(wish.discount(state)));
        // Nearly all come from the Steam wishlist, whose art is wide.
        let (wide_count, _) = tiles::columns(Shape::Wide, window, cx);
        let on_sale: Vec<Tile> = on_sale
            .iter()
            .take(wide_count)
            .map(|wish| Tile::wished(wish, state).shaped(Shape::Wide))
            .collect();

        let finished: Vec<Tile> = library::latest(state)
            .take(count)
            .map(|(.., tile)| tile)
            .collect();

        let sections = [
            Section {
                id: "home-backlog",
                title: "Próximos do backlog",
                subtitle: Some("Os mais curtos primeiro"),
                link: "Ver backlog",
                target: Route::Backlog,
                tiles: backlog,
            },
            Section {
                id: "home-on-sale",
                title: "Desejados em promoção",
                subtitle: None,
                link: "Ver desejados",
                target: Route::Wishlist,
                tiles: on_sale,
            },
            Section {
                id: "home-finished",
                title: "Zerados recentemente",
                subtitle: None,
                link: "Ver biblioteca",
                target: Route::Library,
                tiles: finished,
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

struct Section {
    id: &'static str,
    title: &'static str,
    subtitle: Option<&'static str>,
    link: &'static str,
    target: Route,
    tiles: Vec<Tile>,
}

impl Section {
    fn render(self, window: &Window, cx: &mut App) -> impl IntoElement + use<> {
        let target = self.target;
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
                            .child(section_title(self.title).text_size(px(18.)))
                            .children(self.subtitle.map(|subtitle| {
                                div()
                                    .text_sm()
                                    .text_color(color(theme::MUTED))
                                    .child(subtitle)
                            })),
                    )
                    .child(
                        Button::new("see-all")
                            .ghost()
                            .small()
                            .label(self.link)
                            .on_click(move |_, _, cx| AppState::navigate(target, cx)),
                    ),
            )
            .child(tiles::line(self.tiles, window, cx))
    }
}
