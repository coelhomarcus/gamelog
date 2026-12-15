//! How the page of a game is laid out, as the library of Steam has it: the banner with the logo over
//! it, the action the page leads with and what matters most beside it, and two columns under them.
//! Scrolled past, that line stays at the top, so that "Jogar" is never out of reach.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{button::Button, h_flex, scroll::ScrollableElement as _, v_flex};
use gpui_kit::{prelude::*, *};

use super::{
    banner::{self, Art},
    facts::CELL,
};
use crate::{
    api::Subject,
    grow::grow,
    menu::Menu,
    nav::Tab,
    shell::game_page_width,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::{manage, tiles::PAGE_PADDING},
    widgets::Soft as _,
};

/// From this width of the page on, the cards get a column of their own.
const WIDE_PAGE: Pixels = px(860.);
/// Past this the lines of text are too long to follow. Only the banner goes on to the edges.
const MAX_PAGE: Pixels = px(1560.);
const COLUMN_GAP: Pixels = px(32.);
/// Under each section, and under each card beside them.
const SECTION_GAP: Pixels = px(32.);
const CARD_GAP: Pixels = px(16.);
/// Of the line with the action of the page, under the banner.
const BAR: Pixels = px(84.);
/// Of the same line once it stays at the top.
const PINNED: Pixels = px(60.);
/// Of the action, whatever it says.
const ACTION_WIDTH: Pixels = px(210.);

/// The widths of a page, worked out from that of the window: texts and pictures are measured before
/// they are laid out.
#[derive(Clone, Copy)]
pub(super) struct Room {
    /// With its padding.
    pub(super) page: Pixels,
    pub(super) text: Pixels,
    pub(super) side: Pixels,
    is_wide: bool,
}

impl Room {
    pub(super) fn of(window: &Window, cx: &App) -> Self {
        let page = game_page_width(window, cx).min(MAX_PAGE);
        let inner = page - PAGE_PADDING * 2.;
        let is_wide = page >= WIDE_PAGE;
        let side = match is_wide {
            true => (inner * 0.3).clamp(px(280.), px(400.)).round(),
            false => inner,
        };
        Self {
            page,
            text: match is_wide {
                true => inner - side - COLUMN_GAP,
                false => inner,
            },
            side,
            is_wide,
        }
    }
}

type Action = Box<dyn Fn(&App) -> Option<AnyElement>>;
type Items = Rc<dyn Fn(Menu, &App) -> Menu>;

/// What each of the two pages of a game, in the catalogue or only in an account, fills in.
pub(super) struct Page {
    pub(super) subject: Subject,
    pub(super) art: Art,
    /// "Jogar", or how to bring the game here. Drawn twice: under the banner and at the top.
    pub(super) action: Action,
    pub(super) facts: Vec<Div>,
    /// Of the gear.
    pub(super) items: Items,
    /// What the game is and how it went. The cards come after it when there is one column only.
    pub(super) about: Vec<Div>,
    /// What the developer says, which goes on for long.
    pub(super) feed: Div,
    /// The cards beside the text, by name. Most come later than the page, and ease into it.
    pub(super) cards: Vec<(&'static str, Option<AnyElement>)>,
}

impl Page {
    pub(super) fn render(self, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
        let key = key_of(&self.subject);
        // Kept by game, so that the position of one does not leak into the next.
        let scroll =
            window.use_keyed_state(SharedString::from(format!("scroll-{key}")), cx, |_, _| {
                ScrollHandle::default()
            });
        let scroll = scroll.read(cx).clone();
        let is_pinned = -scroll.offset().y > banner::height(window, cx) + (BAR - PINNED) / 2.;
        let placing = (AppState::get(cx).placing_logo.clone())
            .filter(|(subject, _)| *subject == self.subject)
            .map(|(_, place)| place);

        let way_back = way_back(cx).filter(|_| placing.is_none());
        let banner = banner::render(
            &self.subject,
            &self.art,
            placing,
            way_back.is_some(),
            room,
            window,
            cx,
        );
        let glow = banner::glow(&self.art, BAR, window, cx);
        let bar = match placing {
            Some(place) => banner::controls(self.subject.clone(), place).into_any_element(),
            None => h_flex()
                .size_full()
                .gap_6()
                .children((self.action)(cx).map(slot))
                .child(facts(self.facts))
                .child(gear(self.items.clone()))
                .into_any_element(),
        };
        let pinned = is_pinned.then(|| {
            let top = scroll.clone();
            div()
                .id("pinned")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(PINNED)
                .bg(color(theme::BACKGROUND).opacity(0.97))
                .border_b_1()
                .border_color(color(theme::BORDER))
                .child(
                    centered(room)
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_4()
                        .children((self.action)(cx).map(slot))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_step(theme::SECTION)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(self.art.title.clone()),
                        )
                        .child(
                            manage::square(Button::new("to-top"), IconName::ArrowUp)
                                .tooltip("Ir para o topo")
                                .on_click(move |_, window, _| {
                                    top.set_offset(Point::default());
                                    window.refresh();
                                }),
                        )
                        .child(gear(self.items)),
                )
        });
        let cards = self.cards.into_iter().map(|(name, card)| {
            let card = card.map(|card| div().pb(CARD_GAP).child(card));
            grow(
                SharedString::from(format!("{name}-{key}")),
                div().children(card),
                window,
                cx,
            )
        });
        let side = v_flex().flex_none().w(room.side).children(cards);
        let about = v_flex().w(room.text).children(self.about);
        let feed = self.feed.w(room.text);
        let columns = if room.is_wide {
            h_flex()
                .items_start()
                .gap(COLUMN_GAP)
                .child(v_flex().flex_none().child(about).child(feed))
                .child(side)
        } else {
            v_flex().child(about).child(side).child(feed)
        };
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id(SharedString::from(format!("game-page-{key}")))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(
                        v_flex()
                            .relative()
                            .children(glow)
                            .child(banner.children(way_back.map(|button| {
                                div()
                                    .absolute()
                                    .top(px(20.))
                                    .left_0()
                                    .right_0()
                                    .child(centered(room).flex().child(button))
                            })))
                            .child(centered(room).h(BAR).child(bar))
                            .child(centered(room).py_4().child(columns)),
                    ),
            )
            .children(pinned)
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }
}

/// A section of the column of text, with the room under it.
pub(super) fn section(content: impl IntoElement) -> Div {
    div().pb(SECTION_GAP).child(content)
}

/// [`section`] for what comes after the page or changes of height, which eases into its place.
pub(super) fn arriving(
    name: &str,
    subject: &Subject,
    content: Option<impl IntoElement>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    grow(
        SharedString::from(format!("{name}-{}", key_of(subject))),
        div().children(content.map(section)),
        window,
        cx,
    )
}

/// Tells the page of a game from that of any other.
pub(super) fn key_of(subject: &Subject) -> String {
    match subject {
        Subject::Game(id) => id.to_string(),
        Subject::Account(platform, id) => format!("{}-{id}", platform.as_str()),
        Subject::Store(store, id, _) => format!("{}-{id}", store.as_str()),
    }
}

/// As wide as the page at most, in the middle of what the banner takes.
pub(super) fn centered(room: Room) -> Div {
    div()
        .relative()
        .flex_none()
        .w(room.page)
        .mx_auto()
        .px(PAGE_PADDING)
}

fn slot(action: AnyElement) -> Div {
    div().flex_none().min_w(ACTION_WIDTH).child(action)
}

/// On one line: those with no room left are not drawn, so the ones that matter most come first.
fn facts(cells: Vec<Div>) -> Div {
    h_flex()
        .flex_1()
        .min_w_0()
        .h(CELL)
        .overflow_hidden()
        .flex_wrap()
        .items_start()
        .gap_x_8()
        .children(cells)
}

fn gear(items: Items) -> impl IntoElement {
    manage::gear(move |menu, cx| items(menu, cx))
}

/// Over the banner, in line with the text. Not in the library: the list of games is beside the
/// page, so there is nowhere to go back to.
fn way_back(cx: &App) -> Option<Div> {
    let tab = AppState::get(cx).route.tab()?;
    let label = match tab {
        Tab::Diary => "Voltar ao Diário",
        Tab::Wishes => "Voltar aos Desejados",
        Tab::Store | Tab::Library | Tab::Accounts => return None,
    };
    Some(
        // The button lets what is behind it through, and a banner may be white.
        div()
            .rounded(theme::RADIUS)
            .bg(color(theme::BACKGROUND).opacity(0.75))
            .child(
                Button::new("back-to-wall")
                    .soft()
                    .icon(IconName::ArrowLeft)
                    .label(label)
                    .on_click(move |_, _, cx| AppState::back_to_wall(tab, cx)),
            ),
    )
}
