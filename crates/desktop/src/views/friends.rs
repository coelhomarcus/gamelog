//! The bar at the right with what the friends are doing on the connected accounts. Closed, it
//! takes no room: a button at the foot of the window opens it.

use chrono::Utc;
use gamelog_shared::{Friend, FriendsProblem, Platform, Presence};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    api::ApiError,
    format,
    state::{AppState, Friends, Loaded, Phase, Route, notify_error},
    theme::{self, color},
    widgets::{ICON_BUTTON, avatar, icon_only, placeholder, platform_icon},
};

const OPEN_WIDTH: Pixels = px(248.);
/// A narrower window has no room for a screen between two bars, so this one covers part of it.
const ROOMY_WINDOW: Pixels = px(1180.);
const AVATAR_SIZE: Pixels = px(32.);
/// Drawn on a grid of 15 pixels, the size it is shown at.
const ICON: &[u8] = include_bytes!("../../assets/friends.svg");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// There are no friends to show, or this is no place for them.
    Absent,
    Closed,
    /// Beside the screen.
    Beside,
    /// Over the right side of the screen.
    Over,
}

pub fn mode(window: &Window, cx: &App) -> Mode {
    let state = AppState::get(cx);
    // No account with friends is connected to the server.
    let nobody = matches!(&state.friends, Friends::Ready(accounts) if accounts.is_empty());
    if state.route == Route::Settings
        || !matches!(state.phase, Phase::Loading | Phase::Ready)
        || nobody
    {
        Mode::Absent
    } else if is_roomy(window) {
        if state.config.friends_collapsed {
            Mode::Closed
        } else {
            Mode::Beside
        }
    } else if state.friends_over {
        Mode::Over
    } else {
        Mode::Closed
    }
}

fn is_roomy(window: &Window) -> bool {
    window.viewport_size().width >= ROOMY_WINDOW
}

/// What the bar takes from the screens.
pub fn width(window: &Window, cx: &App) -> Pixels {
    if mode(window, cx) == Mode::Beside {
        OPEN_WIDTH
    } else {
        px(0.)
    }
}

/// Opens or closes the bar. Beside the screen, that is remembered. Over it, it would be in the way
/// the next time the app starts.
fn set_open(open: bool, window: &mut Window, cx: &mut App) {
    let is_roomy = is_roomy(window);
    let saved = AppState::global(cx).update(cx, |state, cx| {
        cx.notify();
        if !is_roomy {
            state.friends_over = open;
            return Ok(());
        }
        state.config.friends_collapsed = !open;
        state.config.save()
    });
    if let Err(error) = saved {
        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
    }
}

/// For the foot of the window: opens the bar, or closes it.
pub fn toggle_button(window: &Window, cx: &App) -> Option<Button> {
    let is_open = match mode(window, cx) {
        Mode::Absent => return None,
        Mode::Closed => false,
        Mode::Beside | Mode::Over => true,
    };
    let online = match &AppState::get(cx).friends {
        Friends::Ready(accounts) => accounts
            .iter()
            .flat_map(|account| &account.friends)
            .filter(|friend| friend.presence != Presence::Offline)
            .count(),
        Friends::Pending | Friends::Failed(_) => 0,
    };
    let label = match online {
        0 => "Amigos".to_owned(),
        _ => format!("Amigos · {online} online"),
    };
    Some(
        Button::new("toggle-friends")
            .small()
            .ghost()
            .icon(Icon::empty().data(ICON))
            .label(label)
            .on_click(move |_, window, cx| set_open(!is_open, window, cx)),
    )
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        v_flex()
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(color(theme::BORDER))
            .bg(color(theme::BACKGROUND))
            .w(OPEN_WIDTH)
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
                    .child(
                        icon_only(
                            Button::new("close-friends").ghost(),
                            IconName::PanelRightClose,
                            ICON_BUTTON,
                        )
                        .tooltip("Fechar amigos")
                        .on_click(|_, window, cx| set_open(false, window, cx)),
                    ),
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
                    .rounded(theme::RADIUS_SM)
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

/// A friend. When what they play is in the catalogue, a click opens it.
fn item(base: Div, platform: Platform, friend: &Friend, cx: &App) -> Stateful<Div> {
    let game = game_of(friend, AppState::get(cx));
    base.id(SharedString::from(format!(
        "friend-{platform:?}-{}",
        friend.id
    )))
    .flex_none()
    .when_some(game, |this, id| {
        this.cursor_pointer()
            .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx))
    })
}

fn row(platform: Platform, friend: Friend, cx: &mut App) -> impl IntoElement + use<> {
    let group = Group::of(&friend);
    let face = face(&friend, cx);
    item(h_flex(), platform, &friend, cx)
        .px_2()
        .py_1p5()
        .gap_3()
        .rounded(theme::RADIUS)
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
            platform_icon(platform)
                .size_3p5()
                .text_color(color(theme::MUTED)),
        )
}

/// Friends listed before the rest are only counted.
const SHOWN_OWNERS: usize = 6;
const OWNER_AVATAR: Pixels = px(24.);

/// The Steam friends who own `app_id`, the ones who played it most first. Nothing while they are
/// read, when none has it, or when Steam cannot say: friends with private profiles are not there.
pub fn owners(app_id: Option<i64>, cx: &mut App) -> Option<Div> {
    let state = AppState::get(cx);
    let Some(Loaded::Ready(owners)) = state.owners.get(&app_id?) else {
        return None;
    };
    if owners.is_empty() {
        return None;
    }
    let owners = owners.clone();
    let rest = owners.len().saturating_sub(SHOWN_OWNERS);
    let rows: Vec<_> = owners
        .iter()
        .take(SHOWN_OWNERS)
        .map(|owner| {
            h_flex()
                .gap_2()
                .text_sm()
                .child(div().flex_none().size(OWNER_AVATAR).child(avatar(
                    owner.avatar_url.as_deref(),
                    &owner.name,
                    cx,
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(color(theme::STRONG))
                        .child(owner.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(color(theme::MUTED))
                        .child(format::playtime(owner.playtime_minutes)),
                )
        })
        .collect();
    Some(
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(platform_icon(Platform::Steam).size_4())
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .child(format::count(
                                owners.len(),
                                "amigo tem este jogo",
                                "amigos têm este jogo",
                            )),
                    ),
            )
            .children(rows)
            .when(rest > 0, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(color(theme::MUTED))
                        .child(format!("e mais {rest}")),
                )
            }),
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
