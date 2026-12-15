//! A game not in the catalogue, so it has no page: one of an account, wished or played there, or one
//! a store sells. Laid out like the page of a store: the screenshots, what the game is, and what to
//! do about it.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Selectable as _, WindowExt as _,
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
    menu::{Dropdown, Menu, MenuItem},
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
        platform_icon, play_button, tag,
    },
};

const MAX_WIDTH: Pixels = px(1140.);
const SIDE_WIDTH: Pixels = px(310.);
const GAP: Pixels = px(22.);
/// What the line of the price and the buttons under the screenshots takes, with its gaps.
const BELOW: Pixels = px(90.);
/// Of that line by itself, so that it is as tall with a price on sale as without.
const FOOTER: Pixels = px(62.);
/// Of a box art, with the facts beside it.
const COVER: Pixels = px(128.);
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
        let is_banner = matches!(shape, Shape::Wide | Shape::Capsule);
        let width = if is_banner { column } else { COVER };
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
        let facts = [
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
        // Beside a box art there is room for the facts, each under its name. A banner takes the
        // whole width, and they go under it in two columns.
        let facts = facts.into_iter().filter_map(|(label, value)| {
            let label = div().text_color(color(theme::MUTED)).child(label);
            let value = div()
                .min_w_0()
                .text_step(theme::CAPTION)
                .line_height(FACT_LINE)
                .text_color(color(theme::STRONG))
                .child(value?);
            Some(if is_banner {
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(
                        label
                            .flex_none()
                            .w(px(112.))
                            .text_step(theme::CAPTION)
                            .line_height(FACT_LINE),
                    )
                    .child(value.flex_1())
            } else {
                v_flex().child(label.text_step(theme::LABEL)).child(value)
            })
        });
        let facts = v_flex()
            .gap(if is_banner { px(6.) } else { px(10.) })
            .children(facts.collect::<Vec<_>>());
        let key = format!("wish-{:?}", self.subject);
        let summary = showcase.summary.map(|summary| {
            let readable = translation::readable(&key, &summary, window, cx);
            let is_translatable = readable.switch.is_some();
            v_flex()
                .gap_2()
                .child(
                    div()
                        .text_step(theme::CAPTION)
                        .line_height(SUMMARY_LINE)
                        .child(readable.text),
                )
                .when(is_translatable, |this| {
                    this.child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .children(readable.switch)
                            .children(readable.note),
                    )
                })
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
            .map(|this| {
                if is_banner {
                    this.child(image).child(summary).child(facts)
                } else {
                    let top = h_flex()
                        .items_start()
                        .gap_4()
                        .child(image)
                        .child(facts.flex_1().min_w_0());
                    this.child(top).child(summary)
                }
            })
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

    /// What the game costs or is to the account, and what to do about it. Every game has the same
    /// three places, whatever its store: one main action, at most one beside it, and the rest in a
    /// menu.
    fn footer(&self, cx: &App) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let title = format::fold(self.shown.name());
        let same_title = state
            .library
            .games
            .iter()
            .find(|known| format::fold(&known.data.title) == title)
            .map(|known| known.id);
        let (platform, price, unpriced) = match &self.shown {
            Shown::Account(game) => {
                // What a game the user has already costs does not matter; what they did with it does.
                let wished = game.list == AccountList::Wishlist;
                (
                    game.platform,
                    account_price(game, state)
                        .filter(|_| wished)
                        .cloned()
                        .map(StoreOffer::from),
                    match game.platform {
                        _ if !wished => account_details(game).join(" · "),
                        Platform::Steam => "Sem preço na Steam agora".to_owned(),
                        Platform::Playstation => "Na sua wishlist da PlayStation".to_owned(),
                        Platform::Vndb => "Na sua wishlist do VNDB".to_owned(),
                        Platform::Jast => "Na sua wishlist da JAST Store".to_owned(),
                    },
                )
            }
            Shown::Store(game) => {
                let platform = game.store.platform();
                let store = format::platform(platform);
                (
                    platform,
                    game.offer.clone().or_else(|| {
                        let price = state.prices.get(&game.steam_app_id()?)?;
                        Some(StoreOffer::from(price.clone()))
                    }),
                    if game.is_free {
                        format!("Gratuito na {store}")
                    } else if game.upcoming.is_some() {
                        format!("Ainda sem preço na {store}")
                    } else {
                        format!("Sem preço na {store} agora")
                    },
                )
            }
        };
        let standing = h_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                platform_icon(platform)
                    .size_5()
                    .flex_none()
                    .text_color(color(theme::MUTED)),
            )
            .child(match price {
                Some(price) => price_tag(price).into_any_element(),
                None => div()
                    .min_w_0()
                    .truncate()
                    .text_color(color(theme::MUTED))
                    .child(unpriced)
                    .into_any_element(),
            });
        let (buttons, more) = match &self.shown {
            Shown::Account(game) => account_actions(game, same_title.is_some(), state, cx),
            Shown::Store(game) => store_actions(game, same_title),
        };
        let more = more.map(|more| {
            Dropdown::new(
                "more",
                |is_open| {
                    Button::new("more")
                        .secondary()
                        .icon(IconName::Ellipsis)
                        .tooltip("Mais opções")
                        .selected(is_open)
                },
                move |_, _| more(Menu::new().min_w(px(240.))),
            )
            .anchor(Anchor::TopRight)
        });
        h_flex()
            .h(FOOTER)
            .gap_4()
            .pt_4()
            .border_t_1()
            .border_color(color(theme::BORDER))
            .child(standing)
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .children(more)
                    .children(buttons),
            )
    }
}

/// What the menu of the footer offers, read when it opens.
type More = Box<dyn Fn(Menu) -> Menu>;

/// The page of an account game in its store. The wishlist of PlayStation mixes two kinds of id, each
/// with an address of its own, and the pages of JAST Store go by a code it does not give with the
/// games.
fn store_page(game: &PlatformGame) -> Option<(&'static str, String)> {
    match game.platform {
        Platform::Steam => Some((
            "Abrir na Steam",
            format!("https://store.steampowered.com/app/{}", game.external_id),
        )),
        Platform::Vndb => Some((
            "Abrir no VNDB",
            format!("https://vndb.org/{}", game.external_id),
        )),
        Platform::Playstation | Platform::Jast => None,
    }
}

fn page_button(label: &'static str, url: String) -> Button {
    Button::new("page")
        .soft()
        .icon(IconName::ExternalLink)
        .label(label)
        .on_click(move |_, _, cx| cx.open_url(&url))
}

/// A Steam game the account owns starts, or installs, through Steam.
fn launch(game: &PlatformGame, state: &AppState, cx: &App) -> Option<AnyElement> {
    if game.platform != Platform::Steam || game.list == AccountList::Wishlist {
        return None;
    }
    let app_id: i64 = game.external_id.parse().ok()?;
    if state.installed.contains_key(&app_id) {
        return Some(play_button("play", state.played_app(app_id), cx).into_any_element());
    }
    let name = game.name.clone();
    let button = installing(Button::new("install"), cx)
        .icon(IconName::Download)
        .label("Instalar na Steam")
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            install_on_steam(app_id, &name, window, cx);
        });
    Some(button.into_any_element())
}

/// The way to the files of a game of JAST Store.
fn download(game: &PlatformGame, state: &AppState, cx: &App) -> Option<AnyElement> {
    let offer = Offer::of(game, state)?;
    if let Offer::Play(played, _) = offer {
        return Some(play_button("play", played, cx).into_any_element());
    }
    let game = game.clone();
    let button = Button::new("download")
        .map(|this| match offer {
            Offer::Choose => installing(this, cx),
            _ => this.primary(),
        })
        .icon(offer.icon())
        .label(offer.label())
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            offer.act(&game, window, cx);
        });
    Some(button.into_any_element())
}

/// An account game is first played, when this computer can, and then joins the diary, linked to the
/// account or to a game already there.
fn account_actions(
    game: &PlatformGame,
    same_title: bool,
    state: &AppState,
    cx: &App,
) -> (Vec<AnyElement>, Option<More>) {
    let here = launch(game, state, cx).or_else(|| download(game, state, cx));
    let page = store_page(game);
    let diary = if same_title {
        // Adding it would make a second copy of that game.
        let link = link(game);
        Button::new("link")
            .icon(IconName::Link)
            .label("Vincular ao Diário")
            .on_click(move |_, window, cx| link(window, cx))
    } else {
        into_diary(game)
    };
    let in_menu = page.clone().filter(|_| here.is_some());
    let buttons = match (here, page) {
        (Some(here), _) => vec![diary.soft().into_any_element(), here],
        // What is wished for is still to be bought.
        (None, Some((label, url))) if game.list == AccountList::Wishlist => vec![
            diary.soft().into_any_element(),
            page_button(label, url).primary().into_any_element(),
        ],
        (None, Some((label, url))) => vec![
            page_button(label, url).into_any_element(),
            diary.primary().into_any_element(),
        ],
        (None, None) => vec![diary.primary().into_any_element()],
    };
    let game = game.clone();
    let more = move |menu: Menu| {
        let menu = if same_title {
            menu
        } else {
            let (label, status) = match game.list {
                AccountList::Wishlist => ("Guardar no catálogo", Some(GameStatus::Wishlist)),
                _ => ("Adicionar sem situação", None),
            };
            menu.item(
                MenuItem::new(label)
                    .icon(IconName::Plus)
                    .on_click(join(&game, status)),
            )
            .item(
                MenuItem::new("Já está no Diário…")
                    .icon(IconName::Link)
                    .on_click(link(&game)),
            )
            .separator()
        };
        let hide = game.clone();
        menu.when_some(in_menu.clone(), |menu, (label, url)| {
            menu.item(
                MenuItem::new(label)
                    .icon(IconName::ExternalLink)
                    .on_click(move |_, cx| cx.open_url(&url)),
            )
        })
        .item(
            MenuItem::new("Ocultar da conta")
                .icon(IconName::EyeOff)
                .on_click(move |window, cx| {
                    window.close_dialog(cx);
                    set_hidden(&hide, true, window, cx);
                }),
        )
    };
    (buttons, Some(Box::new(more)))
}

/// Into the diary as the account says the user left the game.
fn into_diary(game: &PlatformGame) -> Button {
    let (status, icon, label) = match game.list {
        AccountList::Finished => {
            let source = game.clone();
            // Opens the form for the user to confirm the playthrough.
            return Button::new("finish")
                .icon(IconName::Trophy)
                .label("Zerei")
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    FinishedForm::open_from_account(&source, window, cx);
                });
        }
        AccountList::Playing => (GameStatus::Playing, IconName::Layers, "Pôr em jogando"),
        AccountList::Paused => (GameStatus::Paused, IconName::Layers, "Pôr em pausados"),
        AccountList::Dropped => (GameStatus::Dropped, IconName::Layers, "Pôr em largados"),
        AccountList::Library | AccountList::Wishlist => {
            (GameStatus::Backlog, IconName::Layers, "Pôr no backlog")
        }
    };
    let join = join(game, Some(status));
    Button::new("join")
        .icon(icon)
        .label(label)
        .on_click(move |_, window, cx| join(window, cx))
}

/// A game in no account has nothing to link: it is bought on the site, and wished for here.
fn store_actions(game: &StoreItem, known: Option<i64>) -> (Vec<AnyElement>, Option<More>) {
    let page = page_button(
        match game.store {
            Store::Steam => "Abrir na Steam",
            Store::Jast => "Abrir na JAST Store",
        },
        game.url.clone(),
    );
    let Some(id) = known else {
        let wish = fill(game, GameStatus::Wishlist);
        let main = Button::new("wish")
            .primary()
            .icon(IconName::Heart)
            .label("Adicionar aos desejados")
            .on_click(move |_, window, cx| wish(window, cx));
        let game = game.clone();
        let more = move |menu: Menu| {
            menu.item(
                MenuItem::new("Pôr no backlog")
                    .icon(IconName::Layers)
                    .on_click(fill(&game, GameStatus::Backlog)),
            )
        };
        return (
            vec![page.into_any_element(), main.into_any_element()],
            Some(Box::new(more)),
        );
    };
    let open = Button::new("open")
        .primary()
        .icon(IconName::ArrowRight)
        .label("Abrir página")
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            AppState::open_game(id, cx);
        });
    (vec![page.into_any_element(), open.into_any_element()], None)
}

/// Closes the dialog and asks which game of the diary this one is.
fn link(game: &PlatformGame) -> impl Fn(&mut Window, &mut App) + 'static {
    let game = game.clone();
    move |window, cx| {
        window.close_dialog(cx);
        LinkDialog::open(game.clone(), window, cx);
    }
}

/// Closes the dialog and adds the game of the account to the diary.
fn join(
    game: &PlatformGame,
    status: Option<GameStatus>,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let request = AddPlatformGame {
        platform: game.platform,
        external_id: game.external_id.clone(),
        game_id: None,
        status,
    };
    move |window, cx| {
        window.close_dialog(cx);
        add_to_catalogue(request.clone(), window, cx);
    }
}

/// Opens the form for a new game, filled in from who knows the games of its store best, as the
/// search would.
fn fill(game: &StoreItem, status: GameStatus) -> impl Fn(&mut Window, &mut App) + 'static {
    let game = game.clone();
    let provider = match game.store {
        Store::Steam => Provider::Steam,
        // It sells visual novels, and says nothing of them that a catalogue needs.
        Store::Jast => Provider::Vndb,
    };
    move |window, cx| {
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
    }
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
            .child(self.footer(cx))
    }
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
