//! A game not in the catalogue, so it has no page: one of an account, wished or played there, or one
//! a store sells. Laid out like the page of a store: the screenshots, what the game is, and what to
//! do about it.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AccountList, AddPlatformGame, GameInput, GameStatus, Platform, PlatformGame, Provider, Reviews,
    SearchResult, Store, StoreItem, StoreOffer, TrendingGame,
};

use crate::{
    api::Subject,
    format,
    grow::grow,
    nav::Route,
    playing,
    state::{AppState, Presentation, add_to_catalogue, install_on_steam, set_hidden, submit},
    theme::{self, TypeScale as _, color},
    views::{
        add_game::{found_game, typed_game},
        download_dialog::Offer,
        finished_form::FinishedForm,
        friends,
        gallery::{self, Gallery},
        game_form::GameForm,
        link::LinkDialog,
        platforms::account_details,
        translation,
        wishlist::account_price,
    },
    widgets::{
        Shape, Soft as _, artwork, dialog_title, discount_badge, installing, placeholder,
        platform_icon, tag,
    },
};

const MAX_WIDTH: Pixels = px(1140.);
const SIDE_WIDTH: Pixels = px(310.);
const GAP: Pixels = px(22.);
/// What the line of the price and the buttons under the screenshots takes, with its gaps.
const BELOW: Pixels = px(96.);
/// Of a line of the facts and of the description, so what waits for them is as tall.
const FACT_LINE: Pixels = px(20.);
const SUMMARY_LINE: Pixels = px(18.);

/// A game the friends are playing, as the store of Steam would list it. Its price is asked apart.
pub fn on_steam(game: &TrendingGame) -> StoreItem {
    StoreItem {
        store: Store::Steam,
        id: game.steam_app_id.to_string(),
        name: game.name.clone(),
        image_url: game.image_url.clone(),
        image_explicit: false,
        offer: None,
        is_free: false,
        upcoming: None,
        url: format!("https://store.steampowered.com/app/{}", game.steam_app_id),
    }
}

/// What the dialog is about.
enum Shown {
    Account(PlatformGame),
    Store(StoreItem),
}

impl Shown {
    fn name(&self) -> &str {
        match self {
            Self::Account(game) => &game.name,
            Self::Store(game) => &game.name,
        }
    }
}

pub fn open(game: PlatformGame, window: &mut Window, cx: &mut App) {
    show(Shown::Account(game), window, cx);
}

pub fn open_store(game: StoreItem, window: &mut Window, cx: &mut App) {
    show(Shown::Store(game), window, cx);
}

fn show(shown: Shown, window: &mut Window, cx: &mut App) {
    let (subject, steam_app) = match &shown {
        Shown::Account(game) => (
            Subject::Account(game.platform, game.external_id.clone()),
            steam_app_of(game, AppState::get(cx)),
        ),
        Shown::Store(game) => (
            Subject::Store(game.store, game.id.clone(), game.name.clone()),
            game.steam_app_id(),
        ),
    };
    let unpriced_app = match &shown {
        Shown::Store(game) if game.offer.is_none() && !game.is_free => game.steam_app_id(),
        Shown::Store(_) | Shown::Account(_) => None,
    };
    AppState::global(cx).update(cx, |state, cx| {
        state.load_presentation(subject.clone(), cx);
        if let Some(app_id) = steam_app {
            state.load_owners(app_id, cx);
        }
        // The prices of the wishlist and of the shelves are already known; this one was never asked
        // for.
        if let Some(app_id) = unpriced_app {
            state.load_price(app_id, cx);
        }
    });
    let title = SharedString::from(shown.name().to_owned());
    let view = cx.new(|cx| WishDialog {
        steam_app,
        gallery: cx.new(|cx| Gallery::new(subject.clone(), 0, false, cx)),
        _state_changed: cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
        subject,
        shown,
    });
    let focus = view.read(cx).gallery.read(cx).focus_handle();
    crate::widgets::open_dialog(window, cx, move |dialog, window, _| {
        dialog
            .title(dialog_title(title.clone(), None))
            .w(content_width(window) + theme::DIALOG_FRAME)
            .centered()
            // Enter would close it, as if something had been confirmed.
            .on_ok(|_, _, _| false)
            .child(view.clone())
    });
    // The dialog takes the focus when it opens, and the arrow keys need it on the screenshots.
    window.defer(cx, move |window, cx| window.focus(&focus, cx));
}

/// The Steam app of an account game: its own on Steam, or that of the catalogue game it is linked to.
fn steam_app_of(game: &PlatformGame, state: &AppState) -> Option<i64> {
    match game.platform {
        Platform::Steam => game.external_id.parse().ok(),
        Platform::Playstation | Platform::Vndb | Platform::Jast => {
            state.steam_app_of(game.game_id?)
        }
    }
}

fn content_width(window: &Window) -> Pixels {
    (window.viewport_size().width - px(80.))
        .min(MAX_WIDTH)
        .floor()
        - theme::DIALOG_FRAME
}

struct WishDialog {
    subject: Subject,
    shown: Shown,
    /// The Steam app it is, to tell which friends own it.
    steam_app: Option<i64>,
    gallery: Entity<Gallery>,
    _state_changed: Subscription,
}

impl WishDialog {
    /// What the game is, beside the screenshots.
    /// As tall as the screenshots: what does not fit scrolls, so the dialog keeps its size
    /// however much the store and the friends have to say.
    fn side(
        &self,
        height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let column = SIDE_WIDTH - theme::SCROLL_GUTTER;
        let presentation = AppState::get(cx).presentations.get(&self.subject).cloned();
        let pending = matches!(presentation, None | Some(Presentation::Pending));
        let showcase = match presentation {
            Some(Presentation::Ready(showcase)) => showcase,
            _ => Default::default(),
        };
        let (shape, image_url, explicit, wished_since) = match &self.shown {
            Shown::Account(game) => (
                Shape::in_store(game.platform),
                game.image_url.as_deref(),
                game.image_explicit,
                game.added_at.filter(|_| game.list == AccountList::Wishlist),
            ),
            Shown::Store(game) => (
                Shape::of_store(game.store),
                game.image_url.as_deref(),
                game.image_explicit,
                None,
            ),
        };
        let width = match shape {
            Shape::Wide | Shape::Capsule => column,
            Shape::Square | Shape::Portrait | Shape::Tall => px(150.),
        };
        let image = artwork(self.shown.name(), image_url, explicit, shape, width, cx);
        let text = |value: String| div().child(value).into_any_element();
        // What the store has not answered yet takes its place in blocks of its lines, so nothing
        // moves when it comes.
        let waiting = |lines: &[f32]| {
            (v_flex().children(lines.iter().map(|share| {
                h_flex()
                    .h(FACT_LINE)
                    .child(placeholder().w(relative(*share)).h(px(11.)))
            })))
            .into_any_element()
        };
        let later = |value: Option<AnyElement>, lines: &[f32]| match value {
            None if pending => Some(waiting(lines)),
            value => value,
        };
        let names = |names: Vec<String>| (!names.is_empty()).then(|| text(names.join(", ")));
        // Which of the stores this is, for one that looks the same whichever it is.
        let store = match &self.shown {
            Shown::Store(game) => Some(game.store.platform()),
            Shown::Account(_) => None,
        };
        let facts = [
            (
                "Loja",
                store.map(|platform| {
                    h_flex()
                        .gap_1p5()
                        .child(platform_icon(platform).size_4())
                        .child(format::platform(platform))
                        .into_any_element()
                }),
            ),
            (
                "Avaliações",
                later(showcase.reviews.map(reviews), &[0.6, 0.45]),
            ),
            (
                "Lançamento",
                later(
                    showcase.release_date.map(|date| text(format::date(date))),
                    &[0.4],
                ),
            ),
            ("Desenvolvedora", later(names(showcase.developers), &[0.55])),
            ("Distribuidora", later(names(showcase.publishers), &[0.5])),
            (
                "Desejado desde",
                wished_since.map(|date| text(format::date(date.date_naive()))),
            ),
        ];
        let facts = facts.into_iter().filter_map(|(label, value)| {
            Some(
                h_flex()
                    .items_start()
                    .gap_3()
                    .text_step(theme::CAPTION)
                    .line_height(FACT_LINE)
                    .child(
                        div()
                            .flex_none()
                            .w(px(112.))
                            .text_color(color(theme::MUTED))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(color(theme::STRONG))
                            .child(value?),
                    ),
            )
        });
        let facts: Vec<_> = facts.collect();
        let key = format!("wish-{:?}", self.subject);
        let summary = showcase.summary.map(|summary| {
            let readable = translation::readable(&key, &summary, window, cx);
            v_flex()
                .gap_2()
                .children(readable.switch)
                .child(
                    div()
                        .text_step(theme::CAPTION)
                        .line_height(SUMMARY_LINE)
                        .child(readable.text),
                )
                .children(readable.note)
        });
        // The description, or the lines that wait for it: as long as it runs, it is eased into.
        let summary = grow(
            SharedString::from(format!("{key}-summary")),
            v_flex().children(summary).when(pending, |this| {
                // Lines of the description, as tall as its text runs.
                this.child(v_flex().children([1., 0.95, 1., 0.6].map(|share| {
                    h_flex()
                        .h(SUMMARY_LINE)
                        .child(placeholder().w(column * share).h(px(11.)))
                })))
            }),
            window,
            cx,
        );
        let owners = grow(
            SharedString::from(format!("{key}-owners")),
            div().children(friends::owners(self.steam_app, cx)),
            window,
            cx,
        );
        v_flex()
            .flex_none()
            .w(SIDE_WIDTH)
            .h(height)
            .pr(theme::SCROLL_GUTTER)
            .overflow_y_scrollbar()
            .gap_4()
            .child(image)
            .child(summary)
            .child(v_flex().gap_1p5().children(facts))
            .child(owners)
            .when(!showcase.tags.is_empty(), |this| {
                this.child(
                    h_flex()
                        .flex_wrap()
                        .gap_1p5()
                        .children(showcase.tags.into_iter().map(tag)),
                )
            })
    }

    /// The price with the page of the game beside it, and the ways into the catalogue. One line:
    /// a line of its own for the page of the store was mostly empty.
    fn offer(&self, cx: &App) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let title = format::fold(self.shown.name());
        let same_title = state
            .library
            .games
            .iter()
            .find(|known| format::fold(&known.data.title) == title)
            .map(|known| known.id);
        let (price, actions, unpriced) = match &self.shown {
            Shown::Account(game) => {
                // What a game the user has already costs does not matter; what they did with it does.
                let wished = game.list == AccountList::Wishlist;
                (
                    account_price(game, state)
                        .filter(|_| wished)
                        .cloned()
                        .map(StoreOffer::from),
                    (launch(game, state, cx).into_iter())
                        .chain(download(game, state, cx))
                        .chain(account_actions(game, same_title.is_some()))
                        .collect(),
                    match game.platform {
                        _ if !wished => account_details(game).join(" · "),
                        Platform::Steam => "Sem preço na Steam agora".to_owned(),
                        Platform::Playstation => "Na sua wishlist da PlayStation".to_owned(),
                        Platform::Vndb => "Na sua wishlist do VNDB".to_owned(),
                        Platform::Jast => "Na sua wishlist da JAST Store".to_owned(),
                    },
                )
            }
            Shown::Store(game) => (
                game.offer.clone().or_else(|| {
                    let price = state.prices.get(&game.steam_app_id()?)?;
                    Some(StoreOffer::from(price.clone()))
                }),
                store_actions(game, same_title),
                {
                    let store = format::platform(game.store.platform());
                    if game.is_free {
                        format!("Gratuito na {store}")
                    } else if game.upcoming.is_some() {
                        format!("Ainda sem preço na {store}")
                    } else {
                        format!("Sem preço na {store} agora")
                    }
                },
            ),
        };
        let price = match price {
            Some(price) => price_tag(price).into_any_element(),
            None => div()
                .text_color(color(theme::MUTED))
                .child(unpriced)
                .into_any_element(),
        };
        h_flex()
            .flex_wrap()
            .justify_between()
            .gap_4()
            .p_4()
            .rounded(theme::RADIUS_LG)
            .bg(color(theme::RAISED))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_4()
                    .child(price)
                    .child(h_flex().gap_2().children(self.links())),
            )
            .child(h_flex().flex_wrap().gap_2().children(actions))
    }

    /// The store page and the option to hide a game from its account.
    fn links(&self) -> Vec<Button> {
        let (page, hide) = match &self.shown {
            Shown::Account(game) => (
                match game.platform {
                    Platform::Steam => Some((
                        "Abrir na Steam",
                        format!("https://store.steampowered.com/app/{}", game.external_id),
                    )),
                    Platform::Vndb => Some((
                        "Abrir no VNDB",
                        format!("https://vndb.org/{}", game.external_id),
                    )),
                    // The wishlist mixes two kinds of id, each with an address of its own, and the
                    // pages of JAST Store go by a code it does not give with the games.
                    Platform::Playstation | Platform::Jast => None,
                },
                Some(game.clone()),
            ),
            // Only a game of an account can be hidden from it.
            Shown::Store(game) => (
                Some((
                    match game.store {
                        Store::Steam => "Abrir na Steam",
                        Store::Jast => "Abrir na JAST Store",
                    },
                    game.url.clone(),
                )),
                None,
            ),
        };
        let page = page.map(|(label, url)| {
            Button::new("page")
                .soft()
                .icon(IconName::ExternalLink)
                .label(label)
                .on_click(move |_, _, cx| cx.open_url(&url))
        });
        let hide = hide.map(|hide| {
            Button::new("hide")
                .soft()
                .icon(IconName::EyeOff)
                .label("Ocultar")
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    set_hidden(&hide, true, window, cx);
                })
        });
        page.into_iter().chain(hide).collect()
    }
}

/// A Steam game the account owns starts, or installs, through Steam.
fn launch(game: &PlatformGame, state: &AppState, cx: &App) -> Option<Button> {
    if game.platform != Platform::Steam || game.list == AccountList::Wishlist {
        return None;
    }
    let app_id: i64 = game.external_id.parse().ok()?;
    let name = game.name.clone();
    let button = if state.installed.contains_key(&app_id) {
        let played = state.played_app(app_id);
        let stage = state.stage_of(played);
        Button::new("play")
            .primary()
            .icon(stage.icon())
            .label(stage.label())
            .disabled(stage.is_waiting())
            .on_click(move |_, window, cx| playing::toggle(played, window, cx))
    } else {
        installing(Button::new("install"), cx)
            .icon(IconName::Download)
            .label("Instalar na Steam")
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                install_on_steam(app_id, &name, window, cx);
            })
    };
    Some(button)
}

/// The way to the files of a game of JAST Store.
fn download(game: &PlatformGame, state: &AppState, cx: &App) -> Option<Button> {
    let offer = Offer::of(game, state)?;
    let game = game.clone();
    let button = Button::new("download")
        .when(matches!(offer, Offer::Choose), |this| installing(this, cx))
        .icon(offer.icon())
        .label(offer.label())
        .on_click(move |_, window, cx| {
            // The button of a game that is here follows it, so it stays on screen.
            if !matches!(offer, Offer::Play(..)) {
                window.close_dialog(cx);
            }
            offer.act(&game, window, cx);
        });
    Some(button)
}

/// An account game joins the catalogue linked to the account, or is linked to a game already there.
fn account_actions(game: &PlatformGame, same_title: bool) -> Vec<Button> {
    let link = {
        let game = game.clone();
        Button::new("link").on_click(move |_, window, cx| {
            window.close_dialog(cx);
            LinkDialog::open(game.clone(), window, cx);
        })
    };
    if same_title {
        // Adding it would make a second copy of that game.
        return vec![link.primary().label("Vincular ao Diário")];
    }
    let backlog = || {
        add("backlog", game, Some(GameStatus::Backlog))
            .primary()
            .icon(IconName::Layers)
            .label("Pôr no backlog")
    };
    // As on the page of the account: what the account says the user did with it comes first.
    let (keep, main) = match game.list {
        AccountList::Wishlist => (
            add("keep", game, Some(GameStatus::Wishlist)).label("Guardar no catálogo"),
            backlog(),
        ),
        list => {
            let main = match list {
                AccountList::Finished => finished(game),
                AccountList::Playing => with_status(game, GameStatus::Playing, "Pôr em jogando"),
                AccountList::Paused => with_status(game, GameStatus::Paused, "Pôr em pausados"),
                AccountList::Dropped => with_status(game, GameStatus::Dropped, "Pôr em largados"),
                AccountList::Library | AccountList::Wishlist => backlog(),
            };
            (add("keep", game, None).label("Adicionar ao Diário"), main)
        }
    };
    vec![link.soft().label("Já está no Diário"), keep, main]
}

fn with_status(game: &PlatformGame, status: GameStatus, label: &'static str) -> Button {
    add("main", game, Some(status)).primary().label(label)
}

/// Opens the form for the user to confirm the playthrough.
fn finished(game: &PlatformGame) -> Button {
    let source = game.clone();
    Button::new("finish")
        .primary()
        .icon(IconName::Trophy)
        .label("Zerei")
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            FinishedForm::open_from_account(&source, window, cx);
        })
}

/// A game in no account has nothing to link: it joins the catalogue through the form.
fn store_actions(game: &StoreItem, known: Option<i64>) -> Vec<Button> {
    match known {
        Some(id) => vec![
            Button::new("open")
                .primary()
                .label("Abrir no Diário")
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    AppState::navigate(Route::Game(id), cx);
                }),
        ],
        None => vec![
            fill("keep", game, GameStatus::Wishlist)
                .icon(IconName::Heart)
                .label("Adicionar aos desejados"),
            fill("backlog", game, GameStatus::Backlog)
                .primary()
                .icon(IconName::Layers)
                .label("Pôr no backlog"),
        ],
    }
}

/// Opens the form for a new game, filled in from who knows the games of its store best, as the
/// search would.
fn fill(id: &'static str, game: &StoreItem, status: GameStatus) -> Button {
    let game = game.clone();
    let provider = match game.store {
        Store::Steam => Provider::Steam,
        // It sells visual novels, and says nothing of them that a catalogue needs.
        Store::Jast => Provider::Vndb,
    };
    Button::new(id).on_click(move |_, window, cx| {
        window.close_dialog(cx);
        let game = game.clone();
        let query = game.name.clone();
        submit(
            window,
            cx,
            move |api| api.search(provider, query),
            move |result, window, cx| {
                let found = result.unwrap_or_default();
                GameForm::open_new(new_game(&game, &found, status), window, cx);
            },
        );
    })
}

/// What the form for a game of a store starts with: what was `found` of it or, without that, the
/// little the store said.
fn new_game(game: &StoreItem, found: &[SearchResult], status: GameStatus) -> GameInput {
    let known = match game.store {
        Store::Steam => found.iter().find(|found| found.external_id == game.id),
        // Only the name says which one it is, so two of the same name are none.
        Store::Jast => {
            let name = format::fold(&game.name);
            let mut same = found.iter().filter(|found| {
                std::iter::once(&found.title)
                    .chain(&found.alternative_titles)
                    .any(|title| format::fold(title) == name)
            });
            same.next().filter(|_| same.next().is_none())
        }
    };
    let input = match known {
        Some(found) => found_game(found, status),
        None => GameInput {
            steam_app_id: game.steam_app_id(),
            ..typed_game(&game.name, status)
        },
    };
    GameInput {
        // Both stores sell for the PC, whatever else the game came out for.
        platform: Some("PC".into()),
        ..input
    }
}

impl Render for WishDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The screenshots take the width left, or less on a short window, so that it all fits.
        let room = window.viewport_size().height - theme::DIALOG_CHROME - BELOW;
        let width = (content_width(window) - SIDE_WIDTH - GAP).min(gallery::width_within(room));
        let height = gallery::height(width);
        self.gallery
            .update(cx, |gallery, cx| gallery.set_width(width, cx));
        v_flex()
            .pt_2()
            .gap_5()
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap(GAP)
                    .child(div().w(width).h(height).child(self.gallery.clone()))
                    .child(self.side(height, window, cx)),
            )
            .child(self.offer(cx))
    }
}

fn add(id: &'static str, game: &PlatformGame, status: Option<GameStatus>) -> Button {
    let request = AddPlatformGame {
        platform: game.platform,
        external_id: game.external_id.clone(),
        game_id: None,
        status,
    };
    Button::new(id).on_click(move |_, window, cx| {
        window.close_dialog(cx);
        add_to_catalogue(request.clone(), window, cx);
    })
}

/// The discount, the usual price crossed out and what it costs now.
pub(super) fn price_tag(price: StoreOffer) -> impl IntoElement {
    let on_sale = price.discount_percent > 0;
    h_flex()
        .gap_3()
        .when(on_sale, |this| {
            this.child(discount_badge(price.discount_percent).text_step(theme::LEAD))
        })
        .child(
            v_flex()
                .when(on_sale, |this| {
                    this.child(
                        div()
                            .text_step(theme::LABEL)
                            .text_color(color(theme::MUTED))
                            .line_through()
                            .child(price.initial_formatted),
                    )
                })
                .child(
                    div()
                        .text_step(theme::SUBHEADING)
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(theme::STRONG))
                        .child(price.current_formatted),
                ),
        )
}

/// "Muito positivas", in a colour that says the same, and how many said so.
pub fn reviews(reviews: Reviews) -> AnyElement {
    // Where Steam itself changes from "positive" to "mixed" to "negative".
    let tint = match reviews.percent_positive {
        70.. => theme::SUCCESS,
        40..70 => theme::GOLD,
        _ => theme::DANGER,
    };
    v_flex()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(tint))
                .child(reviews.label),
        )
        .child(
            div()
                .text_step(theme::LABEL)
                .text_color(color(theme::MUTED))
                .child(format!(
                    "{}% de {}",
                    reviews.percent_positive,
                    format::thousands(reviews.count)
                )),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use uroboros_shared::{GameStatus, Provider, SearchResult, Store, StoreItem};

    use super::new_game;

    fn item(store: Store, id: &str, name: &str) -> StoreItem {
        StoreItem {
            store,
            id: id.into(),
            name: name.into(),
            image_url: None,
            image_explicit: false,
            offer: None,
            is_free: false,
            upcoming: None,
            url: String::new(),
        }
    }

    fn found(provider: Provider, id: &str, title: &str, alias: &str) -> SearchResult {
        SearchResult {
            provider,
            external_id: id.into(),
            title: title.into(),
            alternative_titles: vec![alias.into()],
            summary: None,
            cover_url: None,
            cover_explicit: false,
            hero_url: None,
            release_date: None,
            developer: None,
            genres: vec![],
            platforms: vec!["PS4".into(), "PC".into()],
        }
    }

    #[test]
    fn a_steam_game_is_the_one_with_its_id() {
        let game = item(Store::Steam, "32", "Harbor Town");
        let other = found(Provider::Steam, "31", "Harbor Town", "");
        let input = new_game(&game, &[other], GameStatus::Wishlist);
        assert_eq!(input.title, "Harbor Town");
        assert_eq!(
            input.steam_app_id,
            Some(32),
            "not the one found by its name"
        );
        assert_eq!(input.platform.as_deref(), Some("PC"));
    }

    #[test]
    fn a_game_of_jast_store_is_the_only_one_with_its_name() {
        let game = item(Store::Jast, "srvn1", "Song of Snow");
        let novel = |id| found(Provider::Vndb, id, "Yuki no Uta", "Song of Snow");
        let known = new_game(&game, &[novel("v1")], GameStatus::Backlog);
        assert_eq!(known.vndb_id.as_deref(), Some("v1"));
        assert_eq!(known.steam_app_id, None);
        let doubtful = new_game(&game, &[novel("v1"), novel("v2")], GameStatus::Backlog);
        assert_eq!(doubtful.vndb_id, None);
        assert_eq!(doubtful.title, "Song of Snow");
    }
}
