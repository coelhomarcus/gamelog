//! The bar at the left: the accounts, or the tabs of the settings. The diary and the wishes have
//! the whole window.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Platform;

use crate::{
    format,
    hint::Hint as _,
    nav::{Route, Tab},
    state::{AppState, Phase, SettingsTab, sync_accounts},
    theme::{self, TypeScale as _, color},
    views::platforms::overview,
    widgets::{Glassy as _, account_logo, chosen, sheen},
};

pub const WIDTH: Pixels = px(256.);

/// What the bar counts. The window redraws for every image that arrives, so these are worked out
/// again only when the library changes.
#[derive(Default)]
struct Counts {
    /// The revision of the state they were counted for.
    key: Option<u64>,
    accounts: Vec<(Platform, usize)>,
}

impl Counts {
    fn of(state: &AppState, key: u64) -> Self {
        Self {
            key: Some(key),
            accounts: Platform::ALL
                .into_iter()
                .map(|platform| (platform, overview(platform, state)))
                .collect(),
        }
    }
}

#[derive(Default)]
pub struct Sidebar {
    counts: Counts,
}

impl Sidebar {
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
                        .glassy()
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
            (SettingsTab::Profile, IconName::CircleUser, "Perfil", false),
            (SettingsTab::General, IconName::Settings, "Geral", false),
            (
                SettingsTab::Appearance,
                IconName::Palette,
                "Aparência",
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
            }))
            .into_any_element()
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let key = state.revision;
        if self.counts.key != Some(key) {
            self.counts = Counts::of(state, key);
        }
        let content = match state.route.tab() {
            // Their pages have the whole window.
            Some(Tab::Profile | Tab::Diary | Tab::Wishes) => return div(),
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
        .relative()
        .child(crate::motion::draw(move |w, cx| {
            let t = crate::motion::value(
                "selected",
                u8::from(active) as f32,
                crate::motion::NORMAL,
                w,
                cx,
            );
            div()
                .absolute()
                .inset_0()
                .rounded(theme::RADIUS_SM)
                .bg(chosen())
                .opacity(t)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_2()
                        .bottom_2()
                        .w(px(2.))
                        .rounded_full()
                        .bg(color(theme::PRIMARY)),
                )
        }))
        // Set even when it changes nothing, or GPUI misses the pointer leaving the active one.
        .hover(|this| {
            if active {
                return this;
            }
            this.bg(sheen()).text_color(color(theme::STRONG))
        })
}

/// Nothing to count is nothing to say.
fn count(number: usize) -> Div {
    div()
        .flex_none()
        .text_step(theme::LABEL)
        .text_color(color(theme::MUTED))
        .when(number > 0, |this| {
            this.child(crate::motion::counter(number.to_string()))
        })
}

fn warning() -> Icon {
    Icon::new(IconName::TriangleAlert)
        .size_4()
        .flex_none()
        .text_color(color(theme::GOLD))
}
