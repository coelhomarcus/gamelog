//! Which files of a game bought on JAST Store to download: the game, its patches and its extras.
//! Also the button that leads here, or to how the download is going.

use std::{collections::HashSet, path::PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{PlatformGame, StoreFile, StoreFileId, StoreFileKind};

use crate::{
    api::runtime,
    downloads::{self, Download, Stage, disk},
    format,
    nav::Route,
    playing::{self, Played},
    state::{AppState, submit},
    theme::{self, TypeScale as _, color},
    toast,
    widgets::{block_title, cancel_button, dialog_title, empty_state, open_dialog, placeholder},
};

const LIST_HEIGHT: Pixels = px(380.);

const KINDS: [(StoreFileKind, &str); 3] = [
    (StoreFileKind::Game, "Jogo"),
    (StoreFileKind::Patch, "Patches"),
    (StoreFileKind::Extra, "Extras"),
];

enum Files {
    Pending,
    Ready(Vec<StoreFile>),
    /// The toast already said why.
    Failed,
}

pub struct DownloadDialog {
    game: PlatformGame,
    files: Files,
    chosen: HashSet<StoreFileId>,
    folder: PathBuf,
    /// Bytes, once the disk answered.
    free: Option<u64>,
}

impl DownloadDialog {
    pub fn open(game: PlatformGame, window: &mut Window, cx: &mut App) {
        let folder = downloads::folder_of(&game, &AppState::get(cx).config);
        let title = SharedString::from(game.name.clone());
        let store_id = game.external_id.clone();
        let view = cx.new(|cx| {
            let disk = folder.clone();
            let free = runtime().spawn_blocking(move || disk::free_space(&disk));
            cx.spawn(async move |this: WeakEntity<Self>, cx| {
                let free = free.await.ok().flatten();
                this.update(cx, |this, cx| {
                    this.free = free;
                    cx.notify();
                })
                .ok();
            })
            .detach();
            Self {
                game,
                files: Files::Pending,
                chosen: HashSet::new(),
                folder,
                free: None,
            }
        });
        let waiting = view.downgrade();
        submit(
            window,
            cx,
            move |api| api.store_files(store_id),
            move |result, _, cx| {
                waiting
                    .update(cx, |this, cx| {
                        match result {
                            Ok(files) => this.show(files, cx),
                            Err(_) => this.files = Files::Failed,
                        }
                        cx.notify();
                    })
                    .ok();
            },
        );
        open_dialog(window, cx, move |dialog, _, cx| {
            let count = view.read(cx).chosen.len();
            let accept = view.clone();
            dialog
                .title(dialog_title("Baixar", Some(title.clone())))
                .w(theme::DIALOG_SM)
                .centered()
                .child(view.clone())
                .footer(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(div().flex_1())
                        .child(cancel_button())
                        .child(
                            Button::new("download")
                                .primary()
                                .icon(IconName::Download)
                                .label(match count {
                                    0 | 1 => "Baixar".to_owned(),
                                    _ => format!("Baixar {count} arquivos"),
                                })
                                .disabled(count == 0)
                                .on_click(move |_, window, cx| {
                                    accept.update(cx, |this, cx| this.accept(window, cx));
                                }),
                        ),
                )
        });
    }

    fn show(&mut self, files: Vec<StoreFile>, cx: &App) {
        let queue = &AppState::get(cx).downloads;
        // With several, such as one for each language, only the user knows which one they want.
        let mut games = files.iter().filter(|file| file.kind == StoreFileKind::Game);
        if let (Some(game), None) = (games.next(), games.next())
            && queue.get(game.id).is_none()
        {
            self.chosen.insert(game.id);
        }
        self.files = Files::Ready(files);
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Files::Ready(files) = &self.files else {
            return;
        };
        let config = &AppState::get(cx).config;
        // In the order of the list, so the game comes before its patches.
        let mut chosen: Vec<_> = files
            .iter()
            .filter(|file| self.chosen.contains(&file.id))
            .collect();
        chosen.sort_by_key(|file| file.kind);
        let queued: Vec<_> = chosen
            .into_iter()
            .map(|file| Download::new(&self.game, file, config))
            .collect();
        if queued.is_empty() {
            return;
        }
        window.close_dialog(cx);
        let message = format!("{} entrou nos downloads", self.game.name);
        // This view is being updated, and the toast and the queue touch the whole window.
        window.defer(cx, move |window, cx| {
            downloads::enqueue(queued, cx);
            toast::success(message, window, cx);
        });
    }

    fn file(&self, file: &StoreFile, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = file.id;
        let stage = (AppState::get(cx).downloads.get(id)).map(|item| item.stage.clone());
        let is_pending = stage
            .as_ref()
            .is_some_and(|stage| !matches!(stage, Stage::Done { .. }));
        let note = stage.map(|stage| match stage {
            Stage::Done { .. } => "Baixado",
            _ => "Já está nos downloads",
        });
        let label = match &file.version {
            Some(version) => format!("{} · {version}", file.label),
            None => file.label.clone(),
        };
        h_flex()
            .justify_between()
            .gap_3()
            .py_1()
            .child(
                div().flex_1().min_w_0().child(
                    Checkbox::new(("file", id.link_id as u64))
                        .label(label)
                        .checked(is_pending || self.chosen.contains(&id))
                        .disabled(is_pending)
                        .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                            if *checked {
                                this.chosen.insert(id);
                            } else {
                                this.chosen.remove(&id);
                            }
                            cx.notify();
                            // The button under the list counts them, and it is not in this view.
                            window.refresh();
                        })),
                ),
            )
            .children(note.map(|note| {
                div()
                    .flex_none()
                    .text_step(theme::LABEL)
                    .text_color(color(theme::MUTED))
                    .child(note)
            }))
    }
}

impl Render for DownloadDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = match &self.files {
            Files::Pending => v_flex()
                .gap_3()
                .py_2()
                .children([0.6, 0.8, 0.5].map(|share| {
                    placeholder()
                        .w((theme::DIALOG_SM - theme::DIALOG_FRAME) * share)
                        .h(px(18.))
                }))
                .into_any_element(),
            Files::Failed => empty_state(
                IconName::TriangleAlert,
                "A JAST Store não respondeu",
                "Feche e tente de novo daqui a pouco.",
            )
            .into_any_element(),
            Files::Ready(files) if files.is_empty() => empty_state(
                IconName::Download,
                "Nada para baixar",
                "A JAST Store não oferece arquivos deste jogo na sua conta.",
            )
            .into_any_element(),
            Files::Ready(files) => {
                let groups: Vec<_> = KINDS
                    .iter()
                    .map(|(kind, name)| {
                        let files: Vec<StoreFile> = files
                            .iter()
                            .filter(|file| file.kind == *kind)
                            .cloned()
                            .collect();
                        (*name, files)
                    })
                    .filter(|(_, files)| !files.is_empty())
                    .collect();
                v_flex()
                    .max_h(LIST_HEIGHT)
                    .overflow_y_scrollbar()
                    .pr(theme::SCROLL_GUTTER)
                    .gap_4()
                    .children(groups.into_iter().map(|(name, files)| {
                        v_flex()
                            .gap_1()
                            .child(block_title(name))
                            .children(files.iter().map(|file| self.file(file, cx)))
                    }))
                    .into_any_element()
            }
        };
        let free = self.free.map(|free| {
            div()
                .flex_none()
                .child(format!("{} livres", format::bytes(free)))
        });
        v_flex().gap_4().child(list).child(
            h_flex()
                .justify_between()
                .gap_3()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("Vai para {}", self.folder.display())),
                )
                .children(free),
        )
    }
}

/// Extra content opens its folder after downloading. It never launches in place of the game.
pub fn addition_action(action: Button, addition: &PlatformGame, state: &AppState) -> Button {
    let item = state.downloads.any_of(&addition.external_id);
    match item.map(|item| (&item.stage, item)) {
        None => action.icon(IconName::Download).label("Baixar").on_click({
            let addition = addition.clone();
            move |_, window, cx| DownloadDialog::open(addition.clone(), window, cx)
        }),
        Some((Stage::Done { folder, .. }, _)) => {
            let folder = folder.clone();
            action
                .icon(IconName::FolderOpen)
                .label("Abrir pasta")
                // A patch is installed by hand, from what came down.
                .on_click(move |_, _, cx| cx.open_with_system(&folder))
        }
        Some((_, item)) => action
            .icon(IconName::Download)
            .label(progress(item))
            .on_click(|_, _, cx| AppState::navigate(Route::Downloads, cx)),
    }
}

/// What to do about the files of a game of JAST Store, from how its download is.
pub enum Offer {
    /// "Baixar".
    Choose,
    /// It is being downloaded or waits for it: in a word, how that is going.
    Follow(String),
    /// Its program is here: starts it, or stops it while it runs.
    Play(Played, playing::Stage),
    /// It is here, but nothing in it starts by itself.
    Open,
}

impl Offer {
    pub fn of(game: &PlatformGame, state: &AppState) -> Option<Self> {
        if !downloads::can_download(game) {
            return None;
        }
        let Some(item) = state.downloads.game_of(&game.external_id) else {
            return Some(Self::Choose);
        };
        Some(match &item.stage {
            Stage::Done {
                outcome: downloads::Outcome::Program(_),
                ..
            } => {
                let played = state.played_download(item);
                Self::Play(played, state.stage_of(played))
            }
            Stage::Done { .. } => Self::Open,
            _ => Self::Follow(progress(item)),
        })
    }

    pub fn label(&self) -> String {
        match self {
            Self::Choose => "Baixar".into(),
            Self::Follow(progress) => progress.clone(),
            Self::Play(_, stage) => stage.label().into(),
            Self::Open => "Ver download".into(),
        }
    }

    pub fn icon(&self) -> IconName {
        match self {
            Self::Play(_, stage) => stage.icon(),
            Self::Choose | Self::Follow(_) | Self::Open => IconName::Download,
        }
    }

    pub fn act(&self, game: &PlatformGame, window: &mut Window, cx: &mut App) {
        match self {
            Self::Choose => DownloadDialog::open(game.clone(), window, cx),
            Self::Play(played, _) => playing::toggle(*played, window, cx),
            Self::Follow(_) | Self::Open => AppState::navigate(Route::Downloads, cx),
        }
    }
}

/// "Baixando 42%", for where there is room for little.
pub fn progress(item: &Download) -> String {
    let share = item
        .share()
        .map(|share| format!(" {}%", format::percent(share)))
        .unwrap_or_default();
    match item.stage {
        Stage::Downloading => format!("Baixando{share}"),
        Stage::Unpacking => "Extraindo".into(),
        Stage::Queued => "Na fila".into(),
        Stage::Paused => format!("Pausado{share}"),
        Stage::Failed(_) => "Download parou".into(),
        Stage::Done { .. } => "Baixado".into(),
    }
}
