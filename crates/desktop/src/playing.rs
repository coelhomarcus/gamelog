//! Where each game stands between "Jogar" and its end, which is what its button says: it is
//! opening, it runs and can be stopped, or it is closing.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{App, Window};
use uroboros_shared::StoreFileId;

use crate::{
    api::runtime,
    downloads::{self, Download},
    launcher, sessions,
    state::{AppState, notify_error, play},
    toast,
};

/// A game not found for this long did not open, or has no process to be told by. Steam may
/// synchronise saves before it starts one.
const START_WAIT: Duration = Duration::from_secs(60);
/// How long a game has to close, saving or asking what it must, before forcing it is offered.
const CLOSE_WAIT: Duration = Duration::from_secs(8);
const KILL_WAIT: Duration = Duration::from_secs(3);

/// Something "Jogar" starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Played {
    /// A game of the catalogue.
    Game(i64),
    /// A Steam app out of the catalogue.
    App(i64),
    /// What came from JAST Store for a game out of the catalogue.
    Download(StoreFileId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Starting,
    Running,
    Closing,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Jogar",
            Self::Starting => "Abrindo…",
            Self::Running => "Parar de jogar",
            Self::Closing => "Fechando…",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Idle => IconName::Play,
            Self::Running => IconName::X,
            Self::Starting | Self::Closing => IconName::LoaderCircle,
        }
    }

    /// Nothing to do but wait.
    pub fn is_waiting(self) -> bool {
        matches!(self, Self::Starting | Self::Closing)
    }
}

/// The games that are not idle, and since when they are at their stage.
#[derive(Debug, Default)]
pub struct Playing {
    stages: HashMap<Played, (Stage, Instant)>,
}

impl Playing {
    fn stage(&self, game: Played) -> Stage {
        self.stages
            .get(&game)
            .map_or(Stage::Idle, |(stage, _)| *stage)
    }

    fn set(&mut self, game: Played, stage: Stage, now: Instant) {
        self.stages.insert(game, (stage, now));
    }

    /// How long until the processes are worth another look: soon while a button waits for them, and
    /// seldom enough otherwise not to take anything from the game.
    pub fn pause(&self) -> Duration {
        let is_waiting = self.stages.values().any(|(stage, _)| stage.is_waiting());
        Duration::from_secs(if is_waiting {
            1
        } else if self.stages.is_empty() {
            5
        } else {
            3
        })
    }

    /// The games opening, running or closing.
    pub fn open(&self) -> impl Iterator<Item = Played> {
        self.stages.keys().copied()
    }

    /// Takes in the games with a process `now`. Answers whether any changed.
    pub fn saw(&mut self, found: &HashSet<Played>, now: Instant) -> bool {
        let mut changed = false;
        self.stages.retain(|game, (stage, since)| {
            let stays = found.contains(game)
                || (*stage == Stage::Starting && now.duration_since(*since) < START_WAIT);
            changed |= !stays;
            stays
        });
        for &game in found {
            if matches!(self.stage(game), Stage::Idle | Stage::Starting) {
                self.set(game, Stage::Running, now);
                changed = true;
            }
        }
        changed
    }
}

impl AppState {
    pub fn stage_of(&self, game: Played) -> Stage {
        self.playing.stage(game)
    }

    /// When a game of the catalogue started, while it runs.
    pub fn playing_since(&self, game_id: i64) -> Option<DateTime<Utc>> {
        let is_running = matches!(
            self.stage_of(Played::Game(game_id)),
            Stage::Running | Stage::Closing
        );
        // The journal holds on to a game for a moment after it closes.
        let running = self.journal.running.get(&game_id).filter(|_| is_running)?;
        Some(running.started_at)
    }

    /// What starting a Steam app plays: the game of the catalogue that opens through it, if any.
    pub fn played_app(&self, app_id: i64) -> Played {
        (self.library.games.iter())
            .find(|game| {
                self.launch_path(game.id).is_none() && self.steam_app_of(game.id) == Some(app_id)
            })
            .map_or(Played::App(app_id), |game| Played::Game(game.id))
    }

    /// What starting a download plays.
    pub fn played_download(&self, item: &Download) -> Played {
        self.catalogued(item)
            .filter(|id| self.can_play(*id))
            .map_or(Played::Download(item.file), Played::Game)
    }

    fn name_of(&self, game: Played) -> Option<String> {
        Some(match game {
            Played::Game(id) => self.game(id)?.data.title.clone(),
            Played::App(app) => self.installed.get(&app)?.name.clone(),
            Played::Download(file) => self.downloads.get(file)?.game.clone(),
        })
    }
}

fn set(game: Played, stage: Stage, cx: &mut App) {
    AppState::global(cx).update(cx, |state, cx| {
        state.playing.set(game, stage, Instant::now());
        cx.notify();
    });
}

/// Says that a game is opening, until a process of it shows up. `false` when it is already on its
/// way, or closing, and must not be started on top of that.
pub fn opening(game: Played, cx: &mut App) -> bool {
    match AppState::get(cx).stage_of(game) {
        Stage::Starting | Stage::Closing => return false,
        Stage::Running => {}
        Stage::Idle => set(game, Stage::Starting, cx),
    }
    true
}

/// The game did not open after all.
pub fn failed(game: Played, cx: &mut App) {
    AppState::global(cx).update(cx, |state, cx| {
        if state.stage_of(game) == Stage::Starting {
            state.playing.stages.remove(&game);
            cx.notify();
        }
    });
}

/// What a click on the button does: starts the game, or stops it when it runs.
pub fn toggle(game: Played, window: &mut Window, cx: &mut App) {
    match AppState::get(cx).stage_of(game) {
        Stage::Idle => start(game, window, cx),
        Stage::Running => stop(game, window, cx),
        Stage::Starting | Stage::Closing => {}
    }
}

fn start(game: Played, window: &mut Window, cx: &mut App) {
    match game {
        Played::Game(id) => play(id, window, cx),
        Played::App(app) => {
            let Some(name) = AppState::get(cx).name_of(game) else {
                return;
            };
            if opening(game, cx) {
                cx.open_url(&launcher::play_url(app));
                toast::success(format!("Abrindo {name} na Steam"), window, cx);
            }
        }
        Played::Download(file) => downloads::play_download(file, window, cx),
    }
}

/// Asks the game to close, as the X of its window does, so that it saves or asks what it must. One
/// that does not is only ended by force if the user says so.
fn stop(game: Played, window: &mut Window, cx: &mut App) {
    let offer = move |name: String, window: &mut Window, cx: &mut App| {
        toast::offer_at_risk(
            format!("{name} ainda está aberto. Forçar perde o que não foi salvo."),
            "Forçar",
            move |window, cx| force(game, window, cx),
            window,
            cx,
        );
    };
    end(game, sessions::close, CLOSE_WAIT, offer, window, cx);
}

fn force(game: Played, window: &mut Window, cx: &mut App) {
    // It may have closed, or been stopped again, since it was offered.
    if AppState::get(cx).stage_of(game) != Stage::Running {
        return;
    }
    let give_up = |name: String, window: &mut Window, cx: &mut App| {
        let message = format!("Não foi possível fechar {name}. Feche pelo próprio jogo.");
        notify_error(message, window, cx);
    };
    end(game, sessions::kill, KILL_WAIT, give_up, window, cx);
}

/// Ends the processes of a game with `how`, and calls `still_open` if any is left after `wait`.
fn end(
    game: Played,
    how: fn(&sessions::Watch, Played),
    wait: Duration,
    still_open: impl FnOnce(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let state = AppState::get(cx);
    let watch = state.watched();
    let name = state.name_of(game).unwrap_or_default();
    set(game, Stage::Closing, cx);
    let asked = AppState::get(cx).playing.stages.get(&game).copied();
    let ended = runtime().spawn_blocking(move || how(&watch, game));
    window
        .spawn(cx, async move |cx| {
            ended.await.ok();
            cx.background_executor().timer(wait).await;
            cx.update(|window, cx| {
                // Closed, and maybe opened again, in the meantime.
                if AppState::get(cx).playing.stages.get(&game).copied() != asked {
                    return;
                }
                set(game, Stage::Running, cx);
                still_open(name, window, cx);
            })
            .ok();
        })
        .detach();
}

/// The line of a menu that does what the button does.
pub fn menu_item(game: Played, state: &AppState) -> PopupMenuItem {
    let stage = state.stage_of(game);
    PopupMenuItem::new(stage.label())
        .icon(stage.icon())
        .disabled(stage.is_waiting())
        .on_click(move |_, window, cx| toggle(game, window, cx))
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        time::{Duration, Instant},
    };

    use super::{Played, Playing, START_WAIT, Stage};

    const GAME: Played = Played::Game(1);

    #[test]
    fn a_button_follows_the_processes_of_its_game() {
        let (none, found) = (HashSet::new(), HashSet::from([GAME]));
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut playing = Playing::default();
        playing.set(GAME, Stage::Starting, start);
        assert!(!playing.saw(&none, after(5)));
        assert_eq!(playing.stage(GAME), Stage::Starting, "Steam takes a while");
        assert!(playing.saw(&found, after(6)));
        assert_eq!(playing.stage(GAME), Stage::Running);
        playing.set(GAME, Stage::Closing, after(60));
        assert!(!playing.saw(&found, after(61)));
        assert_eq!(playing.stage(GAME), Stage::Closing, "it may be saving");
        assert!(playing.saw(&none, after(62)));
        assert_eq!(playing.stage(GAME), Stage::Idle);
    }

    #[test]
    fn a_game_that_never_opens_can_be_tried_again() {
        let start = Instant::now();
        let mut playing = Playing::default();
        playing.set(GAME, Stage::Starting, start);
        assert!(playing.saw(&HashSet::new(), start + START_WAIT));
        assert_eq!(playing.stage(GAME), Stage::Idle);
    }

    #[test]
    fn a_game_opened_elsewhere_runs_too() {
        let mut playing = Playing::default();
        assert!(playing.saw(&HashSet::from([GAME]), Instant::now()));
        assert_eq!(playing.stage(GAME), Stage::Running);
    }
}
