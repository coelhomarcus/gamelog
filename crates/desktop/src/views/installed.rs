//! "Instalados": what this computer can start now, to start it from here.

use std::{cmp::Reverse, collections::HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Game, Platform, PlatformGame};

use crate::{
    format,
    launcher::Installed,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::{
        add_pc_game::AddPcGame,
        tiles::{self, PAGE_PADDING, Tile},
    },
    widgets::{
        empty_state, layout_toggle, page_header, scroll_area, section_title, sort_menu, toolbar,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Played,
    Title,
    /// The biggest first, to see what to uninstall.
    Size,
}

const SORTS: [(Sort, &str); 3] = [
    (Sort::Played, "Jogados por último"),
    (Sort::Title, "Título"),
    (Sort::Size, "Tamanho"),
];

pub struct InstalledView {
    sort: Sort,
    scroll: ScrollHandle,
}

impl InstalledView {
    pub fn new() -> Self {
        Self {
            sort: Sort::Played,
            scroll: ScrollHandle::new(),
        }
    }

    /// The games of the catalogue, then the others, in the order chosen.
    fn tiles(&self, state: &AppState) -> (Vec<Tile>, Vec<Tile>) {
        let mut games = catalogued(state);
        let mut apps = outside(state);
        match self.sort {
            Sort::Played => {
                games.sort_by_key(|game| Reverse(state.last_played(game.id)));
                apps.sort_by_key(|(game, installed)| {
                    Reverse(installed.last_played.or(game.last_played_at))
                });
            }
            Sort::Title => {
                games.sort_by_key(|game| format::fold(&game.data.title));
                apps.sort_by_key(|(game, _)| format::fold(&game.name));
            }
            Sort::Size => {
                games.sort_by_key(|game| {
                    Reverse(state.installed_of(game.id).map(|installed| installed.size))
                });
                apps.sort_by_key(|(_, installed)| Reverse(installed.size));
            }
        }
        (
            games
                .into_iter()
                .map(|game| Tile::installed(game, state))
                .collect(),
            apps.into_iter()
                .map(|(game, installed)| Tile::installed_app(game, installed))
                .collect(),
        )
    }
}

/// The games of the catalogue this computer can start, through Steam or as the user set.
pub fn catalogued(state: &AppState) -> Vec<&Game> {
    let games = state.library.games.iter();
    games.filter(|game| state.can_play(game.id)).collect()
}

/// What Steam has installed that the account has and the catalogue has not. Only what the account
/// lists: Steam also installs tools, such as its runtimes, that are nobody's games.
pub fn outside(state: &AppState) -> Vec<(&PlatformGame, &Installed)> {
    let catalogued: HashSet<i64> = (state.library.games.iter())
        .filter_map(|game| state.steam_app_of(game.id))
        .collect();
    let mut seen = HashSet::new();
    (state.library.platform_games.iter())
        .filter(|game| game.platform == Platform::Steam && !game.hidden)
        .filter(|game| game.game_id.and_then(|id| state.game(id)).is_none())
        .filter_map(|game| {
            let app: i64 = game.external_id.parse().ok()?;
            let installed = state.installed.get(&app)?;
            (!catalogued.contains(&app) && seen.insert(app)).then_some((game, installed))
        })
        .collect()
}

impl Render for InstalledView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (games, apps) = self.tiles(AppState::get(cx));
        let count = games.len() + apps.len();
        let body = if count == 0 {
            empty_state(
                IconName::Gamepad2,
                "Nada para jogar neste computador",
                "Os jogos que a Steam instala aparecem aqui sozinhos. Para outro jogo deste \
                 computador, use Adicionar jogo ao PC, na barra de baixo.",
            )
            .into_any_element()
        } else {
            // Named only when there are both, to tell them apart.
            let both = !games.is_empty() && !apps.is_empty();
            let part = |title: &'static str, tiles: Vec<Tile>, window: &Window, cx: &mut App| {
                (!tiles.is_empty()).then(|| {
                    v_flex()
                        .gap_4()
                        .when(both, |this| this.child(section_title(title)))
                        .child(tiles::render(tiles, window, cx))
                })
            };
            let content = v_flex()
                .px(PAGE_PADDING)
                .pb_8()
                .gap_8()
                .children(part("No catálogo", games, window, cx))
                .children(part("Na Steam, fora do catálogo", apps, window, cx));
            scroll_area("installed-scroll", &self.scroll, content).into_any_element()
        };

        let view = cx.entity().downgrade();
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                page_header("Instalados", "O que este computador abre agora")
                    .px(PAGE_PADDING)
                    .child(
                        Button::new("add-pc-game")
                            .primary()
                            .icon(IconName::Plus)
                            .label("Adicionar jogo ao PC")
                            .on_click(|_, window, cx| AddPcGame::open(window, cx)),
                    ),
            )
            .child(
                toolbar(
                    h_flex()
                        .h(theme::CONTROL_HEIGHT)
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(format::count(count, "jogo", "jogos")),
                    h_flex()
                        .gap_2()
                        .child(sort_menu(&SORTS, self.sort, move |sort, cx| {
                            view.update(cx, |view, cx| {
                                view.sort = sort;
                                view.scroll.set_offset(Point::default());
                                cx.notify();
                            })
                            .ok();
                        }))
                        .child(layout_toggle(cx)),
                )
                .px(PAGE_PADDING),
            )
            .child(body)
    }
}
