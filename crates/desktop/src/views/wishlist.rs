//! "Desejados": the wishlists of the accounts, and the wished games of the catalogue that are on
//! none of them.

use std::{cmp::Reverse, collections::HashSet};

use chrono::NaiveDate;
use gamelog_shared::{
    AccountList, AddPlatformGame, Game, GameStatus, Library, Platform, PlatformGame, StorePrice,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, change, set_hidden},
    theme::{self, color},
    views::{
        add_game::AddGame,
        link::LinkDialog,
        platforms::account_details,
        tiles::{self, PAGE_PADDING, Tile},
    },
    widgets::{
        Shape, artwork, chip, discount_badge, empty_state, group_heading, layout_toggle,
        page_header, scroll_area, sort_menu, toolbar,
    },
};

/// How much of each source the page shows before one is chosen.
const PREVIEW_LINES: usize = 2;

/// A wished game, and who says so.
pub enum Wish<'a> {
    Account(&'a PlatformGame),
    /// Of the catalogue alone.
    Catalogue(&'a Game),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Account(Platform),
    Catalogue,
}

const SOURCES: [Source; 4] = [
    Source::Account(Platform::Steam),
    Source::Account(Platform::Playstation),
    Source::Account(Platform::Vndb),
    Source::Catalogue,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Added,
    Discount,
    Title,
}

const SORTS: [(Sort, &str); 3] = [
    (Sort::Added, "Adicionados por último"),
    (Sort::Discount, "Maior desconto"),
    (Sort::Title, "Título"),
];

impl Source {
    fn title(self) -> &'static str {
        match self {
            Self::Account(platform) => format::platform(platform),
            Self::Catalogue => "Outros",
        }
    }

    fn shape(self) -> Shape {
        match self {
            Self::Account(platform) => Shape::of(platform),
            Self::Catalogue => Shape::Portrait,
        }
    }
}

impl Wish<'_> {
    fn source(&self) -> Source {
        match self {
            Self::Account(game) => Source::Account(game.platform),
            Self::Catalogue(_) => Source::Catalogue,
        }
    }

    fn title(&self) -> &str {
        match self {
            Self::Account(game) => &game.name,
            Self::Catalogue(game) => &game.data.title,
        }
    }

    /// When it entered the list. Not every account says.
    pub fn since(&self) -> Option<NaiveDate> {
        match self {
            Self::Account(game) => game.added_at.map(|date| date.date_naive()),
            Self::Catalogue(game) => Some(game.created_at.date_naive()),
        }
    }

    /// What Steam charges. The other stores do not say.
    pub fn price<'s>(&self, state: &'s AppState) -> Option<&'s StorePrice> {
        match self {
            Self::Account(game) => account_price(game, state),
            Self::Catalogue(game) => state.price_of(game),
        }
    }

    /// Percent off right now.
    pub fn discount(&self, state: &AppState) -> Option<u8> {
        self.price(state)
            .map(|price| price.discount_percent)
            .filter(|percent| *percent > 0)
    }
}

fn account_price<'s>(game: &PlatformGame, state: &'s AppState) -> Option<&'s StorePrice> {
    if game.platform != Platform::Steam {
        return None;
    }
    state.prices.get(&game.external_id.parse().ok()?)
}

/// Everything wished for. A game on two wishlists is here twice, once for each.
pub fn wishes(state: &AppState) -> Vec<Wish<'_>> {
    gather(&state.library)
}

fn gather(library: &Library) -> Vec<Wish<'_>> {
    let listed: Vec<&PlatformGame> = library
        .platform_games
        .iter()
        .filter(|game| game.list == AccountList::Wishlist && !game.hidden)
        .collect();
    let linked: HashSet<i64> = listed.iter().filter_map(|game| game.game_id).collect();
    // Not linked yet, but the same game. What the user unlinked is another one.
    let names: HashSet<String> = listed
        .iter()
        .filter(|game| game.game_id.is_none() && !game.unlinked)
        .map(|game| format::fold(&game.name))
        .collect();
    let others = library.games.iter().filter(|game| {
        game.data.status == Some(GameStatus::Wishlist)
            && !linked.contains(&game.id)
            && !names.contains(&format::fold(&game.data.title))
    });
    listed
        .into_iter()
        .map(Wish::Account)
        .chain(others.map(Wish::Catalogue))
        .collect()
}

pub struct WishlistView {
    /// `None` shows the beginning of every one.
    source: Option<Source>,
    only_on_sale: bool,
    sort: Sort,
    scroll: ScrollHandle,
    list_scroll: UniformListScrollHandle,
}

impl WishlistView {
    pub fn new() -> Self {
        Self {
            source: None,
            only_on_sale: false,
            sort: Sort::Added,
            scroll: ScrollHandle::new(),
            list_scroll: UniformListScrollHandle::new(),
        }
    }

    fn choose(&mut self, source: Option<Source>, cx: &mut Context<Self>) {
        self.source = source;
        self.back_to_top();
        cx.notify();
    }

    fn back_to_top(&mut self) {
        self.scroll.set_offset(Point::default());
        self.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// The wishes to show, in order, with the source of each.
    fn tiles(&self, cx: &App) -> Vec<(Source, Tile)> {
        let state = AppState::get(cx);
        let mut wishes = wishes(state);
        wishes.retain(|wish| !self.only_on_sale || wish.discount(state).is_some());
        match self.sort {
            Sort::Added => wishes.sort_by_key(|wish| Reverse(wish.since())),
            Sort::Discount => wishes.sort_by_key(|wish| Reverse(wish.discount(state))),
            Sort::Title => wishes.sort_by_key(|wish| format::fold(wish.title())),
        }
        wishes
            .iter()
            .map(|wish| (wish.source(), Tile::wished(wish, state)))
            .collect()
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let wishes = wishes(state);
        let on_sale = wishes
            .iter()
            .filter(|wish| wish.discount(state).is_some())
            .count();
        let sources: Vec<(Option<Source>, String)> =
            std::iter::once((None, format!("Todos {}", wishes.len())))
                .chain(SOURCES.into_iter().filter_map(|source| {
                    let count = wishes.iter().filter(|wish| wish.source() == source).count();
                    // The one being shown stays, even if a sync has just emptied it.
                    (count > 0 || self.source == Some(source))
                        .then(|| (Some(source), format!("{} {count}", source.title())))
                }))
                .collect();
        let only_on_sale = self.only_on_sale;
        h_flex()
            .flex_wrap()
            .gap_2()
            .children(
                sources
                    .into_iter()
                    .enumerate()
                    .map(|(index, (source, label))| {
                        chip(("source", index), label, self.source == source)
                            .on_click(cx.listener(move |this, _, _, cx| this.choose(source, cx)))
                    }),
            )
            .when(on_sale > 0 || only_on_sale, |this| {
                this.child(
                    chip("on-sale", format!("Em promoção {on_sale}"), only_on_sale).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.only_on_sale = !this.only_on_sale;
                            this.back_to_top();
                            cx.notify();
                        }),
                    ),
                )
            })
    }

    /// The beginning of each source, one under the other.
    fn overview(
        &self,
        tiles: Vec<(Source, Tile)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut groups: Vec<(Source, Vec<Tile>)> =
            SOURCES.map(|source| (source, Vec::new())).into();
        for (source, tile) in tiles {
            if let Some((_, group)) = groups.iter_mut().find(|(group, _)| *group == source) {
                group.push(tile);
            }
        }
        let groups: Vec<_> = groups
            .into_iter()
            .filter(|(_, tiles)| !tiles.is_empty())
            .map(|(source, mut tiles)| {
                let total = tiles.len();
                let shown = tiles::tiles_in(PREVIEW_LINES, source.shape(), window, cx);
                tiles.truncate(shown);
                v_flex()
                    .flex_none()
                    .gap_4()
                    .child(
                        group_heading(source.title(), total).when(total > shown, |this| {
                            this.child(
                                Button::new(source.title())
                                    .ghost()
                                    .small()
                                    .label("Ver todos")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.choose(Some(source), cx);
                                    })),
                            )
                        }),
                    )
                    .child(tiles::render(tiles, window, cx))
            })
            .collect();
        let content = v_flex().px(PAGE_PADDING).gap_8().pb_8().children(groups);
        scroll_area("wishlist-scroll", &self.scroll, content).into_any_element()
    }
}

impl Render for WishlistView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tiles = self.tiles(cx);
        let shown: Vec<(Source, Tile)> = tiles
            .into_iter()
            .filter(|(source, _)| self.source.is_none_or(|wanted| wanted == *source))
            .collect();
        let body = if shown.is_empty() {
            empty_state(
                IconName::Heart,
                "Nenhum jogo aqui",
                "As wishlists das suas contas aparecem aqui depois de sincronizar. Jogos de fora delas entram por Adicionar jogo.",
            )
            .into_any_element()
        } else if self.source.is_some() {
            let shown = shown.into_iter().map(|(_, tile)| tile).collect();
            tiles::page(shown, &self.list_scroll, window, cx).into_any_element()
        } else {
            self.overview(shown, window, cx)
        };

        let view = cx.entity().downgrade();
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                page_header(
                    "Desejados",
                    "As wishlists das suas contas e o que mais você quer ter um dia",
                )
                .px(PAGE_PADDING)
                .child(
                    Button::new("add-game")
                        .primary()
                        .icon(IconName::Plus)
                        .label("Adicionar jogo")
                        .on_click(|_, window, cx| {
                            AddGame::open(GameStatus::Wishlist, window, cx);
                        }),
                ),
            )
            .child(
                toolbar(
                    self.filters(cx),
                    h_flex()
                        .gap_2()
                        .child(sort_menu(&SORTS, self.sort, move |sort, cx| {
                            view.update(cx, |view, cx| {
                                view.sort = sort;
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

/// What can be done with a wished game that has no page, because it is not in the catalogue.
pub fn open_wish(game: PlatformGame, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .title(game.name.clone())
            .w(px(560.))
            .centered()
            .child(wish_details(&game, cx))
    });
}

fn wish_details(game: &PlatformGame, cx: &mut App) -> impl IntoElement + use<> {
    let state = AppState::get(cx);
    let price = account_price(game, state).cloned();
    let title = format::fold(&game.name);
    let same_title = state
        .library
        .games
        .iter()
        .any(|known| format::fold(&known.data.title) == title);
    let page = match game.platform {
        Platform::Steam => Some((
            "Abrir na Steam",
            format!("https://store.steampowered.com/app/{}", game.external_id),
        )),
        Platform::Vndb => Some((
            "Abrir no VNDB",
            format!("https://vndb.org/{}", game.external_id),
        )),
        // The wishlist mixes two kinds of id, each with an address of its own.
        Platform::Playstation => None,
    };
    let add = |id: &'static str, label: &'static str, status| {
        let request = AddPlatformGame {
            platform: game.platform,
            external_id: game.external_id.clone(),
            game_id: None,
            status: Some(status),
        };
        Button::new(id).label(label).on_click(move |_, window, cx| {
            let request = request.clone();
            window.close_dialog(cx);
            change(window, cx, "Catálogo atualizado", move |api| {
                api.add_platform_game(request)
            });
        })
    };
    let link = {
        let game = game.clone();
        Button::new("link").on_click(move |_, window, cx| {
            window.close_dialog(cx);
            LinkDialog::open(game.clone(), window, cx);
        })
    };
    let actions = if same_title {
        // Adding it would make a second copy of that game.
        vec![link.primary().label("Vincular ao catálogo")]
    } else {
        vec![
            add("backlog", "Pôr no backlog", GameStatus::Backlog).primary(),
            add("keep", "Guardar no catálogo", GameStatus::Wishlist),
            link.ghost().label("Já está no catálogo"),
        ]
    };
    let hide = game.clone();
    let shape = Shape::of(game.platform);
    let width = match shape {
        Shape::Wide => px(220.),
        Shape::Square | Shape::Portrait => px(140.),
    };
    v_flex()
        .pt_2()
        .gap_5()
        .child(
            h_flex()
                .items_start()
                .gap_5()
                .child(artwork(
                    &game.name,
                    game.image_url.as_deref(),
                    game.image_explicit,
                    shape,
                    width,
                    cx,
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(format::platform(game.platform))
                        .children(account_details(game).into_iter().map(|text| {
                            div().text_sm().text_color(color(theme::MUTED)).child(text)
                        }))
                        .children(price.map(|price| {
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(theme::STRONG))
                                        .child(price.current_formatted),
                                )
                                .when(price.discount_percent > 0, |this| {
                                    this.child(discount_badge(price.discount_percent))
                                })
                        })),
                ),
        )
        .child(h_flex().flex_wrap().gap_2().children(actions))
        .child(
            h_flex()
                .gap_2()
                .children(page.map(|(label, url)| {
                    Button::new("page")
                        .ghost()
                        .icon(IconName::ExternalLink)
                        .label(label)
                        .on_click(move |_, _, cx| cx.open_url(&url))
                }))
                .child(
                    Button::new("hide")
                        .ghost()
                        .icon(IconName::EyeOff)
                        .label("Ocultar")
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            set_hidden(&hide, true, window, cx);
                        }),
                ),
        )
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use gamelog_shared::{
        AccountList, Game, GameInput, GameStatus, Library, Platform, PlatformGame,
    };

    use super::{Source, gather};

    fn game(id: i64, title: &str, status: GameStatus) -> Game {
        Game {
            id,
            data: GameInput {
                title: title.into(),
                status: Some(status),
                ..GameInput::default()
            },
            time_to_beat: None,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        }
    }

    fn wished(platform: Platform, name: &str, game_id: Option<i64>) -> PlatformGame {
        PlatformGame {
            list: AccountList::Wishlist,
            game_id,
            ..PlatformGame::new(platform, name.into(), name.into())
        }
    }

    #[test]
    fn leaves_to_the_catalogue_only_what_no_account_wishes_for() {
        let library = Library {
            games: vec![
                game(1, "Linked", GameStatus::Wishlist),
                game(2, "Same Title", GameStatus::Wishlist),
                game(3, "Unlinked", GameStatus::Wishlist),
                game(4, "Hidden", GameStatus::Wishlist),
                game(5, "Nowhere Else", GameStatus::Wishlist),
                game(6, "To Play", GameStatus::Backlog),
            ],
            platform_games: vec![
                wished(Platform::Steam, "Known by another name", Some(1)),
                wished(Platform::Playstation, "same title", None),
                PlatformGame {
                    unlinked: true,
                    ..wished(Platform::Vndb, "Unlinked", None)
                },
                PlatformGame {
                    hidden: true,
                    ..wished(Platform::Steam, "Hidden", Some(4))
                },
                PlatformGame {
                    list: AccountList::Library,
                    ..wished(Platform::Steam, "Owned", None)
                },
            ],
            finished: vec![],
        };
        let wishes = gather(&library);
        let of = |source| -> Vec<&str> {
            let wishes = wishes.iter().filter(|wish| wish.source() == source);
            wishes.map(|wish| wish.title()).collect()
        };
        assert_eq!(
            of(Source::Account(Platform::Steam)),
            ["Known by another name"]
        );
        assert_eq!(of(Source::Account(Platform::Playstation)), ["same title"]);
        assert_eq!(of(Source::Account(Platform::Vndb)), ["Unlinked"]);
        assert_eq!(
            of(Source::Catalogue),
            ["Unlinked", "Hidden", "Nowhere Else"]
        );
    }
}
