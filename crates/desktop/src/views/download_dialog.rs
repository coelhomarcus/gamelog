//! Which files of a game bought on JAST Store to download: the game, its patches and its extras.
//! Also the button that leads here, or to how the download is going.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, WindowExt as _,
    button::{Button, ButtonVariants as _},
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
    widgets::{
        Shape, Soft as _, artwork, block_title, cancel_button, dialog_body_height, dialog_title,
        empty_state, installing, open_dialog, placeholder, tick,
    },
};

const LIST_HEIGHT: Pixels = px(400.);
const ROW_HEIGHT: Pixels = px(42.);
/// Of the box art beside the list.
const COVER: Pixels = px(150.);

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
                    // It is told at the foot of the dialog, which is not in this view.
                    cx.refresh_windows();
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
            let this = view.read(cx);
            let count = this.chosen.len();
            let place = place(&this.folder, this.free);
            let accept = view.clone();
            dialog
                .title(dialog_title("Baixar da JAST Store", Some(title.clone())))
                .w(theme::DIALOG_MD)
                .centered()
                .child(view.clone())
                .footer(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(place.flex_1().min_w_0().mr_4())
                        .child(cancel_button())
                        .child(
                            // The gradient would stay lit on a button that takes no click.
                            Button::new("download")
                                .map(|this| match count {
                                    0 => this.secondary(),
                                    _ => installing(this, cx),
                                })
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

    /// Whether the file is already here or on its way. What is on its way cannot be chosen again.
    fn stage(&self, file: &StoreFile, cx: &App) -> Option<Stage> {
        let queue = &AppState::get(cx).downloads;
        queue.get(file.id).map(|item| item.stage.clone())
    }

    fn is_pending(&self, file: &StoreFile, cx: &App) -> bool {
        (self.stage(file, cx)).is_some_and(|stage| !matches!(stage, Stage::Done { .. }))
    }

    fn choose(&mut self, files: &[StoreFileId], chosen: bool, window: &mut Window) {
        for id in files {
            if chosen {
                self.chosen.insert(*id);
            } else {
                self.chosen.remove(id);
            }
        }
        // The button under the list counts them, and it is not in this view.
        window.refresh();
    }

    /// The files of one kind, with a way to take them all when they are more than one.
    fn group(
        &self,
        name: &'static str,
        files: &[StoreFile],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let open: Vec<StoreFileId> = files
            .iter()
            .filter(|file| !self.is_pending(file, cx))
            .map(|file| file.id)
            .collect();
        let all = !open.is_empty() && open.iter().all(|id| self.chosen.contains(id));
        let every = (open.len() > 1).then(|| {
            let label = if all {
                "Desmarcar todos"
            } else {
                "Marcar todos"
            };
            Button::new(SharedString::from(format!("all-{name}")))
                .soft()
                .label(label)
                .on_click(cx.listener(move |this, _, window, _| this.choose(&open, !all, window)))
        });
        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .h(theme::CONTROL_HEIGHT)
                    .justify_between()
                    .child(block_title(name))
                    .children(every),
            )
            .children(files.iter().map(|file| self.file(file, cx)))
    }

    /// One file on a line of its own, all of which can be clicked.
    fn file(&self, file: &StoreFile, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = file.id;
        let is_pending = self.is_pending(file, cx);
        let is_here = self.stage(file, cx).is_some() && !is_pending;
        let chosen = is_pending || self.chosen.contains(&id);
        let note = if is_pending {
            Some(("Nos downloads", IconName::Download, theme::MUTED))
        } else if is_here {
            Some(("Baixado", IconName::Check, theme::SUCCESS))
        } else {
            None
        };
        let label = if file.label.is_empty() {
            "Arquivo sem nome".to_owned()
        } else {
            file.label.clone()
        };
        h_flex()
            .id(("file", id.link_id as u64))
            .flex_none()
            .h(ROW_HEIGHT)
            .px_3()
            .gap_3()
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(if chosen && !is_pending {
                color(theme::PRIMARY).opacity(0.5)
            } else {
                color(theme::BORDER)
            })
            .bg(color(if chosen && !is_pending {
                theme::SELECTED
            } else {
                theme::SURFACE
            }))
            .child(tick(chosen))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(theme::STRONG))
                    .child(label),
            )
            .children(note.map(|(text, icon, tint)| {
                h_flex()
                    .flex_none()
                    .gap_1()
                    .text_step(theme::LABEL)
                    .text_color(color(tint))
                    .child(Icon::new(icon).size_3p5())
                    .child(text)
            }))
            .children(file.version.as_ref().map(|version| {
                div()
                    .flex_none()
                    .text_step(theme::LABEL)
                    .text_color(color(theme::MUTED))
                    .child(format!("v{}", version.trim_start_matches(['v', 'V'])))
            }))
            .map(|this| {
                if is_pending {
                    return this.opacity(0.6);
                }
                this.cursor_pointer()
                    .when(!chosen, |this| {
                        this.hover(|this| this.bg(color(theme::RAISED)))
                    })
                    .on_click(cx.listener(move |this, _, window, _| {
                        this.choose(&[id], !chosen, window);
                    }))
            })
    }
}

/// Where the files go and the room there is, beside the button that brings them. The end of the
/// path is what tells one game from another, so that is the part kept.
fn place(folder: &Path, free: Option<u64>) -> Div {
    h_flex()
        .gap_3()
        .child(
            Icon::new(IconName::Folder)
                .size_5()
                .flex_none()
                .text_color(color(theme::MUTED)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis_start()
                        .text_step(theme::CAPTION)
                        .child(folder.display().to_string()),
                )
                .child(
                    div()
                        // Holds its line while the disk is asked.
                        .h(theme::LABEL.line)
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .children(free.map(|free| format!("{} livres", format::bytes(free)))),
                ),
        )
}

impl Render for DownloadDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cover = artwork(
            &self.game.name,
            self.game.cover(),
            self.game.cover_explicit(),
            Shape::Tall,
            COVER,
            cx,
        );
        let height = dialog_body_height(LIST_HEIGHT, true, window);
        let least = Shape::Tall.height(COVER).min(height);
        let list = match &self.files {
            Files::Pending => v_flex()
                .gap_1p5()
                .child(
                    h_flex()
                        .h(px(24.))
                        .child(placeholder().w(px(60.)).h(px(12.))),
                )
                .children(
                    (0..3).map(|_| placeholder().w_full().h(ROW_HEIGHT).rounded(theme::RADIUS)),
                )
                .into_any_element(),
            Files::Failed => empty_state(
                IconName::TriangleAlert,
                "A JAST Store não respondeu",
                "Feche e tente de novo daqui a pouco.",
            )
            .py_0()
            .into_any_element(),
            Files::Ready(files) if files.is_empty() => empty_state(
                IconName::Download,
                "Nada para baixar",
                "A JAST Store não oferece arquivos deste jogo na sua conta.",
            )
            .py_0()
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
                    .max_h(height)
                    .overflow_y_scrollbar()
                    .pr(theme::SCROLL_GUTTER)
                    .gap_4()
                    .children((groups.iter()).map(|(name, files)| self.group(name, files, cx)))
                    .into_any_element()
            }
        };
        h_flex()
            .items_start()
            .gap_5()
            .pt_2()
            .child(cover)
            .child(v_flex().flex_1().min_w_0().min_h(least).child(list))
    }
}

/// Extra content opens its folder after downloading. It never launches in place of the game.
pub fn addition_action(action: Button, addition: &PlatformGame, state: &AppState) -> Button {
    let offer = Offer::of_addition(addition, state);
    let addition = addition.clone();
    action
        .icon(offer.icon())
        .label(offer.label())
        .on_click(move |_, window, cx| offer.act(&addition, window, cx))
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
    /// A patch or a DLC that is here, to be installed by hand from where it came down.
    Folder(PathBuf),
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

    /// The same for a DLC or a patch, which never opens in place of its game.
    pub fn of_addition(addition: &PlatformGame, state: &AppState) -> Self {
        match state.downloads.any_of(&addition.external_id) {
            None => Self::Choose,
            Some(item) => match &item.stage {
                Stage::Done { folder, .. } => Self::Folder(folder.clone()),
                _ => Self::Follow(progress(item)),
            },
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Choose => "Baixar".into(),
            Self::Follow(progress) => progress.clone(),
            Self::Play(_, stage) => stage.label().into(),
            Self::Open => "Ver download".into(),
            Self::Folder(_) => "Abrir pasta".into(),
        }
    }

    pub fn icon(&self) -> IconName {
        match self {
            Self::Play(_, stage) => stage.icon(),
            Self::Folder(_) => IconName::FolderOpen,
            Self::Choose | Self::Follow(_) | Self::Open => IconName::Download,
        }
    }

    pub fn act(&self, game: &PlatformGame, window: &mut Window, cx: &mut App) {
        match self {
            Self::Choose => DownloadDialog::open(game.clone(), window, cx),
            Self::Play(played, _) => playing::toggle(*played, window, cx),
            Self::Follow(_) | Self::Open => AppState::navigate(Route::Downloads, cx),
            Self::Folder(folder) => cx.open_with_system(folder),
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
