//! How long the games of the catalogue run on this computer.
//!
//! Every few seconds the processes of the computer are compared with what each game runs from: the
//! folder Steam installed it in, the program the user chose for it, and the processes Uroboros
//! started, with those they start in turn. A game with a process running is being played; once
//! none is left, the session goes to the server. A game started outside Uroboros, from Steam itself
//! or from a shortcut, is measured the same way, since only its processes count.
//!
//! What is running and what the server has not taken yet is kept in a file, so that closing the
//! app or losing the connection loses no session.

use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::{Component, Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use uroboros_shared::PlaySessionInput;

use crate::{config, launcher, shortcut};

/// How often the processes are read.
pub const POLL: Duration = Duration::from_secs(10);
/// Shorter runs are a launcher opening and closing, or a crash, not play.
const MIN_MINUTES: i64 = 1;
/// A longer silence means the computer slept or the app was closed: what ran ended before it.
const GAP: chrono::TimeDelta = chrono::TimeDelta::minutes(2);
const FILE: &str = "sessions.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub started_at: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
}

/// What outlives the app.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    /// By game id.
    pub running: BTreeMap<i64, Running>,
    /// Ended, and not taken by the server yet.
    pub unsent: Vec<PlaySessionInput>,
}

impl Journal {
    /// A missing or damaged file is an empty journal: at worst, a session is lost.
    pub fn load() -> Self {
        config::data_dir()
            .and_then(|dir| fs::read_to_string(dir.join(FILE)).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Blocks: run it off the main thread.
    pub fn save(&self) -> Result<()> {
        let dir = config::data_dir().ok_or_else(|| anyhow::anyhow!("no folder for the app"))?;
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(FILE), serde_json::to_string(self)?)?;
        Ok(())
    }

    /// Takes in the games running `now`. Answers those that started.
    pub fn saw(&mut self, found: &HashSet<i64>, now: DateTime<Utc>) -> Vec<i64> {
        let mut ended = Vec::new();
        self.running.retain(|&game_id, running| {
            if found.contains(&game_id) && now - running.last_seen <= GAP {
                running.last_seen = now;
                return true;
            }
            // Gone, or not seen for a while: it ended when it was last seen.
            ended.push(PlaySessionInput {
                game_id,
                started_at: running.started_at,
                ended_at: running.last_seen,
            });
            false
        });
        self.unsent
            .extend(ended.into_iter().filter(|s| s.minutes() >= MIN_MINUTES));
        let mut started: Vec<i64> = (found.iter().copied())
            .filter(|id| !self.running.contains_key(id))
            .collect();
        started.sort_unstable();
        for &game_id in &started {
            let running = Running {
                started_at: now,
                last_seen: now,
            };
            self.running.insert(game_id, running);
        }
        started
    }
}

/// What the processes of each game run from.
#[derive(Debug, Clone, Default)]
pub struct Watch {
    /// Any process in one of these folders.
    pub dirs: Vec<(i64, PathBuf)>,
    /// These programs, wherever they are, for a folder other programs share.
    pub programs: Vec<(i64, PathBuf)>,
    /// Processes Uroboros started, and those they started.
    pub pids: Vec<(i64, u32)>,
    /// Shortcuts the user chose, watched as the programs they open.
    pub shortcuts: Vec<(i64, PathBuf)>,
}

impl Watch {
    /// Watches a program the user chose, and its folder when the folder is the game's own.
    pub fn program(&mut self, game_id: i64, program: &Path) {
        if let Some(dir) = program.parent().filter(|dir| is_own_folder(dir)) {
            self.dirs.push((game_id, dir.to_path_buf()));
        }
        self.programs.push((game_id, program.to_path_buf()));
    }
}

/// What [`running`] found.
pub struct Found {
    pub games: HashSet<i64>,
    /// The processes of [`Watch::pids`] still alive, with the children they started meanwhile.
    pub pids: Vec<(i64, u32)>,
}

/// Reads the processes of the computer. Blocks: run it off the main thread.
pub fn running(watch: &Watch) -> Found {
    let mut watch = watch.clone();
    for (game, link) in std::mem::take(&mut watch.shortcuts) {
        if let Some(program) = target(&link).filter(|program| launcher::is_program(program)) {
            watch.program(game, &program);
        }
    }
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        ProcessRefreshKind::new().with_exe(UpdateKind::Always),
    );
    let processes: Vec<Process> = system
        .processes()
        .iter()
        .map(|(pid, process)| Process {
            pid: pid.as_u32(),
            parent: process.parent().map(|parent| parent.as_u32()),
            exe: process.exe().map(plain),
        })
        .collect();
    find(&watch, &processes)
}

/// What a shortcut opens, read once per run: it rarely changes, and reading it takes COM.
fn target(link: &Path) -> Option<PathBuf> {
    static TARGETS: Mutex<BTreeMap<PathBuf, Option<PathBuf>>> = Mutex::new(BTreeMap::new());
    let mut targets = TARGETS.lock().ok()?;
    targets
        .entry(link.to_path_buf())
        .or_insert_with(|| shortcut::target(link))
        .clone()
}

struct Process {
    pid: u32,
    parent: Option<u32>,
    /// As [`plain`] writes it.
    exe: Option<String>,
}

fn find(watch: &Watch, processes: &[Process]) -> Found {
    let dirs: Vec<(i64, String)> = (watch.dirs.iter())
        .map(|(game, dir)| (*game, folder_key(dir)))
        .collect();
    let programs: Vec<(i64, String)> = (watch.programs.iter())
        .map(|(game, program)| (*game, plain(program)))
        .collect();
    let mut games = HashSet::new();
    // A launcher that started the game and quit is still known by its id, so its children are
    // found as long as they run.
    let mut pids: Vec<(i64, u32)> = Vec::new();
    for process in processes {
        let started = (watch.pids.iter())
            .find(|(_, pid)| *pid == process.pid || Some(*pid) == process.parent)
            .map(|(game, _)| *game);
        if let Some(game) = started {
            games.insert(game);
            pids.push((game, process.pid));
        }
        let Some(exe) = &process.exe else {
            continue;
        };
        let in_dir = dirs.iter().filter(|(_, dir)| exe.starts_with(dir.as_str()));
        let same = programs.iter().filter(|(_, program)| exe == program);
        games.extend(in_dir.chain(same).map(|(game, _)| *game));
    }
    Found { games, pids }
}

/// Lower case with backslashes, as Windows compares paths.
fn plain(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// With a final backslash, so that "Foo" does not take in "Foo 2".
fn folder_key(dir: &Path) -> String {
    let mut key = plain(dir);
    if !key.ends_with('\\') {
        key.push('\\');
    }
    key
}

/// A folder of a game rather than one many programs share: two levels deep at least, as in
/// `C:\Games\Hades` or `C:\Program Files\Hades`, and out of the user's own folder, where
/// `AppData` holds other programs.
fn is_own_folder(dir: &Path) -> bool {
    let depth = dir
        .components()
        .filter(|part| matches!(part, Component::Normal(_)))
        .count();
    let in_profile = env::var_os("USERPROFILE")
        .is_some_and(|home| plain(dir).starts_with(&folder_key(Path::new(&home))));
    depth >= 2 && !in_profile
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, path::Path};

    use chrono::{DateTime, TimeDelta, Utc};

    use super::{Journal, Process, Watch, find, is_own_folder, plain};

    fn at(minute: i64) -> DateTime<Utc> {
        "2026-12-13T20:00:00Z".parse::<DateTime<Utc>>().unwrap() + TimeDelta::minutes(minute)
    }

    fn games(ids: &[i64]) -> HashSet<i64> {
        ids.iter().copied().collect()
    }

    #[test]
    fn a_session_runs_from_the_first_look_to_the_last() {
        let mut journal = Journal::default();
        assert_eq!(journal.saw(&games(&[1]), at(0)), [1]);
        assert!(journal.saw(&games(&[1]), at(1)).is_empty());
        journal.saw(&games(&[1]), at(2));
        journal.saw(&games(&[]), at(3));
        assert!(journal.running.is_empty());
        assert_eq!(journal.unsent.len(), 1);
        assert_eq!(
            (journal.unsent[0].game_id, journal.unsent[0].minutes()),
            (1, 2)
        );
    }

    #[test]
    fn a_launcher_opening_and_closing_is_no_session() {
        let mut journal = Journal::default();
        journal.saw(&games(&[1]), at(0));
        journal.saw(&games(&[]), at(0) + TimeDelta::seconds(20));
        assert!(journal.unsent.is_empty());
    }

    #[test]
    fn sleep_ends_the_session_where_it_was_last_seen() {
        let mut journal = Journal::default();
        for minute in 0..=30 {
            journal.saw(&games(&[1]), at(minute));
        }
        // The computer slept for an hour with the game open.
        assert_eq!(journal.saw(&games(&[1]), at(90)), [1]);
        assert_eq!(journal.unsent[0].minutes(), 30);
        assert_eq!(journal.running[&1].started_at, at(90));
    }

    #[test]
    fn finds_games_by_folder_program_and_process() {
        let watch = Watch {
            dirs: vec![(1, r"D:\SteamLibrary\steamapps\common\Hades".into())],
            programs: vec![(2, r"C:\Jogos\Max Payne\MaxPayne.exe".into())],
            pids: vec![(3, 400)],
            shortcuts: vec![],
        };
        let process = |pid, parent, exe: &str| Process {
            pid,
            parent,
            exe: Some(plain(Path::new(exe))),
        };
        let found = find(
            &watch,
            &[
                process(
                    1,
                    None,
                    r"d:\steamlibrary\steamapps\common\hades\x64\Hades.exe",
                ),
                process(
                    2,
                    None,
                    r"D:\SteamLibrary\steamapps\common\Hades 2\Hades2.exe",
                ),
                process(3, None, r"C:\Jogos\Max Payne\MaxPayne.EXE"),
                // The emulator Uroboros started quit, leaving the game it opened.
                process(500, Some(400), r"C:\Emuladores\pcsx2\pcsx2-qt.exe"),
            ],
        );
        assert_eq!(found.games, games(&[1, 2, 3]));
        assert_eq!(found.pids, [(3, 500)]);
    }

    #[test]
    fn a_shared_folder_is_not_the_game() {
        assert!(is_own_folder(Path::new(r"C:\Program Files\Hades")));
        assert!(is_own_folder(Path::new(r"D:\Jogos\Max Payne")));
        assert!(!is_own_folder(Path::new(r"D:\Jogos")));
        assert!(!is_own_folder(Path::new(r"C:\")));
    }
}
