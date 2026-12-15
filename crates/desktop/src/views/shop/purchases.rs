//! The local JAST collection. Only a request for files needs the store to answer.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon,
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
    playing::Stage,
    state::{AppState, SettingsTab, sync_account},
    theme::{self, Tone, TypeScale as _, color},
    views::{
        download_dialog::{DownloadDialog, Offer},
        tiles::{GRID_GAP, PAGE_PADDING, columns},
        wish_dialog,
    },
    widgets::{Shape, artwork, choice, choices, empty_state, meter, play_button_icon},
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
            .secondary()
            .icon(IconName::RefreshCw)
            .tooltip("Sincronizar a conta")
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

/// What tells an addition from its game, which the store puts in one name: "Tokyo Necro" and "18+
/// Content DLC" of "Tokyo Necro - 18+ Content DLC".
fn split_name(game: &PlatformGame) -> (&str, Option<&str>) {
    let rest = (game.alternative_titles.iter())
        .filter(|_| game.is_addition)
        .find_map(|base| Some((base.len(), game.name.strip_prefix(base.as_str())?)));
    match rest {
        Some((at, rest)) => {
            let kind = rest.trim_start_matches([' ', '-', '–', '—']);
            (&game.name[..at], Some(kind).filter(|kind| !kind.is_empty()))
        }
        None => (&game.name, None),
    }
}

/// How the game stands on this computer, in a word.
fn standing(offer: Option<&Offer>) -> (String, Tone) {
    match offer {
        Some(Offer::Follow(progress)) => (progress.clone(), theme::ACCENT),
        Some(Offer::Play(_, Stage::Idle)) => ("Pronto para jogar".into(), theme::SUCCESS),
        Some(Offer::Play(..)) => ("Aberto agora".into(), theme::SUCCESS),
        Some(Offer::Open | Offer::Folder(_)) => ("Baixado".into(), theme::SUCCESS),
        Some(Offer::Choose) => ("Não baixado".into(), theme::MUTED),
        None => ("Indisponível".into(), theme::MUTED),
    }
}

/// Under the cover: two lines of the name and one of how it stands. Fixed, as the list builds only
/// the lines in sight.
const INFO_HEIGHT: Pixels = px(58.);

/// The cover leads to what the game is, and the one button beside the name to what can be done with
/// it. The button is an icon: a whole line of "Baixar" under every cover outweighed the art.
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
    let offer = if game.is_addition {
        Some(Offer::of_addition(game, state))
    } else {
        Offer::of(game, state)
    };
    let coming = state
        .downloads
        .any_of(&game.external_id)
        .filter(|item| item.is_pending())
        .and_then(|item| item.share())
        // Before anything came it would be an empty line over the art.
        .filter(|share| *share > 0.);
    let (name, kind) = split_name(game);
    let (note, tint) = match (kind, standing(offer.as_ref())) {
        // What the DLC is matters more than that it is still to come, which the button says.
        (Some(kind), _) if matches!(offer, Some(Offer::Choose)) => (kind.to_owned(), theme::MUTED),
        (_, standing) => standing,
    };
    let action = offer.map(|offer| match offer {
        Offer::Play(played, _) => play_button_icon("action", played, cx).into_any_element(),
        offer => {
            let game = game.clone();
            Button::new("action")
                .secondary()
                .icon(offer.icon())
                .tooltip(offer.label())
                .disabled(matches!(offer, Offer::Choose) && !connected)
                .on_click(move |_, window, cx| offer.act(&game, window, cx))
                .into_any_element()
        }
    });
    // Once the main action follows or plays a download, keep its other files available. Over the
    // cover, as beside the other button it left the name too little room.
    let files =
        (connected && !game.is_addition && state.downloads.game_of(&game.external_id).is_some())
            .then(|| {
                let game = game.clone();
                Button::new("files")
                    .secondary()
                    .icon(IconName::Ellipsis)
                    .tooltip("Ver todos os arquivos")
                    .on_click(move |_, window, cx| {
                        // The cover under it opens the game.
                        cx.stop_propagation();
                        DownloadDialog::open(game.clone(), window, cx);
                    })
            });
    let opens = {
        let game = game.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| match (
            game.is_addition,
            game.game_id,
        ) {
            (true, _) if connected => DownloadDialog::open(game.clone(), window, cx),
            (true, _) => AppState::open_settings(SettingsTab::Integrations, cx),
            (false, Some(id)) => AppState::open_game(id, cx),
            (false, None) => wish_dialog::open(game.clone(), window, cx),
        }
    };
    v_flex()
        .id(SharedString::from(format!("purchase-{}", game.external_id)))
        .flex_none()
        .w(width)
        .gap_2()
        .child(
            div()
                .id("cover")
                .relative()
                .cursor_pointer()
                .hover(|this| this.opacity(0.85))
                .child(cover)
                .children(coming.map(|share| {
                    div()
                        .absolute()
                        .left_2()
                        .right_2()
                        .bottom_2()
                        .child(meter(share, color(theme::ACCENT)))
                }))
                .children(files.map(|files| div().absolute().top_2().right_2().child(files)))
                .on_click(opens.clone()),
        )
        .child(
            h_flex()
                .h(INFO_HEIGHT)
                .items_start()
                .gap_2()
                .child(
                    v_flex()
                        .id("info")
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .child(
                            div()
                                .line_clamp(2)
                                .text_ellipsis()
                                .text_step(theme::CAPTION)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(name.to_owned()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_step(theme::LABEL)
                                .text_color(color(tint))
                                .child(note),
                        )
                        .on_click(opens),
                )
                .children(action),
        )
}

#[cfg(test)]
mod tests {
    use super::{counts, matching, split_name};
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

    #[test]
    fn an_addition_is_named_apart_from_its_game() {
        let mut patch = PlatformGame::new(
            Platform::Jast,
            "3".into(),
            "Rain –Lost – DLC [Steam]".into(),
        );
        assert_eq!(split_name(&patch), ("Rain –Lost – DLC [Steam]", None));
        patch.is_addition = true;
        patch.alternative_titles.push("Rain –Lost".into());
        assert_eq!(split_name(&patch), ("Rain –Lost", Some("DLC [Steam]")));
        patch.alternative_titles = vec!["Outro".into()];
        assert_eq!(split_name(&patch).1, None);
    }
}
