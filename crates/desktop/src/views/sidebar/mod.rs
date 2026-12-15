//! The bar at the left. What it lists depends on the tab the user is in.

mod library;

use std::cmp::Reverse;

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Icon, button::Button, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Platform, Store};

use self::library::LibrarySidebar;
use crate::{
    format,
    hint::Hint as _,
    nav::{Route, Tab},
    owned,
    state::{AppState, Phase, SettingsTab, sync_accounts},
    theme::{self, TypeScale as _, color},
    views::{
        platforms::overview,
        tiles::Opens,
        wishlist::{Wish, today, wishes},
    },
    widgets::{Shape, Soft as _, account_logo, artwork, discount_badge, page_icon},
};

pub const WIDTH: Pixels = px(256.);
/// Of the pictures beside the names.
const THUMB: Pixels = px(22.);
/// The deals listed. The others are on a tab of the wishes.
const MAX_LISTED: usize = 10;

/// What the bars count. The window redraws for every image that arrives, so these are worked out
/// again only when the library, the prices or the day change.
#[derive(Default)]
struct Counts {
    /// The revision of the state and the day they were counted for.
    key: Option<(u64, NaiveDate)>,
    on_sale: usize,
    /// The biggest discounts first.
    deals: Vec<Deal>,
    accounts: Vec<(Platform, usize)>,
}

/// A wished game being sold for less than usual.
#[derive(Clone)]
struct Deal {
    title: String,
    cover_url: Option<String>,
    explicit: bool,
    opens: Opens,
    discount: u8,
}

impl Counts {
    fn of(state: &AppState, key: (u64, NaiveDate)) -> Self {
        let wishes = wishes(&state.library);
        let mut deals: Vec<(u8, &Wish)> = wishes
            .iter()
            .filter_map(|wish| Some((wish.discount(state)?, wish)))
            .collect();
        deals.sort_by_key(|(discount, wish)| {
            let price = wish.price(state).map(|price| price.current);
            (Reverse(*discount), price)
        });
        let deal = |(discount, wish): &(u8, &Wish)| {
            let (cover_url, explicit) = wish.cover();
            Deal {
                title: wish.title().to_owned(),
                cover_url: cover_url.map(str::to_owned),
                explicit,
                opens: Opens::wish(wish),
                discount: *discount,
            }
        };
        Self {
            key: Some(key),
            on_sale: deals.len(),
            deals: deals.iter().take(MAX_LISTED).map(deal).collect(),
            accounts: Platform::ALL
                .into_iter()
                .map(|platform| (platform, overview(platform, state)))
                .collect(),
        }
    }
}

pub struct Sidebar {
    library: Entity<LibrarySidebar>,
    counts: Counts,
}

impl Sidebar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            library: cx.new(|cx| LibrarySidebar::new(window, cx)),
            counts: Counts::default(),
        }
    }

    fn store(&self, cx: &mut App) -> AnyElement {
        let route = AppState::get(cx).route;
        let on_sale = self.counts.on_sale;
        let deals = deals(&self.counts.deals, cx);
        scrolled("store-sidebar")
            .child(heading("Lojas", None).mt_0())
            .children(Store::ALL.map(|store| {
                let platform = store.platform();
                item(Route::Shop(store), format::platform(platform), route)
            }))
            .when(!deals.is_empty(), |this| {
                this.child(heading("Desejados em promoção", Some(on_sale)))
                    .children(deals)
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
                let face = account_logo(platform);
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
                            .text_step(theme::LABEL)
                            .text_color(color(theme::MUTED))
                            .child(details),
                    );
                row(("account", platform as usize), route == target)
                    .h(px(50.))
                    .on_click(move |_, _, cx| AppState::navigate(target, cx))
                    .child(div().flex_none().size(px(32.)).child(face))
                    .child(names)
                    .when(expired && platform == Platform::Playstation, |this| {
                        this.child(warning()).hint("O acesso à PlayStation venceu")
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
                        .soft()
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
        let hidden_from_library = (state.config.hidden_from_library.iter())
            .filter(|owned| owned::resolve(**owned, state).is_some())
            .count();
        let expired = state.integrations.playstation_expired;
        let tabs = [
            (SettingsTab::Profile, IconName::CircleUser, "Perfil", false),
            (SettingsTab::General, IconName::Settings, "Geral", false),
            (
                SettingsTab::Appearance,
                IconName::Palette,
                "Aparência",
                false,
            ),
            (
                SettingsTab::Downloads,
                IconName::Download,
                "Downloads",
                false,
            ),
            (
                SettingsTab::Emulators,
                IconName::Gamepad2,
                "Emuladores",
                false,
            ),
            (
                SettingsTab::Integrations,
                IconName::Plug,
                "Integrações",
                expired,
            ),
            (
                SettingsTab::Hidden,
                IconName::EyeOff,
                "Ocultos das contas",
                false,
            ),
            (
                SettingsTab::HiddenFromLibrary,
                IconName::EyeOff,
                "Ocultos da biblioteca",
                false,
            ),
            (SettingsTab::Backup, IconName::Archive, "Backup", false),
        ];
        scrolled("settings-sidebar")
            .children(tabs.map(|(tab, icon, label, needs_attention)| {
                let active = tab == current;
                // Few lines, read one by one: there is room for them to be larger than a list.
                let tint = if active { theme::ACCENT } else { theme::MUTED };
                row(label, active)
                    .h(px(42.))
                    .px_3()
                    .gap_3()
                    .text_step(theme::LEAD)
                    .font_weight(FontWeight::MEDIUM)
                    .child(Icon::new(icon).size_5().text_color(color(tint)))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .on_click(move |_, _, cx| AppState::open_settings(tab, cx))
                    .when(needs_attention, |this| this.child(warning()))
                    .when(tab == SettingsTab::Hidden, |this| this.child(count(hidden)))
                    .when(tab == SettingsTab::HiddenFromLibrary, |this| {
                        this.child(count(hidden_from_library))
                    })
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
            // Their pages have the whole window.
            Some(Tab::Diary | Tab::Wishes) => return div(),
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
        .text_step(theme::CAPTION)
        .text_color(color(if active { theme::STRONG } else { theme::TEXT }))
        .when(active, |this| this.bg(color(theme::SELECTED)))
        // Set even when it changes nothing, or GPUI misses the pointer leaving the active one.
        .hover(|this| {
            if active {
                return this;
            }
            this.bg(color(theme::RAISED))
                .text_color(color(theme::STRONG))
        })
}

/// A line whose menu is open, as if the pointer were still on it.
fn lit(row: Stateful<Div>, is_open: bool) -> Stateful<Div> {
    row.when(is_open, |this| {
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
fn item(target: Route, label: &'static str, current: Route) -> Stateful<Div> {
    let active = target == current;
    labelled(row(label, active), page_icon(target), label, active)
        .on_click(move |_, _, cx| AppState::navigate(target, cx))
}

/// Nothing to count is nothing to say.
fn count(number: usize) -> Div {
    div()
        .flex_none()
        .text_step(theme::LABEL)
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
        .text_step(theme::LABEL)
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

fn deals(games: &[Deal], cx: &mut App) -> Vec<AnyElement> {
    games
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, game)| {
            let image = artwork(
                &game.title,
                game.cover_url.as_deref(),
                game.explicit,
                Shape::Square,
                THUMB,
                cx,
            );
            let opens = game.opens;
            row(("deal", index), false)
                .on_click(move |_, window, cx| opens.open(window, cx))
                .child(image)
                .child(div().flex_1().min_w_0().truncate().child(game.title))
                .child(discount_badge(game.discount))
                .into_any_element()
        })
        .collect()
}
