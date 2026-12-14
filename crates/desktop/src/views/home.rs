//! The first page of the library: what is being played and what could come next.

use std::cmp::Reverse;

use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Game, GameStatus};

use crate::{
    nav::{Period, Route, Shelf},
    state::AppState,
    views::{
        backlog::shortest_first,
        banner::Banner,
        finished::latest,
        section::{Section, sections},
        tiles::{self, Tile},
    },
    widgets::{Shape, empty_state},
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
        if state.library.games.is_empty() {
            return v_flex().size_full().child(empty_state(
                IconName::House,
                "Nada por aqui ainda",
                "Use a busca no topo para achar um jogo e colocar no backlog ou registrar como zerado.",
            ));
        }
        // Only a line of each is shown, however many there are.
        let (count, _) = tiles::columns(Shape::Portrait, window);

        let mut played: Vec<_> = (state.library.games.iter())
            .filter_map(|game| Some((state.last_played(game.id)?, game)))
            .collect();
        played.sort_by_key(|(when, _)| Reverse(*when));
        let played: Vec<Tile> = played
            .into_iter()
            .take(count)
            .map(|(_, game)| {
                if state.can_play(game.id) {
                    Tile::installed(game, state)
                } else {
                    Tile::catalogued(game, state)
                }
            })
            .collect();

        let mut backlog: Vec<&Game> = state.with_status(GameStatus::Backlog).collect();
        backlog.sort_by_key(|game| Reverse((game.created_at, game.id)));
        shortest_first(&mut backlog);
        let backlog: Vec<Tile> = backlog
            .into_iter()
            .take(count)
            .map(|game| Tile::to_play(game, state))
            .collect();

        let finished: Vec<Tile> = latest(state).take(count).map(|(.., tile)| tile).collect();

        let lines = [
            Section {
                id: "home-played",
                title: "Jogados por último",
                subtitle: Some("Neste computador"),
                link: Some(("Ver instalados", Route::Installed)),
                tiles: played,
            },
            Section {
                id: "home-backlog",
                title: "Próximos do backlog",
                subtitle: Some("Os mais curtos primeiro"),
                link: Some(("Ver backlog", Route::Shelf(Shelf::Backlog))),
                tiles: backlog,
            },
            Section {
                id: "home-finished",
                title: "Zerados recentemente",
                subtitle: None,
                link: Some(("Ver no diário", Route::Finished(Period::Every))),
                tiles: finished,
            },
        ];
        sections(
            "home-scroll",
            &self.scroll,
            self.banner.clone(),
            lines,
            window,
            cx,
        )
    }
}
