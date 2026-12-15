//! Dialog to add a folder of ROMs to this computer: the system and its emulator, then the games found
//! in the folder, to look over before any is kept. A game the catalogue already has only learns how
//! to open here.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Game, GameInput};

use crate::{
    api::{Api, ApiError, ApiResult, runtime},
    config::{Emulator, Launch, RomFolder},
    edit::Edit,
    emulators, format,
    nav::Route,
    owned,
    roms::{self, Rom},
    state::{AppState, Phase, flatten, in_main_window, notify_error, submit},
    theme::{self, TypeScale as _, color},
    toast,
    views::{
        emulators::emulator_line,
        game_form::text_input,
        system_select::{SystemSelect, chosen_system, system_field, system_select},
    },
    widgets::{
        ICON_BUTTON, Soft as _, dialog_body_height, dialog_title, empty_state, field, form_footer,
        icon_only, open_form_dialog, tag,
    },
};

const ACTION: &str = "Importar uma pasta de ROMs";
/// The app has just opened: the catalogue and the disks come first.
const FIRST_LOOK: Duration = Duration::from_secs(60);
const LOOK_EVERY: Duration = Duration::from_secs(30 * 60);
/// The same for every line, which the list needs to know where each one is.
const ROW: Pixels = px(54.);

pub struct RomImport {
    system: Entity<SystemSelect>,
    folder: Option<PathBuf>,
    /// `None` until the folder is read.
    found: Option<Found>,
    reading: bool,
    saving: bool,
    /// The folder is read again from time to time, and its new games enter by themselves.
    watch: bool,
    /// The line whose name is being typed.
    naming: Option<(usize, Entity<InputState>, Subscription)>,
    scroll: UniformListScrollHandle,
    /// The emulators are set from here too.
    _changed: [Subscription; 2],
}

struct Found {
    system: String,
    rows: Vec<Row>,
    /// Files that already open a game.
    known: usize,
}

struct Row {
    rom: Rom,
    title: String,
    is_chosen: bool,
    place: Place,
}

/// What the catalogue has to say of a title.
#[derive(Debug, Clone, PartialEq)]
enum Place {
    New,
    /// The game is there for this system, with nothing to open it yet.
    Learns(i64),
    /// There is one by that name which is played some other way. Only the user knows whether this is
    /// another copy they want.
    Elsewhere(String),
}

/// What the catalogue is asked for one line.
enum Step {
    Create(Box<GameInput>),
    /// Nothing, but for a game with no system, which needs the one of its emulator.
    Teach(i64, Option<Box<GameInput>>),
}

struct Kept {
    id: i64,
    /// As the catalogue has it now, when it changed.
    game: Option<Game>,
    is_new: bool,
    path: PathBuf,
}

impl RomImport {
    /// `system` is that of the emulator the user came from.
    pub fn open(system: Option<&str>, window: &mut Window, cx: &mut App) {
        let system = system_select(system, window, cx);
        let view = cx.new(|cx| Self {
            folder: None,
            found: None,
            reading: false,
            saving: false,
            watch: true,
            naming: None,
            scroll: UniformListScrollHandle::new(),
            _changed: [
                cx.observe(&system, |_, _, cx| cx.notify()),
                cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
            ],
            system,
        });
        let dirty = view.clone();
        open_form_dialog(
            window,
            cx,
            move |cx| dirty.read(cx).found.is_some(),
            move |dialog, _, cx| {
                let on_enter = view.clone();
                dialog
                    .title(view.read(cx).title())
                    .w(theme::DIALOG_MD)
                    .centered()
                    .on_ok(move |_, window, cx| {
                        on_enter.update(cx, |this, cx| this.entered(window, cx));
                        false
                    })
                    .child(view.clone())
                    .footer(Self::footer(&view, cx))
            },
        );
    }

    fn title(&self) -> AnyElement {
        let step = match &self.found {
            None => "De que console, e em que pasta?".into(),
            Some(found) => format!(
                "{} de {}",
                format::count(found.rows.len(), "jogo", "jogos"),
                found.system
            )
            .into(),
        };
        dialog_title(ACTION, Some(step))
    }

    fn footer(view: &Entity<Self>, cx: &App) -> Div {
        let this = view.read(cx);
        let view = view.clone();
        let Some(found) = &this.found else {
            return form_footer(None, "Procurar jogos", this.reading, move |window, cx| {
                view.update(cx, |this, cx| this.read_folder(window, cx));
            });
        };
        let to_folder = view.clone();
        let back = Button::new("back")
            .soft()
            .icon(IconName::ArrowLeft)
            .label("Voltar")
            .on_click(move |_, _, cx| {
                to_folder.update(cx, |this, cx| {
                    if !this.saving {
                        this.found = None;
                        this.naming = None;
                        cx.notify();
                    }
                });
            });
        let chosen = found.rows.iter().filter(|row| row.is_chosen).count();
        let label = match chosen {
            0 => "Importar".to_owned(),
            _ => format!("Importar {}", format::count(chosen, "jogo", "jogos")),
        };
        form_footer(Some(back), label, this.saving, move |window, cx| {
            view.update(cx, |this, cx| this.save(window, cx));
        })
    }

    /// Enter ends a name being typed before it confirms anything.
    fn entered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.naming.is_some() {
            self.end_naming(cx);
        } else if self.found.is_none() {
            self.read_folder(window, cx);
        }
    }

    fn ask_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Escolher".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            this.update_in(cx, |this, _, cx| {
                this.folder = paths.into_iter().next();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn read_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading {
            return;
        }
        let Some(system) = chosen_system(&self.system, cx) else {
            return notify_error("Escolha a plataforma dos jogos.", window, cx);
        };
        let Some(emulator) = AppState::get(cx).emulator_for(&system).cloned() else {
            let problem = format!("Escolha o emulador que abre os jogos de {system}.");
            return notify_error(problem, window, cx);
        };
        let Some(folder) = self.folder.clone() else {
            return notify_error("Escolha a pasta onde estão os jogos.", window, cx);
        };
        self.reading = true;
        cx.notify();
        let of = system.clone();
        let read = runtime().spawn_blocking(move || {
            let files = emulators::files_of(&emulator.program, &of);
            roms::scan(&folder, &of, &files, true)
        });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await.map_err(std::io::Error::other).flatten();
            this.update_in(cx, |this, window, cx| {
                this.reading = false;
                cx.notify();
                match read {
                    Ok(roms) => this.found = Some(Found::of(system, roms, AppState::get(cx))),
                    Err(error) => {
                        let problem = format!("Não foi possível ler a pasta: {error}");
                        notify_error(problem, window, cx);
                    }
                }
                // The title and the footer are not in this view.
                window.refresh();
            })
            .ok();
        })
        .detach();
    }

    fn name(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.end_naming(cx);
        let Some(row) = self.found.as_ref().and_then(|found| found.rows.get(at)) else {
            return;
        };
        let input = text_input(&row.title, "Nome do jogo", window, cx);
        input.update(cx, |input, cx| input.focus(window, cx));
        let ended = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.end_naming(cx);
            }
        });
        self.naming = Some((at, input, ended));
        cx.notify();
    }

    fn end_naming(&mut self, cx: &mut Context<Self>) {
        let Some((at, input, _)) = self.naming.take() else {
            return;
        };
        let title = input.read(cx).value().trim().to_owned();
        cx.notify();
        let Some(found) = &mut self.found else {
            return;
        };
        let place = Titles::of(AppState::get(cx)).place(&title, &found.system);
        if let Some(row) = found.rows.get_mut(at)
            && !title.is_empty()
            && row.title != title
        {
            row.title = title;
            row.place = place;
            // Named by hand, it is wanted.
            row.is_chosen = true;
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_naming(cx);
        let Some(found) = self.found.as_ref().filter(|_| !self.saving) else {
            return;
        };
        let chosen = found.steps(
            found.rows.iter().filter(|row| row.is_chosen),
            AppState::get(cx),
        );
        if chosen.is_empty() {
            return notify_error("Marque os jogos que quer importar.", window, cx);
        }
        // What was left out is not added by itself later.
        let watched = (self.folder.clone()).filter(|_| self.watch).map(|path| {
            let left = found.rows.iter().filter(|row| !row.is_chosen);
            let left = left.map(|row| roms::key(&row.rom.path)).collect();
            (path, found.system.clone(), left)
        });
        self.saving = true;
        cx.notify();
        let view = cx.entity().downgrade();
        submit(
            window,
            cx,
            move |api| send(api, chosen),
            move |result, window, cx| {
                view.update(cx, |this, cx| {
                    this.saving = false;
                    cx.notify();
                })
                .ok();
                let Ok((kept, failed)) = result else { return };
                if let Some((path, system, left)) = watched {
                    watch_folder(path, system, left, true, cx);
                }
                let count = format::count(kept.len(), "jogo", "jogos");
                let saved = keep(kept, cx);
                window.close_dialog(cx);
                AppState::navigate(Route::Home, cx);
                if let Some(error) = failed {
                    let problem = format!("Só {count} entraram na Biblioteca: {error}");
                    return notify_error(problem, window, cx);
                }
                match saved {
                    Ok(()) => {
                        let message = format!("{count} na Biblioteca. Buscando as capas…");
                        toast::success(message, window, cx);
                    }
                    Err(error) => {
                        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
                    }
                }
            },
        );
    }

    /// Where the games are and what opens them.
    fn setup(&self, cx: &mut Context<Self>) -> Div {
        let system = chosen_system(&self.system, cx);
        let emulator =
            (system.as_deref()).and_then(|system| AppState::get(cx).emulator_for(system));
        let reads = (system.as_deref().zip(emulator))
            .map(|(system, emulator)| emulators::files_of(&emulator.program, system))
            .filter(|files| !files.is_empty())
            .map(|files| format!("Procura, também nas subpastas, por {}.", list(&files)));
        let folder = match &self.folder {
            Some(folder) => folder.display().to_string(),
            None => "Nenhuma pasta escolhida".to_owned(),
        };
        let folder = h_flex()
            .gap_3()
            .p_3()
            .rounded(theme::RADIUS_LG)
            .bg(color(theme::RAISED))
            .child(
                Icon::new(IconName::FolderOpen)
                    .size_5()
                    .flex_none()
                    .text_color(color(theme::ACCENT)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_step(theme::CAPTION)
                    .text_color(color(match self.folder {
                        Some(_) => theme::STRONG,
                        None => theme::MUTED,
                    }))
                    .child(folder),
            )
            .child(
                Button::new("choose-folder")
                    .label(match self.folder {
                        Some(_) => "Trocar…",
                        None => "Escolher pasta…",
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.ask_folder(window, cx))),
            );
        v_flex()
            .pt_2()
            .gap_4()
            .child(
                v_flex()
                    .gap_2()
                    .child(system_field(&self.system))
                    .child(emulator_line(system, cx)),
            )
            .child(field("Pasta dos jogos", folder).children(reads.map(muted)))
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        Checkbox::new("watch")
                            .label("Procurar jogos novos nesta pasta sozinho")
                            .checked(self.watch)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.watch = *checked;
                                cx.notify();
                            })),
                    )
                    .child(muted(match self.watch {
                        true => "A cada 30 minutos, o que aparecer nela entra na Biblioteca sem \
                                 perguntar. O que você desmarcar agora fica de fora.",
                        false => "Ela só é lida agora.",
                    })),
            )
            .child(muted(
                "Os arquivos ficam onde estão. Nada entra no catálogo antes de você conferir a lista.",
            ))
    }

    fn review(&self, found: &Found, window: &Window, cx: &mut Context<Self>) -> Div {
        let height = dialog_body_height(px(560.), true, window);
        let known = (found.known > 0).then(|| {
            format!(
                "{} já {} pelo Uroboros e {} de fora.",
                format::count(found.known, "arquivo", "arquivos"),
                if found.known == 1 { "abre" } else { "abrem" },
                if found.known == 1 { "ficou" } else { "ficaram" },
            )
        });
        if found.rows.is_empty() {
            let text = known.unwrap_or_else(|| {
                "Confira a plataforma e a pasta. Só entram os tipos de arquivo que o emulador abre."
                    .to_owned()
            });
            return empty_state(IconName::Gamepad2, "Nenhum jogo novo nessa pasta", text).h(height);
        }
        let is_all = found.rows.iter().all(|row| row.is_chosen);
        let view = cx.entity();
        let list = uniform_list("roms", found.rows.len(), move |range, _, cx| {
            view.update(cx, |this, cx| {
                range.filter_map(|at| this.row(at, cx)).collect::<Vec<_>>()
            })
        });
        v_flex()
            .h(height)
            .pt_2()
            .gap_2()
            .child(
                h_flex()
                    .flex_none()
                    .justify_between()
                    .gap_3()
                    .child(
                        Checkbox::new("all")
                            .label("Todos")
                            .checked(is_all)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                let found = this.found.iter_mut();
                                for row in found.flat_map(|found| &mut found.rows) {
                                    row.is_chosen = *checked;
                                }
                                cx.notify();
                                window.refresh();
                            })),
                    )
                    .children(known.map(muted)),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(color(theme::BORDER))
                    .child(
                        list.track_scroll(&self.scroll)
                            .size_full()
                            .pr(theme::SCROLL_GUTTER),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }

    fn row(&self, at: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = self.found.as_ref()?.rows.get(at)?;
        let naming = (self.naming.as_ref()).filter(|(line, ..)| *line == at);
        let shown = (self.folder.as_deref())
            .and_then(|folder| row.rom.path.strip_prefix(folder).ok())
            .unwrap_or(&row.rom.path)
            .display()
            .to_string();
        let name = match naming {
            Some((_, input, _)) => Input::new(input).into_any_element(),
            None => div()
                .truncate()
                .text_step(theme::CAPTION)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(match row.is_chosen {
                    true => theme::STRONG,
                    false => theme::MUTED,
                }))
                .child(row.title.clone())
                .into_any_element(),
        };
        let place = match &row.place {
            Place::New => None,
            Place::Learns(_) => Some("No catálogo: só aprende a abrir".to_owned()),
            Place::Elsewhere(how) => Some(format!("Já no catálogo, {how}")),
        };
        let discs = row.rom.discs.len();
        Some(
            h_flex()
                .h(ROW)
                .gap_3()
                .px_1()
                .border_b_1()
                .border_color(color(theme::BORDER))
                .child(
                    Checkbox::new(("rom", at))
                        .checked(row.is_chosen)
                        .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                            let found = this.found.as_mut();
                            if let Some(row) = found.and_then(|found| found.rows.get_mut(at)) {
                                row.is_chosen = *checked;
                            }
                            cx.notify();
                            // The button under the list counts them.
                            window.refresh();
                        })),
                )
                .child(
                    v_flex().flex_1().min_w_0().child(name).child(
                        div()
                            .truncate()
                            .text_step(theme::LABEL)
                            .text_color(color(theme::MUTED))
                            .child(shown),
                    ),
                )
                .when(discs > 1, |this| this.child(tag(format!("{discs} discos"))))
                .children(place.map(tag))
                .when(naming.is_none(), |this| {
                    let pencil = Button::new(("name", at))
                        .secondary()
                        .tooltip("Mudar o nome");
                    this.child(icon_only(pencil, IconName::Pencil, ICON_BUTTON).on_click(
                        cx.listener(move |this, _, window, cx| this.name(at, window, cx)),
                    ))
                })
                .into_any_element(),
        )
    }
}

impl Render for RomImport {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.found {
            Some(found) => self.review(found, window, cx),
            None => self.setup(cx),
        }
    }
}

/// Puts in the library the games kept, and looks for what is missing of the new ones.
fn keep(kept: Vec<Kept>, cx: &mut App) -> anyhow::Result<()> {
    AppState::global(cx).update(cx, |state, cx| {
        let mut edits = Vec::new();
        let mut created = Vec::new();
        let mut launches = Vec::new();
        for kept in kept {
            created.extend(kept.is_new.then_some(kept.id));
            edits.extend(kept.game.map(Edit::Game));
            let launch = Launch {
                path: Some(kept.path),
                ..(state.config.launches.get(&kept.id).cloned()).unwrap_or_default()
            };
            launches.push((kept.id, launch));
        }
        state.apply(edits, cx);
        let saved = state.set_launches(launches, cx);
        state.match_games(created, cx);
        saved
    })
}

/// Asks the catalogue for each line, in order. Answers what was kept and, when one failed, why: those
/// before it are in the catalogue, and have to be told of.
async fn send(api: Api, chosen: Vec<(Step, PathBuf)>) -> ApiResult<(Vec<Kept>, Option<ApiError>)> {
    let mut kept = Vec::new();
    let mut failed = None;
    for (step, path) in chosen {
        let is_new = matches!(step, Step::Create(_));
        let done = match step {
            Step::Create(game) => (api.create_game(*game).await).map(|game| (game.id, Some(game))),
            Step::Teach(id, None) => Ok((id, None)),
            Step::Teach(id, Some(game)) => {
                (api.update_game(id, *game).await).map(|game| (id, Some(game)))
            }
        };
        match done {
            Ok((id, game)) => kept.push(Kept {
                id,
                game,
                is_new,
                path,
            }),
            Err(error) => {
                failed = Some(error);
                break;
            }
        }
    }
    match failed {
        Some(error) if kept.is_empty() => Err(error),
        failed => Ok((kept, failed)),
    }
}

/// Keeps `path` among the folders read again, with the files the user `left` out of it.
pub fn watch_folder(
    path: PathBuf,
    system: String,
    left: BTreeSet<String>,
    subfolders: bool,
    cx: &mut App,
) {
    let saved = AppState::global(cx).update(cx, |state, _| {
        let folders = &mut state.config.rom_folders;
        let key = roms::key(&path);
        match (folders.iter_mut()).find(|folder| roms::key(&folder.path) == key) {
            Some(folder) => {
                folder.system = system;
                folder.ignored.extend(left);
                folder.subfolders = subfolders;
            }
            None => folders.push(RomFolder {
                path,
                system,
                ignored: left,
                subfolders,
                scanned_at: None,
            }),
        }
        state.config.save()
    });
    if let Err(error) = saved {
        eprintln!("cannot save the folders of roms: {error:#}");
    }
}

/// Notes that the folder at `path` was just read.
fn scanned(path: &Path, cx: &mut App) {
    let key = roms::key(path);
    let saved = AppState::global(cx).update(cx, |state, cx| {
        let folder =
            (state.config.rom_folders.iter_mut()).find(|folder| roms::key(&folder.path) == key);
        let Some(folder) = folder else {
            return Ok(());
        };
        folder.scanned_at = Some(chrono::Utc::now());
        cx.notify();
        state.config.save()
    });
    if let Err(error) = saved {
        eprintln!("cannot save when the folder was read: {error:#}");
    }
}

/// One look at a time: a slow disk could make them overlap.
static LOOKING: AtomicBool = AtomicBool::new(false);

/// Reads every folder of ROMs from time to time, while the app runs.
pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(FIRST_LOOK).await;
        loop {
            cx.update(|cx| look_again(false, cx));
            cx.background_executor().timer(LOOK_EVERY).await;
        }
    })
    .detach();
}

/// Reads the folders of ROMs again and puts in the library, without asking, the games the import
/// would have chosen. `asked`: the user is waiting, so finding nothing is said too.
pub fn look_again(asked: bool, cx: &mut App) {
    let state = AppState::get(cx);
    let Some(api) = state.api().filter(|_| state.phase == Phase::Ready) else {
        return;
    };
    let folders: Vec<(RomFolder, Emulator)> = (state.config.rom_folders.iter())
        .filter_map(|folder| Some((folder.clone(), state.emulator_for(&folder.system)?.clone())))
        .collect();
    if folders.is_empty() || LOOKING.swap(true, Ordering::AcqRel) {
        return;
    }
    cx.spawn(async move |cx| {
        let mut added = Vec::new();
        for (folder, emulator) in folders {
            let (path, system, deep) = (
                folder.path.clone(),
                folder.system.clone(),
                folder.subfolders,
            );
            let read = runtime().spawn_blocking(move || {
                let files = emulators::files_of(&emulator.program, &system);
                roms::scan(&path, &system, &files, deep)
            });
            // A folder on a disk that is not there now is read again next time.
            let Ok(Ok(roms)) = read.await else {
                continue;
            };
            cx.update(|cx| scanned(&folder.path, cx));
            let chosen = cx.update(|cx| {
                let state = AppState::get(cx);
                let found = Found::of(folder.system.clone(), roms, state);
                found.steps(found.to_add(&folder), state)
            });
            if chosen.is_empty() {
                continue;
            }
            let sent = flatten(api.spawn(|api| send(api, chosen)).await);
            let Ok((kept, failed)) = sent else {
                continue;
            };
            if let Some(error) = failed {
                eprintln!(
                    "cannot add every game of {}: {error}",
                    folder.path.display()
                );
            }
            let count = kept.len();
            if cx.update(|cx| keep(kept, cx)).is_ok() {
                added.push((count, folder.system));
            }
        }
        LOOKING.store(false, Ordering::Release);
        cx.update(|cx| {
            let message = match added.as_slice() {
                [] if asked => "Nenhum jogo novo nas pastas de ROMs.".to_owned(),
                [] => return,
                [(count, system)] => format!(
                    "{} de {system} na Biblioteca. Buscando as capas…",
                    format::count(*count, "jogo novo", "jogos novos")
                ),
                many => {
                    let count = many.iter().map(|(count, _)| count).sum();
                    let count = format::count(count, "jogo novo", "jogos novos");
                    format!("{count} na Biblioteca. Buscando as capas…")
                }
            };
            in_main_window(cx, |window, cx| toast::success(message, window, cx));
        });
    })
    .detach();
}

impl Found {
    /// What the catalogue is asked for `rows`.
    fn steps<'a>(
        &self,
        rows: impl Iterator<Item = &'a Row>,
        state: &AppState,
    ) -> Vec<(Step, PathBuf)> {
        rows.map(|row| {
            let step = match row.place {
                Place::Learns(id) => {
                    let game = state.game(id).map(|game| &game.data);
                    // Its emulator is that of its system.
                    let unset = game.filter(|game| game.platform.is_none());
                    Step::Teach(
                        id,
                        unset.map(|game| {
                            Box::new(GameInput {
                                platform: Some(self.system.clone()),
                                ..game.clone()
                            })
                        }),
                    )
                }
                Place::New | Place::Elsewhere(_) => Step::Create(Box::new(GameInput {
                    title: row.title.clone(),
                    platform: Some(self.system.clone()),
                    ..Default::default()
                })),
            };
            (step, row.rom.path.clone())
        })
        .collect()
    }

    /// What a look at `folder` adds by itself: what the import would have marked, but for what
    /// the user left out of it.
    fn to_add<'a>(&'a self, folder: &'a RomFolder) -> impl Iterator<Item = &'a Row> {
        (self.rows.iter())
            .filter(|row| row.is_chosen && !folder.ignored.contains(&roms::key(&row.rom.path)))
    }

    fn of(system: String, roms: Vec<Rom>, state: &AppState) -> Self {
        let open: HashSet<String> = (state.config.launches.values())
            .filter_map(|launch| launch.path.as_deref())
            .map(roms::key)
            .collect();
        let total = roms.len();
        let titles = Titles::of(state);
        let mut seen = HashSet::new();
        let rows: Vec<Row> = (roms.into_iter())
            .filter(|rom| !rom.discs.iter().any(|disc| open.contains(&roms::key(disc))))
            .map(|rom| {
                let place = titles.place(&rom.title, &system);
                let is_first = seen.insert(owned::title_key(&rom.title));
                Row {
                    title: rom.title.clone(),
                    // The same game twice, from two regions or on two systems, waits for the user.
                    is_chosen: is_first && !matches!(place, Place::Elsewhere(_)),
                    place,
                    rom,
                }
            })
            .collect();
        Self {
            known: total - rows.len(),
            system,
            rows,
        }
    }
}

/// The games of the catalogue by title, however its punctuation is written.
struct Titles<'a> {
    games: HashMap<String, Vec<&'a Game>>,
    state: &'a AppState,
}

impl<'a> Titles<'a> {
    fn of(state: &'a AppState) -> Self {
        let mut games: HashMap<String, Vec<&Game>> = HashMap::new();
        for game in &state.library.games {
            let title = owned::title_key(&game.data.title);
            games.entry(title).or_default().push(game);
        }
        Self { games, state }
    }

    fn place(&self, title: &str, system: &str) -> Place {
        let Some(games) = self.games.get(&owned::title_key(title)) else {
            return Place::New;
        };
        let is_here = |game: &&&Game| {
            let platform = game.data.platform.as_deref().map(str::trim);
            platform
                .is_none_or(|platform| platform.is_empty() || platform.eq_ignore_ascii_case(system))
                && !self.state.can_play(game.id)
        };
        if let Some(game) = games.iter().find(is_here) {
            return Place::Learns(game.id);
        }
        let platform = games.iter().find_map(|game| game.data.platform.clone());
        Place::Elsewhere(match platform {
            Some(platform) => format!("em {platform}"),
            None => "aberto de outro jeito".to_owned(),
        })
    }
}

/// ".iso, .chd e .m3u"
fn list(files: &[&str]) -> String {
    let names: Vec<String> = files.iter().map(|file| format!(".{file}")).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} e {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_step(theme::LABEL)
        .text_color(color(theme::MUTED))
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use uroboros_shared::{Game, GameInput, Library};

    use super::{Found, Place, list};
    use crate::{
        config::{Launch, RomFolder},
        roms::{self, Rom},
        state::AppState,
    };

    fn game(id: i64, title: &str, system: &str) -> Game {
        Game {
            id,
            data: GameInput {
                title: title.into(),
                platform: Some(system.into()),
                ..Default::default()
            },
            time_to_beat: None,
            created_at: Default::default(),
            updated_at: Default::default(),
        }
    }

    fn rom(title: &str, file: &str) -> Rom {
        let path = PathBuf::from(file);
        Rom {
            title: title.into(),
            discs: vec![path.clone()],
            path,
        }
    }

    #[test]
    fn a_game_the_catalogue_has_is_not_added_twice() {
        let library = Library {
            games: vec![
                game(1, "The Legend of Zelda: Ocarina of Time", "N64"),
                game(2, "Banjo-Kazooie", "X360"),
                game(3, "Super Mario 64", "N64"),
            ],
            ..Default::default()
        };
        let mut state = AppState::for_tests(library);
        let open = Launch {
            path: Some(r"D:\N64\Mario.z64".into()),
            ..Launch::default()
        };
        state.config.launches.insert(3, open);
        let roms = vec![
            rom("Banjo Kazooie", r"D:\N64\Banjo.z64"),
            rom("Perfect Dark", r"D:\N64\Perfect Dark (E).z64"),
            rom("Perfect Dark", r"D:\N64\Perfect Dark (U).z64"),
            rom("Super Mario 64", r"d:\n64\mario.Z64"),
            rom("The Legend of Zelda - Ocarina of Time", r"D:\N64\Zelda.z64"),
        ];
        let found = Found::of("N64".into(), roms, &state);
        assert_eq!(found.known, 1, "the file already opens a game");
        let rows: Vec<_> = (found.rows.iter())
            .map(|row| (row.place.clone(), row.is_chosen))
            .collect();
        assert_eq!(
            rows,
            [
                (Place::Elsewhere("em X360".into()), false),
                (Place::New, true),
                (Place::New, false),
                (Place::Learns(1), true),
            ]
        );
    }

    #[test]
    fn a_look_at_a_folder_adds_only_what_the_user_did_not_leave_out() {
        let state = AppState::for_tests(Library {
            games: vec![game(1, "Shadow of the Colossus", "X360")],
            ..Default::default()
        });
        let roms = vec![
            rom("Okami", r"D:\PS2\Okami.iso"),
            rom("Ico", r"D:\PS2\Ico.iso"),
            rom("Shadow of the Colossus", r"D:\PS2\SotC.iso"),
        ];
        let folder = RomFolder {
            path: r"D:\PS2".into(),
            system: "PS2".into(),
            ignored: [roms::key(Path::new(r"d:\ps2\ico.ISO"))].into(),
            ..RomFolder::default()
        };
        let found = Found::of("PS2".into(), roms, &state);
        let titles: Vec<&str> = found
            .to_add(&folder)
            .map(|row| row.title.as_str())
            .collect();
        // Ico was left out, and the other copy of a game waits for the user.
        assert_eq!(titles, ["Okami"]);
    }

    #[test]
    fn names_the_files_it_looks_for() {
        assert_eq!(list(&["iso"]), ".iso");
        assert_eq!(list(&["iso", "chd", "m3u"]), ".iso, .chd e .m3u");
    }
}
