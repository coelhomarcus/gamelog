//! The bar at the right with what the friends are doing on the connected accounts. It collapses
//! into a rail with the avatars of who is online.

use chrono::Utc;
use gamelog_shared::{Friend, FriendsProblem, Platform, Presence};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    api::ApiError,
    format,
    state::{AppState, Friends, Phase, Route, notify_error},
    theme::{self, color},
    widgets::{ICON_BUTTON, avatar, icon_only, placeholder},
};

const OPEN_WIDTH: Pixels = px(248.);
const RAIL_WIDTH: Pixels = px(56.);
/// A narrower window has no room for a screen between two open bars, so it gets the rail.
const ROOMY_WINDOW: Pixels = px(1180.);
const AVATAR_SIZE: Pixels = px(32.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Hidden,
    Rail,
    Open,
}

fn mode(window: &Window, cx: &App) -> Mode {
    let state = AppState::get(cx);
    // No account with friends is connected to the server.
    let nobody = matches!(&state.friends, Friends::Ready(accounts) if accounts.is_empty());
    if state.route == Route::Settings
        || !matches!(state.phase, Phase::Loading | Phase::Ready)
        || nobody
    {
        Mode::Hidden
    } else if state.config.friends_collapsed || !is_roomy(window) {
        Mode::Rail
    } else {
        Mode::Open
    }
}

fn is_roomy(window: &Window) -> bool {
    window.viewport_size().width >= ROOMY_WINDOW
}

/// What the bar takes from the screens. Zero when it is not there.
pub fn width(window: &Window, cx: &App) -> Pixels {
    match mode(window, cx) {
        Mode::Hidden => px(0.),
        Mode::Rail => RAIL_WIDTH,
        Mode::Open => OPEN_WIDTH,
    }
}

/// How a friend is listed. In the order of the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Playing,
    Online,
    Offline,
}

impl Group {
    fn of(friend: &Friend) -> Self {
        match friend.presence {
            Presence::Offline => Self::Offline,
            _ if friend.game.is_some() => Self::Playing,
            _ => Self::Online,
        }
    }
}

/// Everybody of a group: who is there before who is away, then by name.
fn members(group: Group, everybody: &[(Platform, Friend)]) -> Vec<(Platform, Friend)> {
    let mut members: Vec<_> = everybody
        .iter()
        .filter(|(_, friend)| Group::of(friend) == group)
        .cloned()
        .collect();
    members.sort_by_cached_key(|(_, friend)| {
        (
            friend.presence == Presence::Away,
            format::fold(&friend.name),
        )
    });
    members
}

#[derive(Default)]
pub struct FriendsBar {
    /// Who is offline is a long list that says little, so it starts closed.
    shows_offline: bool,
}

impl Render for FriendsBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let friends = AppState::get(cx).friends.clone();
        let everybody: Vec<(Platform, Friend)> = match &friends {
            Friends::Ready(accounts) => accounts
                .iter()
                .flat_map(|account| {
                    let platform = account.platform;
                    account.friends.iter().map(move |f| (platform, f.clone()))
                })
                .collect(),
            Friends::Pending | Friends::Failed(_) => vec![],
        };
        let is_open = mode(window, cx) == Mode::Open;
        let bar = v_flex()
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(color(theme::BORDER));
        if is_open {
            bar.w(OPEN_WIDTH)
                .child(
                    h_flex()
                        .flex_none()
                        .h(px(48.))
                        .pl_4()
                        .pr_3()
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child("Amigos"),
                        )
                        .child(toggle(true, is_roomy(window))),
                )
                .child(
                    v_flex()
                        .id("friends")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_2()
                        .pb_3()
                        .gap_0p5()
                        .children(notes(&friends))
                        .when(friends == Friends::Pending, |this| {
                            this.children((0..6).map(|_| waiting_row()))
                        })
                        .children(self.groups(&friends, &everybody, cx)),
                )
        } else {
            let present: Vec<_> = [Group::Playing, Group::Online]
                .into_iter()
                .flat_map(|group| members(group, &everybody))
                .map(|(platform, friend)| rail_item(platform, friend, cx))
                .collect();
            bar.w(RAIL_WIDTH)
                .items_center()
                .child(
                    h_flex()
                        .flex_none()
                        .h(px(48.))
                        .child(toggle(false, is_roomy(window))),
                )
                .child(
                    v_flex()
                        .id("friends-rail")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .items_center()
                        .overflow_y_scroll()
                        .pt_1()
                        .pb_3()
                        .gap_3()
                        .children(present),
                )
        }
    }
}

impl FriendsBar {
    fn groups(
        &self,
        friends: &Friends,
        everybody: &[(Platform, Friend)],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Friends::Ready(accounts) = friends else {
            return vec![];
        };
        let mut items = Vec::new();
        for (group, label) in [(Group::Playing, "Jogando"), (Group::Online, "Online")] {
            let members = members(group, everybody);
            if members.is_empty() {
                continue;
            }
            items.push(heading(label, members.len()).into_any_element());
            items.extend(
                members
                    .into_iter()
                    .map(|(platform, friend)| row(platform, friend, cx).into_any_element()),
            );
        }
        // An account that could not be read already says so above.
        let was_read = accounts.iter().any(|account| account.problem.is_none());
        if items.is_empty() && was_read {
            let text = if everybody.is_empty() {
                "Nenhum amigo por aqui."
            } else {
                "Ninguém online agora."
            };
            items.push(note(text).into_any_element());
        }
        let offline = members(Group::Offline, everybody);
        if !offline.is_empty() {
            let shown = self.shows_offline;
            items.push(
                heading("Offline", offline.len())
                    .id("friends-offline")
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|this| this.text_color(color(theme::STRONG)))
                    .child(div().flex_1())
                    .child(
                        Icon::new(if shown {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .size_3p5(),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shows_offline = !this.shows_offline;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if shown {
                items.extend(
                    offline
                        .into_iter()
                        .map(|(platform, friend)| row(platform, friend, cx).into_any_element()),
                );
            }
        }
        items
    }
}

/// The button that opens and collapses the bar.
fn toggle(is_open: bool, is_roomy: bool) -> Button {
    let (icon, tooltip) = match (is_open, is_roomy) {
        (true, _) => (IconName::PanelRightClose, "Recolher amigos"),
        (false, true) => (IconName::PanelRightOpen, "Abrir amigos"),
        (false, false) => (IconName::Users, "Aumente a janela para abrir os amigos"),
    };
    let button = icon_only(Button::new("toggle-friends").ghost(), icon, ICON_BUTTON);
    let button = button.tooltip(tooltip);
    if !is_open && !is_roomy {
        return button;
    }
    button.on_click(move |_, window, cx| {
        let saved = AppState::global(cx).update(cx, |state, cx| {
            state.config.friends_collapsed = is_open;
            cx.notify();
            state.config.save()
        });
        if let Err(error) = saved {
            notify_error(format!("Não foi possível salvar: {error}"), window, cx);
        }
    })
}

/// Why friends are missing.
fn notes(friends: &Friends) -> Vec<AnyElement> {
    let accounts = match friends {
        Friends::Pending => return vec![],
        // A server older than the app does not know the address.
        Friends::Failed(ApiError::NotFound) => {
            return vec![note("Atualize o servidor para ver seus amigos.").into_any_element()];
        }
        Friends::Failed(error) => return vec![note(error.to_string()).into_any_element()],
        Friends::Ready(accounts) => accounts,
    };
    accounts
        .iter()
        .enumerate()
        .filter_map(|(index, account)| {
            let name = format::platform(account.platform);
            let (text, details) = match account.problem.clone()? {
                FriendsProblem::PrivateList => (
                    format!(
                        "Sua lista de amigos da {name} não está pública. Mude em Editar perfil, \
                         Privacidade."
                    ),
                    None,
                ),
                FriendsProblem::Expired => (
                    format!("O acesso à {name} venceu. Troque o PSN_NPSSO no servidor."),
                    None,
                ),
                FriendsProblem::Failed(error) => (
                    format!("Não foi possível buscar seus amigos da {name}."),
                    Some(SharedString::from(error)),
                ),
            };
            Some(
                note(text)
                    .id(("friends-problem", index))
                    .when_some(details, |this, details| {
                        this.tooltip(move |window, cx| {
                            Tooltip::new(details.clone()).build(window, cx)
                        })
                    })
                    .into_any_element(),
            )
        })
        .collect()
}

fn note(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .px_2()
        .py_2()
        .text_xs()
        .text_color(color(theme::MUTED))
        .child(text.into())
}

fn heading(label: &'static str, count: usize) -> Div {
    h_flex()
        .flex_none()
        .px_2()
        .pt_3()
        .pb_1()
        .gap_1p5()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::MUTED))
        .child(label)
        .child(
            div()
                .font_weight(FontWeight::NORMAL)
                .child(count.to_string()),
        )
}

fn waiting_row() -> impl IntoElement {
    h_flex()
        .flex_none()
        .px_2()
        .py_1p5()
        .gap_3()
        .child(placeholder().flex_none().size(AVATAR_SIZE).rounded_full())
        .child(
            v_flex()
                .gap_1p5()
                .child(placeholder().w(px(110.)).h(px(10.)))
                .child(placeholder().w(px(70.)).h(px(8.))),
        )
}

/// The avatar with the presence in its corner.
fn face(friend: &Friend, cx: &mut App) -> Div {
    let dot = match friend.presence {
        Presence::Online => theme::SUCCESS,
        Presence::Away => theme::GOLD,
        Presence::Offline => theme::MUTED,
    };
    div()
        .relative()
        .flex_none()
        .size(AVATAR_SIZE)
        .child(
            div()
                .size_full()
                .when(friend.presence == Presence::Offline, |this| {
                    this.opacity(0.5)
                })
                .child(avatar(friend.avatar_url.as_deref(), &friend.name, cx)),
        )
        .child(
            div()
                .absolute()
                .right(px(-2.))
                .bottom(px(-2.))
                .size(px(12.))
                .rounded_full()
                .border_2()
                .border_color(color(theme::BACKGROUND))
                .bg(color(dot)),
        )
}

fn activity(friend: &Friend) -> String {
    match (&friend.game, friend.presence) {
        (_, Presence::Offline) => match friend.last_seen {
            Some(seen) => format!("Visto {}", format::ago(seen, Utc::now())),
            None => "Offline".into(),
        },
        (Some(game), _) => game.name.clone(),
        (None, Presence::Online) => "Online".into(),
        (None, Presence::Away) => "Ausente".into(),
    }
}

/// "Ana: Stray. PlayStation (PS5)": the names may not fit in the bar.
fn description(platform: Platform, friend: &Friend) -> SharedString {
    let name = format::platform(platform);
    let place = match &friend.system {
        Some(system) => format!("{name} ({system})"),
        None => name.to_owned(),
    };
    format!("{}: {}. {place}", friend.name, activity(friend)).into()
}

/// The game of the catalogue a friend is playing.
fn game_of(friend: &Friend, state: &AppState) -> Option<i64> {
    if friend.presence == Presence::Offline {
        return None;
    }
    let played = friend.game.as_ref()?;
    let name = format::fold(&played.name);
    let games = &state.library.games;
    games
        .iter()
        .find(|game| played.steam_app_id.is_some() && game.data.steam_app_id == played.steam_app_id)
        .or_else(|| {
            games
                .iter()
                .find(|game| format::fold(&game.data.title) == name)
        })
        .map(|game| game.id)
}

/// A friend with an avatar, a tooltip and, when what they play is in the catalogue, a click that
/// opens it.
fn item(base: Div, platform: Platform, friend: &Friend, cx: &App) -> Stateful<Div> {
    let text = description(platform, friend);
    let game = game_of(friend, AppState::get(cx));
    base.id(SharedString::from(format!(
        "friend-{platform:?}-{}",
        friend.id
    )))
    .flex_none()
    .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
    .when_some(game, |this, id| {
        this.cursor_pointer()
            .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx))
    })
}

fn rail_item(platform: Platform, friend: Friend, cx: &mut App) -> impl IntoElement + use<> {
    let face = face(&friend, cx);
    item(div(), platform, &friend, cx).child(face)
}

fn row(platform: Platform, friend: Friend, cx: &mut App) -> impl IntoElement + use<> {
    let group = Group::of(&friend);
    let face = face(&friend, cx);
    item(h_flex(), platform, &friend, cx)
        .px_2()
        .py_1p5()
        .gap_3()
        .rounded(px(8.))
        .hover(|this| this.bg(color(theme::SURFACE)))
        .child(face)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(if group == Group::Offline {
                            theme::MUTED
                        } else {
                            theme::STRONG
                        }))
                        .child(friend.name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(color(if group == Group::Playing {
                            theme::SUCCESS
                        } else {
                            theme::MUTED
                        }))
                        .child(activity(&friend)),
                ),
        )
        .child(
            Icon::new(match platform {
                Platform::Playstation => IconName::Gamepad2,
                _ => IconName::Monitor,
            })
            .size_3p5()
            .text_color(color(theme::MUTED)),
        )
}

#[cfg(test)]
mod tests {
    use gamelog_shared::{Friend, FriendGame, Platform, Presence};

    use super::{Group, members};

    fn friend(name: &str, presence: Presence, game: Option<&str>) -> (Platform, Friend) {
        let friend = Friend {
            id: name.into(),
            name: name.into(),
            avatar_url: None,
            presence,
            game: game.map(|name| FriendGame {
                name: name.into(),
                steam_app_id: None,
            }),
            system: None,
            last_seen: None,
        };
        (Platform::Steam, friend)
    }

    #[test]
    fn lists_who_is_there_before_who_is_away() {
        let everybody = [
            friend("bia", Presence::Away, None),
            friend("Zeca", Presence::Online, None),
            friend("Ícaro", Presence::Online, None),
            friend("Ana", Presence::Online, Some("Stray")),
            friend("Caio", Presence::Offline, None),
        ];
        let names = |group| -> Vec<String> {
            let members = members(group, &everybody);
            members.into_iter().map(|(_, friend)| friend.name).collect()
        };
        assert_eq!(names(Group::Playing), ["Ana"]);
        assert_eq!(names(Group::Online), ["Ícaro", "Zeca", "bia"]);
        assert_eq!(names(Group::Offline), ["Caio"]);
    }
}
