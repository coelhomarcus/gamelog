//! The queue of downloads from JAST Store.
//!
//! One file at a time, like Steam: two would only share the same connection. The server gives the
//! address of each file, signed by the store, and the bytes come straight from the store to this
//! computer. What is queued is kept in a file, so closing the app only interrupts it.

use std::{
    collections::VecDeque,
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use chrono::{DateTime, Utc};
use gpui_kit::{App, Context, Window};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use uroboros_shared::{AccountList, Platform, PlatformGame, StoreFile, StoreFileId, StoreFileKind};

use crate::{
    api::{Api, runtime},
    config::{self, Config},
    launcher::{self, Run},
    playing::{self, Played},
    shortcut,
    state::{AppState, Phase, in_main_window, notify_error, play},
    toast,
};

pub mod disk;
mod install;
mod transfer;
mod unpack;

use self::{
    transfer::{Ended, Partial, Progress, Stop, part_path},
    unpack::UnpackError,
};
pub use unpack::Outcome;

const FILE: &str = "downloads.json";
const TICK: Duration = Duration::from_secs(1);
/// Seconds the graph of the page shows.
pub const HISTORY: usize = 60;
/// Seconds the speed is averaged over, so that it can be read.
const SMOOTHING: usize = 4;

/// Where one file stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Queued,
    Downloading,
    /// The file is here and its archive is being opened.
    Unpacking,
    /// By the user, so it waits for them.
    Paused,
    Failed(String),
    Done {
        at: DateTime<Utc>,
        outcome: Outcome,
        /// What "Abrir pasta" opens.
        folder: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Download {
    pub file: StoreFileId,
    pub kind: StoreFileKind,
    /// What the store calls the file.
    pub label: String,
    pub version: Option<String>,
    /// The game in the account it was bought with.
    pub store_id: String,
    pub game: String,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub image_explicit: bool,
    /// The folder of the game. Kept, so that changing the setting does not lose what is here.
    pub dir: PathBuf,
    pub stage: Stage,
    /// Bytes already here.
    #[serde(default)]
    pub received: u64,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    partial: Partial,
    /// The whole file, when only opening it is missing.
    #[serde(default)]
    archive: Option<PathBuf>,
    /// The program found was given to the game of the catalogue, or the game already had one. Only
    /// done once: what the user changes after that is theirs.
    #[serde(default)]
    adopted: bool,
}

impl Download {
    pub fn new(game: &PlatformGame, file: &StoreFile, config: &Config) -> Self {
        Self {
            file: file.id,
            kind: file.kind,
            label: file.label.clone(),
            version: file.version.clone(),
            store_id: game.external_id.clone(),
            game: game.name.clone(),
            image_url: game.image_url.clone(),
            image_explicit: game.image_explicit,
            dir: folder_of(game, config),
            stage: Stage::Queued,
            received: 0,
            size: None,
            partial: Partial::default(),
            archive: None,
            adopted: false,
        }
    }

    /// Still has something to do, now or when the user says so.
    pub fn is_pending(&self) -> bool {
        !matches!(self.stage, Stage::Done { .. })
    }

    /// Asking the store for the file: nothing of it came yet.
    pub fn is_connecting(&self) -> bool {
        self.stage == Stage::Downloading && self.received == 0
    }

    /// From 0 to 1, once the size is known.
    pub fn share(&self) -> Option<f32> {
        let size = self.size.filter(|size| *size > 0)?;
        Some((self.received as f64 / size as f64).min(1.) as f32)
    }

    /// Deletes what a cancelled download left. Blocks.
    fn clean_up(&self) {
        if let Some(name) = &self.partial.file_name {
            fs::remove_file(part_path(&self.dir, name)).ok();
        }
        if let Some(archive) = &self.archive {
            fs::remove_file(archive).ok();
        }
        // Only goes when nothing else is in it.
        fs::remove_dir(&self.dir).ok();
    }
}

/// Where downloads go unless the user chooses another place.
pub fn root(config: &Config) -> PathBuf {
    config.downloads_dir.clone().unwrap_or_else(|| {
        env::var_os("USERPROFILE")
            .map_or_else(|| PathBuf::from(r"C:\"), PathBuf::from)
            .join("Games")
    })
}

/// Where the DLC and patches go unless the user chooses another place.
pub fn additions_root(config: &Config) -> PathBuf {
    (config.additions_dir.clone()).unwrap_or_else(|| root(config).join("DLC"))
}

/// The folder a download of `game` goes to, apart for what is added to another game.
pub fn folder_of(game: &PlatformGame, config: &Config) -> PathBuf {
    let root = match game.is_addition {
        true => additions_root(config),
        false => root(config),
    };
    root.join(shortcut::file_name(&game.name))
}

/// An archive is opened into a folder with its name, beside it.
fn unpacked(archive: &Path) -> PathBuf {
    archive.with_extension("")
}

/// How fast the bytes arrive, second by second.
#[derive(Debug, Default)]
pub struct Meter {
    /// Bytes per second, the latest last.
    pub history: VecDeque<u64>,
    pub peak: u64,
    last: u64,
}

impl Meter {
    /// Counts from here on: what is already on disk did not arrive now.
    fn restart(&mut self, done: u64) {
        self.last = done;
    }

    fn sample(&mut self, done: u64, elapsed: Duration) {
        let bytes = done.saturating_sub(std::mem::replace(&mut self.last, done));
        let speed = (bytes as f64 / elapsed.as_secs_f64().max(0.001)) as u64;
        self.history.push_back(speed);
        if self.history.len() > HISTORY {
            self.history.pop_front();
        }
        self.peak = self.peak.max(speed);
    }

    pub fn speed(&self) -> u64 {
        let count = self.history.len().min(SMOOTHING);
        if count == 0 {
            return 0;
        }
        self.history.iter().rev().take(count).sum::<u64>() / count as u64
    }
}

struct Active {
    file: StoreFileId,
    stop: watch::Sender<bool>,
    progress: Arc<Progress>,
    /// Set when the user gave up on it: what it left goes once its task lets go of the files.
    cancelled: Option<Download>,
}

#[derive(Default)]
pub struct Downloads {
    /// In the order they are downloaded, with those already done among them.
    pub items: Vec<Download>,
    pub meter: Meter,
    active: Option<Active>,
    /// The download whose installer is open. Only one can run at a time.
    installing: Option<StoreFileId>,
    /// Grows with each save, so that a late one does not write over a newer one.
    saves: u64,
}

/// Older queues can mix store files with entries that the app no longer supports.
/// Read each independently so one obsolete entry cannot hide the rest of the queue.
fn read_queue(text: &str) -> Vec<Download> {
    serde_json::from_str::<Vec<serde_json::Value>>(text)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .map(interrupted)
        .collect()
}

impl Downloads {
    /// A missing or damaged file is an empty queue. What was interrupted goes on by itself.
    pub fn load() -> Self {
        let items = config::data_dir()
            .and_then(|dir| fs::read_to_string(dir.join(FILE)).ok())
            .map(|text| read_queue(&text))
            .unwrap_or_default();
        Self {
            items,
            ..Self::default()
        }
    }

    pub fn get(&self, file: StoreFileId) -> Option<&Download> {
        self.items.iter().find(|item| item.file == file)
    }

    fn get_mut(&mut self, file: StoreFileId) -> Option<&mut Download> {
        self.items.iter_mut().find(|item| item.file == file)
    }

    /// The file being downloaded or opened now.
    pub fn current(&self) -> Option<&Download> {
        let active = self.active.as_ref()?;
        self.get(active.file)
            .filter(|item| matches!(item.stage, Stage::Downloading | Stage::Unpacking))
    }

    pub fn waiting(&self) -> impl Iterator<Item = &Download> {
        self.items
            .iter()
            .filter(|item| matches!(item.stage, Stage::Queued | Stage::Paused | Stage::Failed(_)))
    }

    /// The latest first.
    pub fn done(&self) -> Vec<&Download> {
        let when = |item: &Download| match &item.stage {
            Stage::Done { at, .. } => Some(*at),
            _ => None,
        };
        let mut done: Vec<_> = self
            .items
            .iter()
            .filter(|item| when(item).is_some())
            .collect();
        done.sort_by_key(|item| std::cmp::Reverse(when(item)));
        done
    }

    /// The game itself, of those of one account game: what is still coming before what came.
    pub fn game_of(&self, store_id: &str) -> Option<&Download> {
        self.items
            .iter()
            .filter(|item| item.store_id == store_id && item.kind == StoreFileKind::Game)
            .max_by_key(|item| item.is_pending())
    }

    /// Any file of one account game, what is still coming before what came: a DLC has no file
    /// that is the game.
    pub fn any_of(&self, store_id: &str) -> Option<&Download> {
        (self.items.iter())
            .filter(|item| item.store_id == store_id)
            .max_by_key(|item| item.is_pending())
    }

    /// The seconds left at the current speed.
    pub fn seconds_left(&self) -> Option<u64> {
        let item = self
            .current()
            .filter(|item| item.stage == Stage::Downloading)?;
        let left = item.size?.saturating_sub(item.received);
        left.checked_div(self.meter.speed())
    }

    /// The games that came, with the program that starts each.
    pub fn programs(&self) -> impl Iterator<Item = (&Download, &PathBuf)> {
        self.items.iter().filter_map(|item| match &item.stage {
            Stage::Done {
                outcome: Outcome::Program(program),
                ..
            } if item.kind == StoreFileKind::Game => Some((item, program)),
            _ => None,
        })
    }

    /// The folder of the game `path` is in, if it came from here.
    pub fn folder_with(&self, path: &Path) -> Option<&PathBuf> {
        self.items
            .iter()
            .map(|item| &item.dir)
            .find(|dir| path.starts_with(dir))
    }

    /// Queues a file, or queues it again when it was done, failed or paused.
    fn add(&mut self, download: Download) {
        match self
            .items
            .iter()
            .position(|item| item.file == download.file)
        {
            Some(index) if self.items[index].is_pending() => self.resume(download.file),
            Some(index) => {
                self.items.remove(index);
                self.items.push(download);
            }
            None => self.items.push(download),
        }
    }

    fn pause(&mut self, file: StoreFileId) {
        self.set_aside(file, Stage::Paused);
    }

    fn resume(&mut self, file: StoreFileId) {
        if let Some(item) = self.get_mut(file)
            && matches!(item.stage, Stage::Paused | Stage::Failed(_))
        {
            item.stage = Stage::Queued;
        }
    }

    /// Before all the others, even the one being downloaded, which waits for its turn again.
    fn prioritize(&mut self, file: StoreFileId) {
        self.resume(file);
        let Some(index) = self.items.iter().position(|item| item.file == file) else {
            return;
        };
        if self.items[index].stage != Stage::Queued {
            return;
        }
        let item = self.items.remove(index);
        self.items.insert(0, item);
        if let Some(current) = self.current().map(|item| item.file) {
            self.set_aside(current, Stage::Queued);
        }
    }

    /// Opening an archive is quick and cannot be taken up in the middle, so it always ends.
    fn set_aside(&mut self, file: StoreFileId, stage: Stage) {
        let Some(item) = self.get_mut(file) else {
            return;
        };
        if !matches!(item.stage, Stage::Queued | Stage::Downloading) {
            return;
        }
        item.stage = stage;
        if let Some(active) = self.active.as_ref().filter(|active| active.file == file) {
            active.stop.send(true).ok();
        }
    }

    /// Takes a file out of the list. Answers it when what it left can be deleted now; if its task
    /// is still writing, that waits for [`Self::end`]. The files of a finished one stay.
    fn remove(&mut self, file: StoreFileId) -> Option<Download> {
        let index = self.items.iter().position(|item| item.file == file)?;
        let item = self.items.remove(index);
        if !item.is_pending() {
            return None;
        }
        match self.active.as_mut().filter(|active| active.file == file) {
            Some(active) => {
                active.stop.send(true).ok();
                active.cancelled = Some(item);
                None
            }
            None => Some(item),
        }
    }

    /// Takes the next file of the queue, when nothing is being downloaded.
    fn begin(&mut self) -> Option<(Download, Arc<Progress>, Stop)> {
        if self.active.is_some() {
            return None;
        }
        let item = self
            .items
            .iter_mut()
            .find(|item| item.stage == Stage::Queued)?;
        item.stage = Stage::Downloading;
        let item = item.clone();
        let progress = Arc::new(Progress::new(item.received, item.size));
        let (stop, stopped) = watch::channel(false);
        self.meter.restart(item.received);
        self.active = Some(Active {
            file: item.file,
            stop,
            progress: progress.clone(),
            cancelled: None,
        });
        Some((item, progress, stopped))
    }

    /// What the task learned about its file.
    fn learn(&mut self, file: StoreFileId, news: News) {
        // One the user gave up on still has to know its files, to delete them.
        let cancelled = self
            .active
            .as_mut()
            .and_then(|active| active.cancelled.as_mut())
            .filter(|item| item.file == file);
        let item = match cancelled {
            Some(item) => item,
            None => match self.items.iter_mut().find(|item| item.file == file) {
                Some(item) => item,
                None => return,
            },
        };
        match news {
            News::Partial(partial) => item.partial = partial,
            News::Arrived(archive) => {
                item.archive = Some(archive);
                // Paused in the very last moment, it ends all the same.
                if item.stage == Stage::Downloading {
                    item.stage = Stage::Unpacking;
                }
            }
        }
    }

    /// Reads how far the current file is.
    fn tick(&mut self, elapsed: Duration) {
        let Some(active) = &self.active else { return };
        let (file, done, total) = (active.file, active.progress.done(), active.progress.total());
        let Some(item) = self.items.iter_mut().find(|item| item.file == file) else {
            return;
        };
        item.received = done;
        item.size = total;
        if item.stage == Stage::Downloading {
            self.meter.sample(done, elapsed);
        }
    }

    /// The task let go of its files. Answers a cancelled download, to delete what it left.
    fn end(&mut self, result: Result<Finished, String>) -> Option<Download> {
        let active = self.active.take()?;
        if active.cancelled.is_some() {
            return active.cancelled;
        }
        let (done, total) = (active.progress.done(), active.progress.total());
        let item = self.get_mut(active.file)?;
        // What an archive took to open says nothing about the download.
        if item.archive.is_none() {
            item.received = done;
            item.size = total.or(item.size);
        }
        match result {
            Ok(Finished::Stopped) => {
                // Whoever stopped it already said what comes next.
                if matches!(item.stage, Stage::Downloading | Stage::Unpacking) {
                    item.stage = Stage::Queued;
                }
            }
            Ok(Finished::Done {
                outcome,
                folder,
                size,
            }) => {
                item.received = size;
                item.size = Some(size);
                item.archive = None;
                item.partial = Partial::default();
                item.stage = Stage::Done {
                    at: Utc::now(),
                    outcome,
                    folder,
                };
            }
            Err(message) => item.stage = Stage::Failed(message),
        }
        None
    }

    /// Programs found that no game of the catalogue was told about, with the id of the account
    /// game they belong to.
    fn unclaimed(&mut self) -> impl Iterator<Item = (&String, &PathBuf, &mut bool)> {
        self.items.iter_mut().filter_map(|item| {
            let Stage::Done {
                outcome: Outcome::Program(program),
                ..
            } = &item.stage
            else {
                return None;
            };
            (item.kind == StoreFileKind::Game && !item.adopted).then_some((
                &item.store_id,
                program,
                &mut item.adopted,
            ))
        })
    }

    pub fn is_installing(&self, file: StoreFileId) -> bool {
        self.installing == Some(file)
    }

    /// An installer closed and left `outcome` in `folder`: that is now what came.
    fn installed(&mut self, file: StoreFileId, outcome: Outcome, folder: PathBuf) {
        if let Some(item) = self.get_mut(file) {
            item.stage = Stage::Done {
                at: Utc::now(),
                outcome,
                folder,
            };
            // The program found is the game's, which may not know it yet.
            item.adopted = false;
        }
    }

    /// Writes the queue, out of the main thread.
    fn save(&mut self) {
        self.saves += 1;
        let (number, items) = (self.saves, self.items.clone());
        runtime().spawn_blocking(move || {
            if let Err(error) = write(number, &items) {
                eprintln!("cannot keep the downloads: {error:#}");
            }
        });
    }
}

fn write(number: u64, items: &[Download]) -> Result<()> {
    static LATEST: Mutex<u64> = Mutex::new(0);
    let mut latest = LATEST
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if *latest > number {
        return Ok(());
    }
    *latest = number;
    let dir = config::data_dir().context("no folder for the app")?;
    fs::create_dir_all(&dir)?;
    // Renamed into place, so that a crash in the middle does not lose the queue.
    let fresh = dir.join(format!("{FILE}.new"));
    fs::write(&fresh, serde_json::to_string(items)?)?;
    fs::rename(fresh, dir.join(FILE))?;
    Ok(())
}

/// A download as it is found when the app opens: what was running waits for its turn, and what is
/// on disk says how far it got.
fn interrupted(mut item: Download) -> Download {
    if matches!(item.stage, Stage::Downloading | Stage::Unpacking) {
        item.stage = Stage::Queued;
    }
    if item.is_pending()
        && let Some(name) = &item.partial.file_name
        && let Ok(found) = fs::metadata(part_path(&item.dir, name))
    {
        item.received = found.len();
    }
    item
}

/// What the task tells while it works.
enum News {
    Partial(Partial),
    /// The whole file is here.
    Arrived(PathBuf),
}

enum Finished {
    Stopped,
    Done {
        outcome: Outcome,
        folder: PathBuf,
        size: u64,
    },
}

/// Downloads a file and opens it. Errors are messages for the user.
async fn work(
    api: Api,
    item: Download,
    keep_archive: bool,
    progress: Arc<Progress>,
    stop: Stop,
    news: mpsc::UnboundedSender<News>,
) -> Result<Finished, String> {
    let here = item.archive.clone().filter(|archive| archive.is_file());
    let path = match here {
        Some(path) => path,
        None => {
            let link = || async { Ok(api.store_link(item.file).await?.url) };
            let known = |partial: &Partial| {
                news.send(News::Partial(partial.clone())).ok();
            };
            let ended = transfer::run(
                &item.dir,
                item.partial.clone(),
                link,
                &progress,
                stop.clone(),
                known,
            );
            match ended.await.map_err(|error| error.to_string())? {
                Ended::Stopped => return Ok(Finished::Stopped),
                Ended::Complete(path) => path,
            }
        }
    };
    news.send(News::Arrived(path.clone())).ok();
    runtime()
        .spawn_blocking(move || settle(&path, keep_archive, &progress, &stop))
        .await
        .map_err(|error| error.to_string())?
}

/// Opens an archive and looks for what starts the game. Blocks.
fn settle(
    path: &Path,
    keep_archive: bool,
    progress: &Progress,
    stop: &Stop,
) -> Result<Finished, String> {
    let size = fs::metadata(path).map_or(0, |found| found.len());
    let beside = path.parent().unwrap_or(path).to_path_buf();
    if !unpack::is_archive(path) {
        return Ok(Finished::Done {
            outcome: unpack::outcome_of_file(path),
            folder: beside,
            size,
        });
    }
    let into = unpacked(path);
    match unpack::extract(path, &into, progress, stop) {
        Ok(()) => {
            if !keep_archive {
                fs::remove_file(path).ok();
            }
            Ok(Finished::Done {
                outcome: unpack::outcome_of_folder(&into),
                folder: into,
                size,
            })
        }
        Err(UnpackError::Stopped) => Ok(Finished::Stopped),
        Err(UnpackError::Unsupported) => {
            fs::remove_dir(&into).ok();
            Ok(Finished::Done {
                outcome: Outcome::Archive(path.to_path_buf()),
                folder: beside,
                size,
            })
        }
        Err(error) => {
            if matches!(error, UnpackError::Damaged(_)) {
                // Trying again has to bring it again.
                fs::remove_file(path).ok();
            }
            Err(error.to_string())
        }
    }
}

impl AppState {
    /// The game of JAST Store a catalogue game is linked to. Its DLCs and patches are not it.
    pub fn jast_game_of(&self, game_id: i64) -> Option<&PlatformGame> {
        self.platform_games_of(game_id)
            .find(|game| can_download(game) && !game.is_addition)
    }

    /// What JAST Store sells apart for a catalogue game, such as a DLC of a game of Steam.
    pub fn additions_of(&self, game_id: i64) -> Vec<PlatformGame> {
        self.platform_games_of(game_id)
            .filter(|game| can_download(game) && game.is_addition && !game.hidden)
            .cloned()
            .collect()
    }

    /// The catalogue game a download belongs to.
    pub fn catalogued(&self, item: &Download) -> Option<i64> {
        let linked = self.store_game(item).and_then(|game| game.game_id);
        linked.or_else(|| {
            // Added to the library from its program, the game opens with it.
            let Stage::Done {
                outcome: Outcome::Program(program),
                ..
            } = &item.stage
            else {
                return None;
            };
            (self.config.launches.iter())
                .find(|(_, launch)| launch.path.as_ref() == Some(program))
                .map(|(id, _)| *id)
        })
    }

    /// The account game a download belongs to.
    pub fn store_game(&self, item: &Download) -> Option<&PlatformGame> {
        self.library
            .platform_games
            .iter()
            .find(|game| game.platform == Platform::Jast && game.external_id == item.store_id)
    }

    fn downloads_changed(&mut self, cx: &mut Context<Self>) {
        self.adopt_programs();
        self.start_next(cx);
        self.downloads.save();
        cx.notify();
    }

    /// Tells each game of the catalogue the program that came for it, unless the user already
    /// chose how it opens.
    fn adopt_programs(&mut self) {
        let games = &self.library.platform_games;
        let launches = &mut self.config.launches;
        let mut changed = false;
        for (store_id, program, adopted) in self.downloads.unclaimed() {
            let Some(game_id) = games
                .iter()
                .find(|game| game.platform == Platform::Jast && game.external_id == *store_id)
                // The program of a DLC, often what installs it, would open in place of the game.
                .filter(|game| !game.is_addition)
                .and_then(|game| game.game_id)
            else {
                continue;
            };
            *adopted = true;
            let launch = launches.entry(game_id).or_default();
            if launch.path.is_none() {
                launch.path = Some(program.clone());
                changed = true;
            }
        }
        if changed {
            self.revision += 1;
            if let Err(error) = self.config.save() {
                eprintln!("cannot save how a game opens: {error:#}");
            }
        }
    }

    /// Looks at the queue again after the library changed: a game downloaded before may have just
    /// entered the catalogue, and the queue waits for the server to answer.
    pub fn review_downloads(&mut self, cx: &mut Context<Self>) {
        if !self.downloads.items.is_empty() {
            self.downloads_changed(cx);
        }
    }

    fn start_next(&mut self, cx: &mut Context<Self>) {
        // Without the server there is no address to download from.
        if self.phase != Phase::Ready {
            return;
        }
        let Some(api) = self.api() else { return };
        let Some((item, progress, stop)) = self.downloads.begin() else {
            return;
        };
        let file = item.file;
        let (sender, mut news) = mpsc::unbounded_channel();
        let keep_archive = self.config.keep_archives;
        let task = runtime().spawn(work(api, item, keep_archive, progress, stop, sender));
        cx.spawn(async move |this, cx| {
            // Ends when the task does, which drops the other side.
            while let Some(news) = news.recv().await {
                this.update(cx, |this, cx| {
                    this.downloads.learn(file, news);
                    this.downloads.save();
                    cx.notify();
                })
                .ok();
            }
            let result = task.await.unwrap_or_else(|error| Err(error.to_string()));
            this.update(cx, |this, cx| this.download_ended(file, result, cx))
                .ok();
        })
        .detach();
        self.watch_download(file, cx);
    }

    /// Redraws the progress once a second for as long as a file takes.
    fn watch_download(&mut self, file: StoreFileId, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor().timer(TICK).await;
                let going = this.update(cx, |this, cx| {
                    let going = (this.downloads.active.as_ref()).is_some_and(|a| a.file == file);
                    if going {
                        this.downloads.tick(last.elapsed());
                        last = Instant::now();
                        cx.notify();
                    }
                    going
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn download_ended(
        &mut self,
        file: StoreFileId,
        result: Result<Finished, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(cancelled) = self.downloads.end(result) {
            runtime().spawn_blocking(move || cancelled.clean_up());
        }
        // Before the next one starts: it may be this very file, resumed meanwhile.
        let ended = self.downloads.get(file).cloned();
        self.downloads_changed(cx);
        // Not while this state is being updated: the toast reads it.
        if let Some(item) = ended {
            cx.defer(move |cx| in_main_window(cx, |window, cx| announce(&item, window, cx)));
        }
    }
}

fn announce(item: &Download, window: &mut Window, cx: &mut App) {
    match &item.stage {
        Stage::Done {
            outcome: Outcome::Program(_),
            ..
        } if item.kind == StoreFileKind::Game => {
            let file = item.file;
            toast::offer(
                format!("{} está pronto para jogar", item.game),
                "Jogar",
                move |window, cx| play_download(file, window, cx),
                window,
                cx,
            );
        }
        Stage::Done { .. } => {
            toast::success(format!("Download de {} concluído", item.game), window, cx);
        }
        Stage::Failed(message) => {
            let message = format!("O download de {} parou. {message}", item.game);
            notify_error(message, window, cx);
        }
        _ => {}
    }
}

/// A game of the account whose files the store gives.
pub fn can_download(game: &PlatformGame) -> bool {
    game.platform == Platform::Jast && game.list != AccountList::Wishlist
}

fn change(cx: &mut App, change: impl FnOnce(&mut Downloads)) {
    AppState::global(cx).update(cx, |state, cx| {
        change(&mut state.downloads);
        state.downloads_changed(cx);
    });
}

/// Queues the files the user chose of a game.
pub fn enqueue(downloads: Vec<Download>, cx: &mut App) {
    change(cx, |queue| {
        for download in downloads {
            queue.add(download);
        }
    });
}

pub fn pause(file: StoreFileId, cx: &mut App) {
    change(cx, |queue| queue.pause(file));
}

/// Goes on with a paused download, or tries a failed one again.
pub fn resume(file: StoreFileId, cx: &mut App) {
    change(cx, |queue| queue.resume(file));
}

pub fn prioritize(file: StoreFileId, cx: &mut App) {
    change(cx, |queue| queue.prioritize(file));
}

/// Cancels a download and deletes what came of it, or takes a finished one off the list.
pub fn remove(file: StoreFileId, cx: &mut App) {
    change(cx, |queue| {
        if let Some(cancelled) = queue.remove(file) {
            runtime().spawn_blocking(move || cancelled.clean_up());
        }
    });
}

/// Opens the installer a download brought and, once it closes, looks for where the game went.
pub fn install(file: StoreFileId, window: &mut Window, cx: &mut App) {
    let state = AppState::get(cx);
    let Some(item) = state.downloads.get(file) else {
        return;
    };
    let Stage::Done {
        outcome: Outcome::Installer(installer),
        ..
    } = &item.stage
    else {
        return;
    };
    if state.downloads.installing.is_some() {
        let message = "Outro instalador está aberto. Termine aquele antes de começar este.";
        return notify_error(message, window, cx);
    }
    let (installer, game, apart) = (installer.clone(), item.game.clone(), item.dir.clone());
    let downloads = root(&state.config);
    AppState::global(cx).update(cx, |state, cx| {
        state.downloads.installing = Some(file);
        cx.notify();
    });
    let task = runtime().spawn_blocking({
        let game = game.clone();
        move || {
            let places = install::places(&downloads);
            let before = install::snapshot(&places);
            launcher::install_and_wait(&installer)?;
            let changed = install::changed(&before, &install::snapshot(&places));
            Ok::<_, std::io::Error>(install::found(&changed, &game, &apart))
        }
    });
    window
        .spawn(cx, async move |cx| {
            let result = (task.await)
                .map_err(std::io::Error::other)
                .and_then(|result| result);
            cx.update(|window, cx| {
                AppState::global(cx).update(cx, |state, cx| {
                    state.downloads.installing = None;
                    if let Ok(Some((outcome, folder))) = &result {
                        (state.downloads).installed(file, outcome.clone(), folder.clone());
                    }
                    state.downloads_changed(cx);
                });
                match result {
                    Ok(Some((Outcome::Program(_), _))) => toast::offer(
                        format!("{game} foi instalado"),
                        "Jogar",
                        move |window, cx| play_download(file, window, cx),
                        window,
                        cx,
                    ),
                    Ok(Some(_)) => {
                        let message = format!("{game} foi instalado. Escolha o programa do jogo.");
                        toast::success(message, window, cx);
                    }
                    Ok(None) => {
                        let message = format!(
                            "O instalador fechou, mas não achei onde {game} foi instalado. \
                             Se ele terminou, escolha o programa do jogo."
                        );
                        notify_error(message, window, cx);
                    }
                    Err(error) => {
                        let message = format!("Não foi possível instalar {game}: {error}");
                        notify_error(message, window, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
}

/// Starts a downloaded game: as the catalogue knows it, which measures the session, or else the
/// program that came.
pub fn play_download(file: StoreFileId, window: &mut Window, cx: &mut App) {
    let state = AppState::get(cx);
    let Some(item) = state.downloads.get(file) else {
        return;
    };
    if let Some(game_id) = state.catalogued(item).filter(|id| state.can_play(*id)) {
        return play(game_id, window, cx);
    }
    if let Stage::Done {
        outcome: Outcome::Program(program),
        ..
    } = &item.stage
    {
        start_program(file, program.clone(), item.game.clone(), window, cx);
    }
}

fn start_program(
    file: StoreFileId,
    program: PathBuf,
    name: String,
    window: &mut Window,
    cx: &mut App,
) {
    let played = Played::Download(file);
    if !playing::opening(played, cx) {
        return;
    }
    let run = Run {
        program,
        ..Run::default()
    };
    let started = runtime().spawn_blocking(move || launcher::run(&run));
    window
        .spawn(cx, async move |cx| {
            let started = started
                .await
                .map_err(std::io::Error::other)
                .and_then(|started| started);
            cx.update(|window, cx| match started {
                Ok(pid) => {
                    AppState::global(cx).update(cx, |state, _| state.launched(played, pid));
                    toast::success(format!("Abrindo {name}"), window, cx);
                }
                Err(error) => {
                    playing::failed(played, cx);
                    let message = format!("Não foi possível abrir {name}: {error}");
                    notify_error(message, window, cx);
                }
            })
            .ok();
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(link_id: i64) -> StoreFileId {
        StoreFileId {
            game_id: 1,
            link_id,
        }
    }

    fn item(link_id: i64) -> Download {
        Download {
            file: file(link_id),
            kind: StoreFileKind::Game,
            label: "Full game".into(),
            version: None,
            store_id: link_id.to_string(),
            game: format!("Game {link_id}"),
            image_url: None,
            image_explicit: false,
            dir: PathBuf::from(r"D:\Games").join(link_id.to_string()),
            stage: Stage::Queued,
            received: 0,
            size: None,
            partial: Partial::default(),
            archive: None,
            adopted: false,
        }
    }

    fn queue(count: i64) -> Downloads {
        let mut queue = Downloads::default();
        (1..=count).for_each(|id| queue.add(item(id)));
        queue
    }

    fn current(queue: &Downloads) -> Option<i64> {
        queue.current().map(|item| item.file.link_id)
    }

    fn done() -> Result<Finished, String> {
        Ok(Finished::Done {
            outcome: Outcome::Program(r"D:\Games\1\game.exe".into()),
            folder: r"D:\Games\1".into(),
            size: 10,
        })
    }

    #[test]
    fn restores_store_files_in_order_from_a_mixed_queue() {
        let mut first = item(1);
        first.stage = Stage::Downloading;
        let mut obsolete = serde_json::json!(item(2));
        obsolete["file"] = serde_json::json!({ "link": 42 });
        let mut last = item(3);
        last.stage = Stage::Paused;
        let saved = serde_json::json!([first, obsolete, last]);
        assert_eq!(read_queue(&saved.to_string()), [item(1), last]);
    }

    #[test]
    fn downloads_one_at_a_time_in_order() {
        let mut queue = queue(2);
        assert!(queue.begin().is_some());
        assert!(queue.begin().is_none(), "one is already on its way");
        assert_eq!(current(&queue), Some(1));
        assert!(queue.end(done()).is_none());
        assert_eq!(queue.done().len(), 1);
        assert!(queue.begin().is_some());
        assert_eq!(current(&queue), Some(2));
    }

    #[test]
    fn a_paused_download_waits_for_the_user() {
        let mut queue = queue(2);
        let (_, _, stop) = queue.begin().unwrap();
        queue.pause(file(1));
        assert!(*stop.borrow());
        // Its task may still be writing, so nothing starts yet.
        assert!(queue.begin().is_none());
        assert_eq!(current(&queue), None);
        queue.end(Ok(Finished::Stopped));
        assert_eq!(queue.get(file(1)).unwrap().stage, Stage::Paused);
        queue.begin().unwrap();
        assert_eq!(current(&queue), Some(2));
        queue.resume(file(1));
        assert_eq!(queue.get(file(1)).unwrap().stage, Stage::Queued);
    }

    #[test]
    fn resuming_before_the_task_ends_keeps_the_download_going() {
        let mut queue = queue(1);
        queue.begin().unwrap();
        queue.pause(file(1));
        queue.resume(file(1));
        queue.end(Ok(Finished::Stopped));
        assert!(queue.begin().is_some());
        assert_eq!(current(&queue), Some(1));
    }

    #[test]
    fn a_chosen_download_passes_the_others() {
        let mut queue = queue(3);
        queue.begin().unwrap();
        queue.prioritize(file(3));
        queue.end(Ok(Finished::Stopped));
        queue.begin().unwrap();
        assert_eq!(current(&queue), Some(3));
        queue.end(done());
        queue.begin().unwrap();
        assert_eq!(current(&queue), Some(1));
    }

    #[test]
    fn a_cancelled_download_is_cleaned_up_once_its_task_ends() {
        let mut queue = queue(2);
        assert_eq!(queue.remove(file(2)).map(|item| item.file), Some(file(2)));
        queue.begin().unwrap();
        assert!(
            queue.remove(file(1)).is_none(),
            "the task has the file open"
        );
        assert!(queue.items.is_empty());
        let partial = Partial {
            file_name: Some("game.zip".into()),
            validator: None,
        };
        queue.learn(file(1), News::Partial(partial.clone()));
        let cancelled = queue.end(Ok(Finished::Stopped)).unwrap();
        assert_eq!(cancelled.partial, partial);
    }

    #[test]
    fn a_failure_waits_and_a_finished_game_is_claimed_once() {
        let mut queue = queue(1);
        queue.begin().unwrap();
        queue.end(Err("sem rede".into()));
        assert!(queue.begin().is_none());
        queue.add(item(1));
        assert!(queue.begin().is_some(), "asking for it again retries it");
        queue.end(done());
        assert_eq!(queue.unclaimed().count(), 1);
        for (_, _, adopted) in queue.unclaimed() {
            *adopted = true;
        }
        assert_eq!(queue.unclaimed().count(), 0);
    }

    #[test]
    fn what_was_running_goes_on_when_the_app_opens() {
        let dir = env::temp_dir().join(format!("uroboros-queue-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("game.zip.part"), [0; 42]).unwrap();
        let running = Download {
            dir: dir.clone(),
            stage: Stage::Downloading,
            received: 10,
            partial: Partial {
                file_name: Some("game.zip".into()),
                validator: None,
            },
            ..item(1)
        };
        let saved = serde_json::to_string(&running).unwrap();
        let found = interrupted(serde_json::from_str(&saved).unwrap());
        fs::remove_dir_all(dir).ok();
        assert_eq!((found.stage, found.received), (Stage::Queued, 42));
    }

    #[test]
    fn measures_the_speed_and_not_what_was_there_before() {
        let mut meter = Meter::default();
        meter.restart(1000);
        meter.sample(1100, Duration::from_secs(1));
        meter.sample(1400, Duration::from_secs(1));
        assert_eq!((meter.speed(), meter.peak), (200, 300));
        // A file that started over does not count backwards.
        meter.sample(0, Duration::from_secs(1));
        assert_eq!(meter.history.back(), Some(&0));
    }

    #[test]
    fn opens_an_archive_and_removes_it() {
        use std::io::Write as _;
        let dir = env::temp_dir().join(format!("uroboros-settle-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("Yumi 1.0.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.start_file("Yumi.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"program").unwrap();
        zip.finish().unwrap();
        let (_keep, stop) = watch::channel(false);
        let result = settle(&archive, false, &Progress::default(), &stop);
        let program = dir.join("Yumi 1.0").join("Yumi.exe");
        let found = matches!(
            &result,
            Ok(Finished::Done { outcome: Outcome::Program(path), .. }) if *path == program
        );
        let is_gone = !archive.exists();
        fs::remove_dir_all(dir).ok();
        assert!(found && is_gone);
    }
}
