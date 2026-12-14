//! The first page of the library: what was played last on this computer and what is ready to play.

use std::cmp::Reverse;

use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    nav::Route,
    owned,
    state::AppState,
    views::{
        banner::Banner,
        installed,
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
        if owned::entries(state).is_empty() {
            return v_flex().size_full().child(empty_state(
                IconName::House,
                "Nada por aqui ainda",
                "Os jogos das contas Steam e JAST Store aparecem aqui depois de sincronizar. Para \
                 outro jogo deste computador, use Adicionar jogo ao PC, na barra de baixo.",
            ));
        }
        // Only a line of each is shown, however many there are.
        let (count, _) = tiles::columns(Shape::Portrait, window);

        let mut played: Vec<_> = (state.library.games.iter())
            .filter(|game| owned::is_in_library(game.id, state))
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

        let mut ready: Vec<(String, Tile)> = (installed::catalogued(state).into_iter())
            .map(|game| (game.data.title.clone(), Tile::installed(game, state)))
            .chain(
                (installed::outside(state).into_iter())
                    .map(|(game, app)| (game.name.clone(), Tile::installed_app(game, app))),
            )
            .collect();
        ready.sort_by_cached_key(|(title, _)| format::fold(title));
        let ready: Vec<Tile> = ready
            .into_iter()
            .take(count)
            .map(|(_, tile)| tile)
            .collect();

        let lines = [
            Section {
                id: "home-played",
                title: "Jogados por último",
                subtitle: Some("Neste computador"),
                link: None,
                tiles: played,
            },
            Section {
                id: "home-installed",
                title: "Instalados",
                subtitle: Some("Prontos para jogar"),
                link: Some(("Ver todos", Route::Installed)),
                tiles: ready,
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
