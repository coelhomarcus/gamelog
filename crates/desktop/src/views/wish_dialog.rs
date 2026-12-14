//! A game not in the catalogue, so it has no page of its own: one of an account, wished or played
//! there, or a Steam game the friends are playing. Laid out like the page of a store: the
//! screenshots, what the game is, and what to do about it. In the library it is the page of a game
//! an account owns and the diary does not have.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AccountList, AddPlatformGame, GameInput, GameStatus, Platform, PlatformGame, Provider, Reviews,
    StorePrice,
};

use crate::{
    api::Subject,
    format,
    nav::Route,
    shell::page_width,
    state::{
        AppState, Presentation, add_to_catalogue, install_on_steam, play_on_steam, set_hidden,
        submit,
    },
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
        tiles::PAGE_PADDING,
        translation,
        wishlist::account_price,
    },
    widgets::{Shape, artwork, discount_badge, placeholder, tag},
};

const MAX_WIDTH: Pixels = px(1140.);
const SIDE_WIDTH: Pixels = px(310.);
const GAP: Pixels = px(22.);
/// What the price and the buttons under the screenshots take, with their gaps.
const BELOW: Pixels = px(150.);
/// Above and below the page of a game of the library: the bars of the window and its title.
const PAGE_CHROME: Pixels = px(210.);
/// Kept free on the right of the side column, where its scrollbar shows.
const SCROLL_ROOM: Pixels = px(10.);

/// A Steam game in none of the accounts, such as one the friends are playing.
#[derive(Debug, Clone)]
pub struct StoreGame {
    pub app_id: i64,
    pub name: String,
    pub image_url: Option<String>,
}

/// What the dialog is about.
enum Shown {
    Account(PlatformGame),
    Store(StoreGame),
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

pub fn open_store(game: StoreGame, window: &mut Window, cx: &mut App) {
    show(Shown::Store(game), window, cx);
}

/// A game of an account that the catalogue does not have, as a page of the library.
pub fn page(game: PlatformGame, cx: &mut App) -> Entity<Storefront> {
    view(Shown::Account(game), true, cx)
}

fn show(shown: Shown, window: &mut Window, cx: &mut App) {
    let title = SharedString::from(shown.name().to_owned());
    let view = view(shown, false, cx);
    let focus = view.read(cx).gallery.read(cx).focus_handle();
    crate::widgets::open_dialog(window, cx, move |dialog, window, _| {
        dialog
            .title(title.clone())
            .w(content_width(window) + theme::DIALOG_FRAME)
            .centered()
            // Enter would close it, as if something had been confirmed.
            .on_ok(|_, _, _| false)
            .child(view.clone())
    });
    // The dialog takes the focus when it opens, and the arrow keys need it on the screenshots.
    window.defer(cx, move |window, cx| window.focus(&focus, cx));
}

fn view(shown: Shown, in_page: bool, cx: &mut App) -> Entity<Storefront> {
    let (subject, steam_app) = match &shown {
        Shown::Account(game) => (
            Subject::Account(game.platform, game.external_id.clone()),
            steam_app_of(game, AppState::get(cx)),
        ),
        Shown::Store(game) => (
            Subject::SteamApp(game.app_id, game.name.clone()),
            Some(game.app_id),
        ),
    };
    let store_app = match &shown {
        Shown::Store(game) => Some(game.app_id),
        Shown::Account(_) => None,
    };
    AppState::global(cx).update(cx, |state, cx| {
        state.load_presentation(subject.clone(), cx);
        if let Some(app_id) = steam_app {
            state.load_owners(app_id, cx);
        }
        // The wishlist's prices are already known; this one was never asked for.
        if let Some(app_id) = store_app {
            state.load_price(app_id, cx);
        }
    });
    cx.new(|cx| Storefront {
        steam_app,
        gallery: cx.new(|cx| Gallery::new(subject.clone(), 0, false, cx)),
        _state_changed: cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
        subject,
        shown,
        in_page,
    })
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

/// What a store would show about a game: in a dialog, or as a page of the library.
pub struct Storefront {
    subject: Subject,
    shown: Shown,
    /// The Steam app it is, to tell which friends own it.
    steam_app: Option<i64>,
    gallery: Entity<Gallery>,
    /// A page of the library rather than a dialog: it has its title and the width of the page.
    in_page: bool,
    _state_changed: Subscription,
}

impl Storefront {
    /// The account game it shows, if it is one.
    pub fn account_game(&self) -> Option<&PlatformGame> {
        match &self.shown {
            Shown::Account(game) => Some(game),
            Shown::Store(_) => None,
        }
    }

    /// The name and what the account says of it, at the top of the page.
    fn heading(&self) -> impl IntoElement + use<> {
        let details = match &self.shown {
            Shown::Account(game) => {
                let mut details = vec![format::platform(game.platform).to_owned()];
                details.extend(account_details(game));
                details.push("Fora do Diário".to_owned());
                details.join(" · ")
            }
            Shown::Store(_) => "Steam".to_owned(),
        };
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_step(theme::TITLE)
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(theme::STRONG))
                    .child(self.shown.name().to_owned()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(color(theme::MUTED))
                    .child(details),
            )
    }

    /// What the game is, beside the screenshots.
    /// As tall as the screenshots: what does not fit scrolls, so the dialog keeps its size
    /// however much the store and the friends have to say.
    fn side(
        &self,
        height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let column = SIDE_WIDTH - SCROLL_ROOM;
        let presentation = AppState::get(cx).presentations.get(&self.subject).cloned();
        let pending = matches!(presentation, None | Some(Presentation::Pending));
        let showcase = match presentation {
            Some(Presentation::Ready(showcase)) => showcase,
            _ => Default::default(),
        };
        let (shape, image_url, explicit, wished_since) = match &self.shown {
            Shown::Account(game) => (
                Shape::of(game.platform),
                game.image_url.as_deref(),
                game.image_explicit,
                game.added_at.filter(|_| game.list == AccountList::Wishlist),
            ),
            // The friends' list gives the wide art of the store page.
            Shown::Store(game) => (Shape::Wide, game.image_url.as_deref(), false, None),
        };
        let width = match shape {
            Shape::Wide => column,
            Shape::Square | Shape::Portrait => px(150.),
        };
        let image = artwork(self.shown.name(), image_url, explicit, shape, width, cx);
        let text = |value: String| div().child(value).into_any_element();
        let names = |names: Vec<String>| (!names.is_empty()).then(|| text(names.join(", ")));
        let facts = [
            ("Avaliações", showcase.reviews.map(reviews)),
            (
                "Lançamento",
                showcase.release_date.map(|date| text(format::date(date))),
            ),
            ("Desenvolvedora", names(showcase.developers)),
            ("Distribuidora", names(showcase.publishers)),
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
                    .text_sm()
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
                        .text_sm()
                        .line_height(relative(1.5))
                        .child(readable.text),
                )
                .children(readable.note)
        });
        v_flex()
            .flex_none()
            .w(SIDE_WIDTH)
            .h(height)
            .pr(SCROLL_ROOM)
            .overflow_y_scrollbar()
            .gap_4()
            .child(image)
            .children(summary)
            .when(pending, |this| {
                this.child(v_flex().gap_2().children(
                    [1., 0.95, 1., 0.6].map(|share| placeholder().w(column * share).h(px(14.))),
                ))
            })
            .child(v_flex().gap_1p5().children(facts))
            .children(friends::owners(self.steam_app, cx))
            .when(!showcase.tags.is_empty(), |this| {
                this.child(
                    h_flex()
                        .flex_wrap()
                        .gap_1p5()
                        .children(showcase.tags.into_iter().map(tag)),
                )
            })
    }

    /// The price and the ways into the catalogue.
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
                    account_price(game, state).filter(|_| wished).cloned(),
                    (launch(game, state).into_iter())
                        .chain(download(game, state))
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
                state.prices.get(&game.app_id).cloned(),
                store_actions(game, same_title),
                "Sem preço na Steam agora".to_owned(),
            ),
        };
        h_flex()
            .flex_wrap()
            .justify_between()
            .gap_4()
            .p_4()
            .rounded(theme::RADIUS_LG)
            .bg(color(theme::RAISED))
            .child(match price {
                Some(price) => price_tag(price).into_any_element(),
                None => div()
                    .text_color(color(theme::MUTED))
                    .child(unpriced)
                    .into_any_element(),
            })
            .child(h_flex().flex_wrap().gap_2().children(actions))
    }

    fn footer(&self) -> impl IntoElement + use<> {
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
                    "Abrir na Steam",
                    format!("https://store.steampowered.com/app/{}", game.app_id),
                )),
                None,
            ),
        };
        h_flex()
            .gap_2()
            .children(page.map(|(label, url)| {
                Button::new("page")
                    .ghost()
                    .icon(IconName::ExternalLink)
                    .label(label)
                    .on_click(move |_, _, cx| cx.open_url(&url))
            }))
            .children(hide.map(|hide| {
                Button::new("hide")
                    .ghost()
                    .icon(IconName::EyeOff)
                    .label("Ocultar")
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        set_hidden(&hide, true, window, cx);
                    })
            }))
    }
}

/// A Steam game the account owns starts, or installs, through Steam.
fn launch(game: &PlatformGame, state: &AppState) -> Option<Button> {
    if game.platform != Platform::Steam || game.list == AccountList::Wishlist {
        return None;
    }
    let app_id: i64 = game.external_id.parse().ok()?;
    let name = game.name.clone();
    let button = if state.installed.contains_key(&app_id) {
        Button::new("play")
            .primary()
            .icon(IconName::Play)
            .label("Jogar")
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                play_on_steam(app_id, &name, window, cx);
            })
    } else {
        Button::new("install")
            .primary()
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
fn download(game: &PlatformGame, state: &AppState) -> Option<Button> {
    let offer = Offer::of(game, state)?;
    let game = game.clone();
    let button = Button::new("download")
        .icon(offer.icon())
        .label(offer.label())
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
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
    vec![link.ghost().label("Já está no Diário"), keep, main]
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
fn store_actions(game: &StoreGame, known: Option<i64>) -> Vec<Button> {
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
            fill("keep", game, GameStatus::Wishlist).label("Guardar no catálogo"),
            fill("backlog", game, GameStatus::Backlog)
                .primary()
                .icon(IconName::Layers)
                .label("Pôr no backlog"),
        ],
    }
}

/// Opens the form for a new game, filled in from the Steam store as the search would.
fn fill(id: &'static str, game: &StoreGame, status: GameStatus) -> Button {
    let game = game.clone();
    Button::new(id).on_click(move |_, window, cx| {
        window.close_dialog(cx);
        let StoreGame { app_id, name, .. } = game.clone();
        let query = name.clone();
        submit(
            window,
            cx,
            move |api| api.search(Provider::Steam, query),
            move |result, window, cx| {
                let app = app_id.to_string();
                let found = result
                    .ok()
                    .and_then(|found| found.into_iter().find(|found| found.external_id == app));
                let input = match found {
                    Some(found) => found_game(&found, status),
                    // Not found by its name: what is known is enough to start from.
                    None => GameInput {
                        steam_app_id: Some(app_id),
                        ..typed_game(&name, status)
                    },
                };
                GameForm::open_new(input, window, cx);
            },
        );
    })
}

impl Render for Storefront {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The screenshots take the width left, or less on a short window, so that it all fits.
        let (available, chrome) = if self.in_page {
            let width = (page_width(window) - PAGE_PADDING * 2.).min(MAX_WIDTH);
            (width, PAGE_CHROME)
        } else {
            (content_width(window), theme::DIALOG_CHROME)
        };
        let room = window.viewport_size().height - chrome - BELOW;
        let width = (available - SIDE_WIDTH - GAP).min(gallery::width_within(room));
        let height = gallery::height(width);
        self.gallery
            .update(cx, |gallery, cx| gallery.set_width(width, cx));
        let body = v_flex()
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
            .child(self.footer());
        if !self.in_page {
            return body.into_any_element();
        }
        v_flex()
            .id(SharedString::from(format!("store-page-{:?}", self.subject)))
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w(available)
                    .px(PAGE_PADDING)
                    .pt_6()
                    .pb_8()
                    .gap_3()
                    .child(self.heading())
                    .child(body),
            )
            .into_any_element()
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
fn price_tag(price: StorePrice) -> impl IntoElement {
    let on_sale = price.discount_percent > 0;
    h_flex()
        .gap_3()
        .when(on_sale, |this| {
            this.child(discount_badge(price.discount_percent).text_lg())
        })
        .child(
            v_flex()
                .when(on_sale, |this| {
                    this.child(
                        div()
                            .text_xs()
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
                .text_xs()
                .text_color(color(theme::MUTED))
                .child(format!(
                    "{}% de {}",
                    reviews.percent_positive,
                    format::thousands(reviews.count)
                )),
        )
        .into_any_element()
}
