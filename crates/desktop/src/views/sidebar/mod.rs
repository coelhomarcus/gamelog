//! The bar at the left. What it lists depends on the tab the user is in.

mod diary;
mod library;

use std::cmp::Reverse;

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, button::Button, h_flex, tooltip::Tooltip, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Platform, Store};

use self::{diary::DiarySidebar, library::LibrarySidebar};
use crate::{
    format,
    nav::{Route, Tab},
    state::{AppState, Phase, SettingsTab, sync_accounts},
    theme::{self, color},
    views::{
        platforms::overview,
        tiles::Opens,
        upcoming::{today, upcoming},
        wishlist::{Wish, wishes},
    },
    widgets::{Shape, artwork, avatar, discount_badge, platform_icon},
};

pub const WIDTH: Pixels = px(256.);
/// Of the pictures beside the names.
const THUMB: Pixels = px(22.);
/// The deals and the releases listed. The others are on their pages.
const MAX_LISTED: usize = 6;

/// What the bars count. The window redraws for every image that arrives, so these are worked out
/// again only when the library, the prices or the day change.
#[derive(Default)]
struct Counts {
    /// The revision of the state and the day they were counted for.
    key: Option<(u64, NaiveDate)>,
    wished: usize,
    on_sale: usize,
    coming: usize,
    /// The biggest discounts first.
    deals: Vec<Listed>,
    /// The next to come out, soonest first.
    releases: Vec<Listed>,
    accounts: Vec<(Platform, usize)>,
}

/// A game of the store as the bar lists it.
#[derive(Clone)]
struct Listed {
    title: String,
    image_url: Option<String>,
    explicit: bool,
    opens: Opens,
    note: Note,
}

#[derive(Clone)]
enum Note {
    Discount(u8),
    Release(String),
}

impl Listed {
    fn new(wish: &Wish, note: Note) -> Self {
        let (image_url, explicit, opens) = match wish {
            Wish::Account(game) => (
                game.image_url.clone(),
                game.image_explicit,
                match game.game_id {
                    Some(id) => Opens::Game(id),
                    None => Opens::Wish(Box::new((*game).clone())),
                },
            ),
            Wish::Catalogue(game) => (
                game.data.cover_url.clone(),
                game.data.cover_explicit,
                Opens::Game(game.id),
            ),
        };
        Self {
            title: wish.title().to_owned(),
            image_url,
            explicit,
            opens,
            note,
        }
    }
}

impl Counts {
    fn of(state: &AppState, key: (u64, NaiveDate)) -> Self {
        let wishes = wishes(state);
        let mut deals: Vec<(u8, &Wish)> = wishes
            .iter()
            .filter_map(|wish| Some((wish.discount(state)?, wish)))
            .collect();
        deals.sort_by_key(|(discount, wish)| {
            let price = wish.price(state).map(|price| price.current);
            (Reverse(*discount), price)
        });
        let coming = upcoming(state, key.1);
        Self {
            key: Some(key),
            wished: wishes.len(),
            on_sale: deals.len(),
            coming: coming.len(),
            deals: deals
                .iter()
                .take(MAX_LISTED)
                .map(|(discount, wish)| Listed::new(wish, Note::Discount(*discount)))
                .collect(),
            releases: coming
                .iter()
                .filter(|(_, release)| release.date.is_some())
                .take(MAX_LISTED)
                .map(|(wish, release)| Listed::new(wish, Note::Release(format::release(*release))))
                .collect(),
            accounts: Platform::ALL
                .into_iter()
                .map(|platform| (platform, overview(platform, state)))
                .collect(),
        }
    }
}

pub struct Sidebar {
    library: Entity<LibrarySidebar>,
    diary: Entity<DiarySidebar>,
    counts: Counts,
}

impl Sidebar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            library: cx.new(|cx| LibrarySidebar::new(window, cx)),
            diary: cx.new(|cx| DiarySidebar::new(window, cx)),
            counts: Counts::default(),
        }
    }

    fn store(&self, cx: &mut App) -> AnyElement {
        let route = AppState::get(cx).route;
        let Counts {
            wished,
            on_sale,
            coming,
            ..
        } = self.counts;
        let deals = listed("deal", &self.counts.deals, cx);
        let releases = listed("release", &self.counts.releases, cx);
        scrolled("store-sidebar")
            .child(heading("Lojas", None).mt_0())
            .children(Store::ALL.map(|store| {
                let platform = store.platform();
                item(
                    Route::Shop(store),
                    platform_icon(platform),
                    format::platform(platform),
                    route,
                )
            }))
            .child(heading("Suas listas", None))
            .child(item(Route::ForYou, IconName::Sparkles, "Para você", route))
            .child(item(Route::Wishlist, IconName::Heart, "Desejados", route).child(count(wished)))
            .child(
                item(
                    Route::Upcoming,
                    IconName::CalendarDays,
                    "Lançamentos",
                    route,
                )
                .child(count(coming)),
            )
            .when(!deals.is_empty(), |this| {
                this.child(heading("Em promoção", Some(on_sale)))
                    .children(deals)
            })
            .when(!releases.is_empty(), |this| {
                this.child(heading("Saindo em breve", None))
                    .children(releases)
            })
            .into_any_element()
    }

    fn accounts(&self, cx: &mut App) -> AnyElement {
        let state = AppState::get(cx);
        let route = state.route;
        let profiles = state.profiles.clone();
        let expired = state.integrations.playstation_expired;
        let configured: Vec<Platform> = (Platform::ALL.into_iter())
            .filter(|platform| state.is_configured(*platform))
            .collect();
        let can_sync = !configured.is_empty() && state.phase == Phase::Ready;
        let rows: Vec<_> = (self.counts.accounts.iter())
            .map(|&(platform, number)| {
                let target = Route::Platform(platform);
                let profile = profiles.iter().find(|profile| profile.platform == platform);
                let details = match profile {
                    Some(profile) => profile.name.clone(),
                    None if configured.contains(&platform) => "Conectada".to_owned(),
                    None => "Não conectada".to_owned(),
                };
                let face = match profile {
                    Some(profile) => avatar(profile.avatar_url.as_deref(), &profile.name, cx),
                    None => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(color(theme::RAISED))
                        .child(platform_icon(platform).size_4())
                        .into_any_element(),
                };
                let names = v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(format::platform(platform)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(color(theme::MUTED))
                            .child(details),
                    );
                row(("account", platform as usize), route == target)
                    .h(px(50.))
                    .on_click(move |_, _, cx| AppState::navigate(target, cx))
                    .child(div().flex_none().size(px(32.)).child(face))
                    .child(names)
                    .when(expired && platform == Platform::Playstation, |this| {
                        this.child(warning()).tooltip(|window, cx| {
                            Tooltip::new("O acesso à PlayStation venceu").build(window, cx)
                        })
                    })
                    .child(count(number))
            })
            .collect();
        v_flex()
            .size_full()
            .child(scrolled("accounts-sidebar").children(rows))
            .child(
                div().flex_none().p_3().child(
                    Button::new("sync-all")
                        .w_full()
                        .icon(IconName::RefreshCw)
                        .label("Sincronizar tudo")
                        .disabled(!can_sync)
                        .on_click(|_, window, cx| sync_accounts(window, cx)),
                ),
            )
            .into_any_element()
    }

    fn settings(&self, cx: &App) -> AnyElement {
        let state = AppState::get(cx);
        let current = state.settings_tab;
        let hidden = (state.library.platform_games.iter())
            .filter(|game| game.hidden)
            .count();
        let expired = state.integrations.playstation_expired;
        let tabs = [
            (SettingsTab::General, IconName::Settings, "Geral", false),
            (SettingsTab::Games, IconName::Gamepad2, "Jogos", false),
            (
                SettingsTab::Integrations,
                IconName::Plug,
                "Integrações",
                expired,
            ),
            (
                SettingsTab::Hidden,
                IconName::EyeOff,
                "Jogos ocultos",
                false,
            ),
            (SettingsTab::Backup, IconName::Archive, "Backup", false),
        ];
        scrolled("settings-sidebar")
            .children(tabs.map(|(tab, icon, label, needs_attention)| {
                let active = tab == current;
                labelled(row(label, active), icon, label, active)
                    .on_click(move |_, _, cx| AppState::open_settings(tab, cx))
                    .when(needs_attention, |this| this.child(warning()))
                    .when(tab == SettingsTab::Hidden, |this| this.child(count(hidden)))
            }))
            .into_any_element()
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let key = (state.revision, today());
        if self.counts.key != Some(key) {
            self.counts = Counts::of(state, key);
        }
        let content = match state.route.tab() {
            Some(Tab::Library) => self.library.clone().into_any_element(),
            Some(Tab::Store) => self.store(cx),
            Some(Tab::Diary) => self.diary.clone().into_any_element(),
            Some(Tab::Accounts) => self.accounts(cx),
            None => self.settings(cx),
        };
        div()
            .flex_none()
            .w(WIDTH)
            .h_full()
            .border_r_1()
            .border_color(color(theme::BORDER))
            .bg(color(theme::SIDEBAR))
            .child(content)
    }
}

/// A small window has no room for everything, so the bar scrolls.
fn scrolled(id: &'static str) -> Stateful<Div> {
    v_flex()
        .id(id)
        .flex_1()
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .p_3()
        .gap_0p5()
}

/// A line that takes a click.
fn row(id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .h(px(34.))
        .px_2p5()
        .gap_2p5()
        .rounded(theme::RADIUS_SM)
        .cursor_pointer()
        .text_sm()
        .text_color(color(if active { theme::STRONG } else { theme::TEXT }))
        .when(active, |this| this.bg(color(theme::PRIMARY).opacity(0.28)))
        // Set even when it changes nothing, or GPUI misses the pointer leaving the active one.
        .hover(|this| {
            if active {
                return this;
            }
            this.bg(color(theme::RAISED))
                .text_color(color(theme::STRONG))
        })
}

fn labelled(
    row: Stateful<Div>,
    icon: impl Into<Icon>,
    label: &'static str,
    active: bool,
) -> Stateful<Div> {
    let tint = if active { theme::ACCENT } else { theme::MUTED };
    row.font_weight(FontWeight::MEDIUM)
        .child(Icon::new(icon).size_4().text_color(color(tint)))
        .child(div().flex_1().min_w_0().truncate().child(label))
}

/// A page of the tab.
fn item(
    target: Route,
    icon: impl Into<Icon>,
    label: &'static str,
    current: Route,
) -> Stateful<Div> {
    let active = target == current;
    labelled(row(label, active), icon, label, active)
        .on_click(move |_, _, cx| AppState::navigate(target, cx))
}

/// Nothing to count is nothing to say.
fn count(number: usize) -> Div {
    div()
        .flex_none()
        .text_xs()
        .text_color(color(theme::MUTED))
        .when(number > 0, |this| this.child(number.to_string()))
}

fn heading(label: &'static str, number: Option<usize>) -> Div {
    h_flex()
        .flex_none()
        .mt_3()
        .px_2p5()
        .py_1()
        .gap_1p5()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::MUTED))
        .child(label)
        .children(number.map(|number| {
            div()
                .font_weight(FontWeight::NORMAL)
                .child(format!("({number})"))
        }))
}

fn warning() -> Icon {
    Icon::new(IconName::TriangleAlert)
        .size_4()
        .flex_none()
        .text_color(color(theme::GOLD))
}

fn listed(id: &'static str, games: &[Listed], cx: &mut App) -> Vec<AnyElement> {
    games
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, game)| {
            let image = artwork(
                &game.title,
                game.image_url.as_deref(),
                game.explicit,
                Shape::Square,
                THUMB,
                cx,
            );
            let opens = game.opens;
            row((id, index), false)
                .on_click(move |_, window, cx| opens.open(window, cx))
                .child(image)
                .child(div().flex_1().min_w_0().truncate().child(game.title))
                .child(match game.note {
                    Note::Discount(percent) => discount_badge(percent),
                    Note::Release(when) => div()
                        .flex_none()
                        .text_xs()
                        .text_color(color(theme::MUTED))
                        .child(when),
                })
                .into_any_element()
        })
        .collect()
}
