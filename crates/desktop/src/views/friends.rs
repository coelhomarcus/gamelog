//! The window with what the friends are doing on the connected accounts. It is apart from the main
//! one, so it can stay beside a game or on another screen.

use crate::widgets::Button;
use chrono::Utc;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, TITLE_BAR_HEIGHT, TitleBar, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Friend, FriendOwner, FriendsProblem, Platform, Presence};

use crate::{
    format,
    hint::Hint as _,
    profile,
    state::{AppState, Friends, Loaded, Phase, SettingsTab, in_main_window},
    theme::{self, TypeScale as _, color},
    widgets::{
        Glassy as _, avatar, bar_button, bar_icons, fact_card, placeholder, platform_icon,
        profile_picture, sheen,
    },
};

const WINDOW_SIZE: Size<Pixels> = size(px(300.), px(620.));
/// Between this window and the corner of the main one, the first time it opens.
const MARGIN: Pixels = px(24.);
const AVATAR_SIZE: Pixels = px(32.);

/// The window, while it is open.
struct OpenWindow(AnyWindowHandle);

impl Global for OpenWindow {}

/// For the title bar of the main window: opens the window of the friends. Not there when no
/// account with friends is connected.
pub fn open_button(cx: &App) -> Option<Button> {
    let state = AppState::get(cx);
    let nobody = matches!(&state.friends, Friends::Ready(accounts) if accounts.is_empty());
    if nobody || !matches!(state.phase, Phase::Loading | Phase::Ready) {
        return None;
    }
    let online = match &state.friends {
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
        bar_button("open-friends", bar_icons::FRIENDS)
            .tooltip(label)
            // The main window is being updated, and its place is needed to open the other.
            .on_click(|_, _, cx| cx.defer(open)),
    )
}

/// Opens the window, or brings the one already open to the front.
fn open(cx: &mut App) {
    if let Some(&OpenWindow(handle)) = cx.try_global()
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(place(cx))),
        is_resizable: false,
        is_minimizable: true,
        ..TitleBar::window_options()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title("Amigos");
        cx.set_global(OpenWindow(window.window_handle()));
        window.on_window_should_close(cx, |_, cx| {
            save_place(cx);
            true
        });
        cx.new(|cx| FriendsWindow::new(window, cx))
    })
    .detach_and_log_err(cx);
}

/// Where the window was left, unless that screen is gone. At first, the top right corner of the
/// main window, below the button.
fn place(cx: &mut App) -> Bounds<Pixels> {
    // Only where it was left counts: its size is fixed.
    if let Some([x, y, ..]) = AppState::get(cx).config.friends_window {
        let left = Bounds::new(point(px(x), px(y)), WINDOW_SIZE);
        // By its top, which is what the user drags it by.
        let handle = left.origin + point(left.size.width / 2., px(10.));
        if (cx.displays().iter()).any(|display| display.bounds().contains(&handle)) {
            return left;
        }
    }
    let mut main = None;
    in_main_window(cx, |window, _| main = Some(window.bounds()));
    match main {
        Some(main) => {
            let origin = point(
                main.right() - WINDOW_SIZE.width - MARGIN,
                main.top() + crate::shell::TITLE_BAR_HEIGHT + MARGIN,
            );
            Bounds::new(origin, WINDOW_SIZE)
        }
        None => Bounds::centered(None, WINDOW_SIZE, cx),
    }
}

/// What the user asked for is in the main window, which may be minimised or behind a game.
fn show_main_window(cx: &mut App) {
    in_main_window(cx, |window, _| crate::bring_to_front(window));
}

/// Only worth a line in the log: at worst the window opens in its first place.
fn save_place(cx: &App) {
    if let Err(error) = AppState::get(cx).config.save() {
        eprintln!("cannot save the place of the friends window: {error:#}");
    }
}

/// How a friend is listed. In the order of the window.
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

pub struct FriendsWindow {
    /// Who is offline is a long list that says little, so it starts closed.
    shows_offline: bool,
    _subscriptions: [Subscription; 2],
}

impl FriendsWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let moved = cx.observe_window_bounds(window, |_, window, cx| {
            // A minimised or maximised window says nothing about where it belongs.
            let WindowBounds::Windowed(bounds) = window.window_bounds() else {
                return;
            };
            let place = [
                bounds.origin.x,
                bounds.origin.y,
                bounds.size.width,
                bounds.size.height,
            ];
            AppState::global(cx).update(cx, |state, _| {
                state.config.friends_window = Some(place.map(f32::from));
            });
        });
        let quitting = cx.on_app_quit(|_, cx| {
            save_place(cx);
            async {}
        });
        Self {
            shows_offline: false,
            _subscriptions: [moved, quitting],
        }
    }
}

impl Render for FriendsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let friends = AppState::get(cx).friends.clone();
        let state = AppState::get(cx);
        let me = profile::shown(&profile::current(&state.config), &state.profiles);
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
            .size_full()
            .bg(color(theme::BACKGROUND))
            .text_color(color(theme::TEXT))
            .child(
                // Of a fixed size, so it is minimised or closed and never maximised.
                TitleBar::new()
                    .window_controls(false)
                    .bg(color(theme::SIDEBAR))
                    .border_color(color(theme::SIDEBAR))
                    .child(
                        div()
                            .text_step(theme::CAPTION)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .child("Amigos"),
                    )
                    .child(
                        h_flex()
                            .h_full()
                            .child(control("minimize", IconName::WindowMinimize, false))
                            .child(control("close", IconName::WindowClose, true)),
                    ),
            )
            .child(header(&me, &platforms_of(&friends), cx))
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

/// The user, as the profile has them: the friends come from every account, so no one store's
/// name is theirs here. Its button opens the profile in the settings.
fn header(me: &profile::Shown, platforms: &[Platform], cx: &mut App) -> impl IntoElement + use<> {
    let face = profile_picture(me, cx);
    let accounts = platforms.iter().map(|platform| {
        platform_icon(*platform)
            .size_3p5()
            .text_color(color(theme::MUTED))
    });
    let edit = Button::new("edit-profile")
        .glassy()
        .small()
        .icon(IconName::Pencil)
        .label("Editar perfil")
        .on_click(|_, _, cx| {
            AppState::open_settings(SettingsTab::Profile, cx);
            show_main_window(cx);
        });
    h_flex()
        .flex_none()
        .px_4()
        .pt_1()
        .pb_3()
        .gap_3()
        .bg(color(theme::SIDEBAR))
        .border_b_1()
        .border_color(color(theme::BORDER))
        .child(div().flex_none().size(px(40.)).child(face))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(me.name.clone()),
                )
                .child(h_flex().gap_1p5().pt_0p5().children(accounts)),
        )
        .child(edit)
}

/// A button of the window, drawn as the kit draws its own. It acts on the click itself: in a window
/// that cannot be resized, the area Windows reads for the buttons answers to nothing.
fn control(id: &'static str, icon: IconName, closes: bool) -> impl IntoElement {
    h_flex()
        .id(id)
        .w(TITLE_BAR_HEIGHT)
        .h_full()
        .flex_none()
        .justify_center()
        .text_color(color(theme::TEXT))
        .hover(move |this| this.bg(sheen()).text_color(color(theme::STRONG)))
        // Taken here, so the title bar does not start moving the window.
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if closes {
                save_place(cx);
                window.remove_window();
            } else {
                window.minimize_window();
            }
        })
        .child(Icon::new(icon).small())
}

/// The accounts the friends come from, in the order they are listed.
fn platforms_of(friends: &Friends) -> Vec<Platform> {
    match friends {
        Friends::Ready(accounts) => accounts.iter().map(|account| account.platform).collect(),
        Friends::Pending | Friends::Failed(_) => vec![],
    }
}

impl FriendsWindow {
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
                    format!(
                        "O acesso à {name} venceu. Troque o NPSSO em Configurações > Integrações."
                    ),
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
                    .when_some(details, |this, details| this.hint(details))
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
        .text_step(theme::LABEL)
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
        .text_step(theme::LABEL)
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
    let present = friend.presence != Presence::Offline;
    let dot = match friend.presence {
        Presence::Online => theme::SUCCESS,
        Presence::Away => theme::GOLD,
        Presence::Offline => theme::MUTED,
    };
    div()
        .relative()
        .flex_none()
        .size(AVATAR_SIZE)
        .child({
            let picture = avatar(friend.avatar_url.as_deref(), &friend.name, cx);
            crate::motion::draw(move |w, cx| {
                let t = crate::motion::value(
                    "presence",
                    if present { 1. } else { 0.5 },
                    crate::motion::NORMAL,
                    w,
                    cx,
                );
                div().size_full().opacity(t).child(picture)
            })
        })
        .child(
            div()
                .absolute()
                .right(px(-2.))
                .bottom(px(-2.))
                .size(px(12.))
                .rounded_full()
                .border_2()
                .border_color(color(theme::BACKGROUND))
                .bg(color(theme::BACKGROUND))
                .child(crate::motion::draw(move |w, cx| {
                    let (old, t) =
                        crate::motion::changed("dot", color(dot), crate::motion::NORMAL, w, cx);
                    let tint =
                        old.map_or(color(dot), |previous| previous.blend(color(dot).opacity(t)));
                    div().size_full().rounded_full().bg(tint)
                })),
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
        this.cursor_pointer().on_click(move |_, _, cx| {
            AppState::open_game(id, cx);
            show_main_window(cx);
        })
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
        .hover(|this| this.bg(sheen()))
        .child(face)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_step(theme::CAPTION)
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
                        .text_step(theme::LABEL)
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

/// The friends who have the game: on Steam those who own `app_id`, the ones who played it most
/// first, then on PlayStation those who played `title_id`, the ones who got furthest first. Nothing
/// while they are read, when none has it, or when the platforms cannot say: friends who hide their
/// games are not there.
pub fn owners(app_id: Option<i64>, title_id: Option<&str>, cx: &mut App) -> Option<Div> {
    let state = AppState::get(cx);
    let ready = |entry: Option<&Loaded<Vec<FriendOwner>>>| match entry {
        Some(Loaded::Ready(found)) => found.clone(),
        _ => vec![],
    };
    let steam = ready(app_id.and_then(|id| state.owners.get(&id)));
    let playstation = ready(title_id.and_then(|id| state.players.get(id)));
    // The logo of the box says where they are from, when it is one place only.
    let source = match (steam.is_empty(), playstation.is_empty()) {
        (true, true) => return None,
        (false, true) => Some(Platform::Steam),
        (true, false) => Some(Platform::Playstation),
        (false, false) => None,
    };
    let owners: Vec<FriendOwner> = steam.into_iter().chain(playstation).collect();
    let rest = owners.len().saturating_sub(SHOWN_OWNERS);
    let rows: Vec<_> = owners
        .iter()
        .take(SHOWN_OWNERS)
        .map(|owner| {
            let how_far = match owner.trophy_progress {
                Some(progress) => format!("{progress}% dos troféus"),
                None => format::playtime(owner.playtime_minutes),
            };
            h_flex()
                .gap_2()
                .text_step(theme::CAPTION)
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
                .when(source.is_none(), |this| {
                    this.child(
                        platform_icon(owner.platform)
                            .size_3p5()
                            .text_color(color(theme::MUTED)),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(how_far),
                )
        })
        .collect();
    let count = div()
        .text_step(theme::LABEL)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::STRONG))
        .child(owners.len().to_string())
        .into_any_element();
    Some(
        fact_card("Amigos com o jogo", source, Some(count))
            .gap_2p5()
            .children(rows)
            .when(rest > 0, |this| {
                this.child(
                    div()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(format!("e mais {rest}")),
                )
            }),
    )
}
#[cfg(test)]
mod tests {
    use uroboros_shared::{Friend, FriendGame, Platform, Presence};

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
