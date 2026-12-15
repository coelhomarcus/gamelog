//! The local JAST collection. Only a request for files needs the store to answer.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{AccountList, Platform, PlatformGame};

use crate::{
    format,
    nav::Route,
    state::{AppState, SettingsTab, sync_account},
    theme::{self, TypeScale as _, color},
    views::{
        download_dialog::{DownloadDialog, Offer, addition_action},
        tiles::{GRID_GAP, PAGE_PADDING, columns},
        wish_dialog,
    },
    widgets::{
        ICON_BUTTON, Shape, Soft as _, artwork, choice, choices, empty_state, icon_only,
        installing, play_button_small,
    },
};

pub(super) struct Purchases {
    search: Entity<InputState>,
    _changed: Subscription,
    additions: bool,
    syncing: bool,
    scroll: UniformListScrollHandle,
}

fn owned(games: &[PlatformGame]) -> impl Iterator<Item = &PlatformGame> {
    games.iter().filter(|game| {
        game.platform == Platform::Jast && game.list == AccountList::Library && !game.hidden
    })
}

pub(super) fn counts(games: &[PlatformGame]) -> (usize, usize) {
    owned(games).fold((0, 0), |(games, extras), game| {
        if game.is_addition {
            (games, extras + 1)
        } else {
            (games + 1, extras)
        }
    })
}

fn matching(games: &[PlatformGame], additions: bool, query: &str) -> Vec<PlatformGame> {
    let mut found: Vec<_> = owned(games)
        .filter(|game| game.is_addition == additions)
        .filter(|game| {
            std::iter::once(&game.name)
                .chain(&game.alternative_titles)
                .any(|title| format::matches(title, query))
        })
        .cloned()
        .collect();
    found.sort_by_cached_key(|game| format::fold(&game.name));
    found
}

impl Purchases {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar por título"));
        Self {
            _changed: cx.subscribe(&search, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.reset_scroll(cx);
                }
            }),
            search,
            additions: false,
            syncing: false,
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn reset_scroll(&self, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn account(&self, configured: bool, cx: &mut Context<Self>) -> Button {
        if !configured {
            return Button::new("connect-jast")
                .primary()
                .label("Conectar conta")
                .on_click(|_, _, cx| AppState::open_settings(SettingsTab::Integrations, cx));
        }
        Button::new("sync-jast")
            .soft()
            .icon(IconName::RefreshCw)
            .label("Sincronizar")
            .disabled(self.syncing)
            .loading(self.syncing)
            .on_click(cx.listener(|this, _, window, cx| {
                if std::mem::replace(&mut this.syncing, true) {
                    return;
                }
                cx.notify();
                let view = cx.entity().downgrade();
                sync_account(Platform::Jast, window, cx, move |cx| {
                    view.update(cx, |this, cx| {
                        this.syncing = false;
                        cx.notify();
                    })
                    .ok();
                });
            }))
    }
}

impl Render for Purchases {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let configured = state.is_configured(Platform::Jast);
        let all = &state.library.platform_games;
        let (games, extras) = counts(all);
        if games + extras == 0 {
            let empty = if configured {
                empty_state(
                    IconName::Gamepad2,
                    "Nenhuma compra visível",
                    "Sincronize sua conta para buscar os jogos e adicionais da JAST Store.",
                )
            } else {
                empty_state(
                    IconName::Unplug,
                    "Conecte sua conta da JAST Store",
                    "Acesse seus jogos, patches e extras e escolha o que baixar por aqui.",
                )
            };
            return empty.child(self.account(configured, cx));
        }
        let additions = games == 0 || (extras > 0 && self.additions);
        let found = matching(all, additions, &self.search.read(cx).value());
        let filters = [(false, "Jogos", games), (true, "DLCs e patches", extras)]
            .into_iter()
            .filter(|(_, _, count)| *count > 0)
            .map(|(extra, name, count)| {
                choice(name, format!("{name}  {count}"), additions == extra).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.additions = extra;
                        this.reset_scroll(cx);
                    },
                ))
            })
            .collect::<Vec<_>>();
        let tools = h_flex()
            .flex_none()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .px(PAGE_PADDING)
            .py_4()
            .child(choices(filters))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().w(px(200.)).child(
                            Input::new(&self.search)
                                .prefix(Icon::new(IconName::Search).size_4())
                                .cleanable(true),
                        ),
                    )
                    .child(self.account(configured, cx)),
            );
        let page = v_flex().flex_1().min_h_0().child(tools);
        if found.is_empty() {
            return page.child(empty_state(
                IconName::Search,
                "Nenhum resultado",
                "Tente outro título ou limpe o filtro.",
            ));
        }
        let (columns, width) = columns(Shape::Tall, window);
        let list = uniform_list(
            "jast-purchases",
            found.len().div_ceil(columns),
            move |range, _, cx| {
                range
                    .map(|line| {
                        let start = line * columns;
                        let end = (start + columns).min(found.len());
                        let cards = found[start..end].iter().map(|game| card(game, width, cx));
                        h_flex()
                            .items_start()
                            .px(PAGE_PADDING)
                            .pb(GRID_GAP)
                            .gap(GRID_GAP)
                            .children(cards)
                            .into_any_element()
                    })
                    .collect()
            },
        );
        page.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    list.track_scroll(&self.scroll)
                        .size_full()
                        .pr(theme::SCROLL_GUTTER),
                )
                .vertical_scrollbar(&self.scroll),
        )
    }
}

fn card(game: &PlatformGame, width: Pixels, cx: &mut App) -> Stateful<Div> {
    let cover = artwork(
        &game.name,
        game.cover(),
        game.cover_explicit(),
        Shape::Tall,
        width,
        cx,
    );
    let state = AppState::get(cx);
    let connected = state.is_configured(Platform::Jast);
    let action = Button::new("action").small().w_full();
    let button = if game.is_addition {
        let missing = state.downloads.any_of(&game.external_id).is_none();
        addition_action(action.soft().disabled(missing && !connected), game, state)
            .into_any_element()
    } else {
        match Offer::of(game, state) {
            Some(Offer::Play(played, _)) => play_button_small("play", played, cx)
                .w_full()
                .into_any_element(),
            Some(offer) => {
                let game = game.clone();
                let action = match offer {
                    Offer::Choose => installing(action, cx).disabled(!connected),
                    _ => action.soft(),
                };
                action
                    .icon(offer.icon())
                    .label(offer.label())
                    .on_click(move |_, window, cx| offer.act(&game, window, cx))
                    .into_any_element()
            }
            None => action
                .soft()
                .disabled(true)
                .label("Indisponível")
                .into_any_element(),
        }
    };
    // Once the main action follows or plays a download, keep its other files available.
    let files =
        (connected && !game.is_addition && state.downloads.game_of(&game.external_id).is_some())
            .then(|| {
                let game = game.clone();
                icon_only(
                    Button::new("files").secondary().small(),
                    IconName::Ellipsis,
                    ICON_BUTTON,
                )
                .tooltip("Ver todos os arquivos")
                .on_click(move |_, window, cx| DownloadDialog::open(game.clone(), window, cx))
            });
    let game = game.clone();
    v_flex()
        .id(SharedString::from(format!("purchase-{}", game.external_id)))
        .flex_none()
        .w(width)
        .gap_2()
        .child(
            v_flex()
                .id("info")
                .gap_2()
                .cursor_pointer()
                .hover(|this| this.text_color(color(theme::ACCENT)))
                .child(cover)
                .child(
                    div()
                        .h(theme::CAPTION.line * 2.)
                        .line_clamp(2)
                        .text_step(theme::CAPTION)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(game.name.clone()),
                )
                .on_click(
                    move |_, window, cx| match (game.is_addition, game.game_id) {
                        (true, _) if connected => DownloadDialog::open(game.clone(), window, cx),
                        (true, _) => AppState::open_settings(SettingsTab::Integrations, cx),
                        (false, Some(id)) => AppState::navigate(Route::Game(id), cx),
                        (false, None) => wish_dialog::open(game.clone(), window, cx),
                    },
                ),
        )
        .child(
            h_flex()
                .gap_1()
                .child(div().flex_1().min_w_0().child(button))
                .children(files),
        )
}

#[cfg(test)]
mod tests {
    use super::{counts, matching};
    use uroboros_shared::{AccountList, Platform, PlatformGame};

    #[test]
    fn purchases_exclude_hidden_games_wishes_and_other_stores() {
        let game = PlatformGame::new(Platform::Jast, "1".into(), "Rain".into());
        let mut hidden = game.clone();
        hidden.hidden = true;
        let mut wish = game.clone();
        wish.list = AccountList::Wishlist;
        let mut steam = game.clone();
        steam.platform = Platform::Steam;
        let all = [steam, hidden, wish, game.clone()];
        assert_eq!(counts(&all), (1, 0));
        assert_eq!(matching(&all, false, ""), [game]);
    }

    #[test]
    fn patches_are_searchable_by_base_title_but_never_listed_as_games() {
        let mut patch = PlatformGame::new(Platform::Jast, "2".into(), "Extra".into());
        patch.is_addition = true;
        patch.alternative_titles.push("Chuva de verão".into());
        let all = [patch.clone()];
        assert_eq!(counts(&all), (0, 1));
        assert!(matching(&all, false, "").is_empty());
        assert_eq!(matching(&all, true, "VERAO"), [patch]);
        assert!(matching(&all, true, "winter").is_empty());
    }
}
