//! "Emuladores", as Hydra Launcher lays it out: each system with its emulator, set up once by a
//! few steps, and its page: the emulator and its BIOS, the folders of ROMs and the games found.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use chrono::Utc;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputState},
    link::Link,
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    api::runtime,
    config::Emulator,
    emulators::{self, SUPPORTED, Supported},
    format, launcher, pcsx2, roms,
    state::{AppState, notify_error},
    systems,
    theme::{self, TypeScale as _, color},
    toast,
    views::{game_form::text_input, game_page::program_name, link::on_typing, rom_import},
    widgets::{Soft as _, block_title, dialog_title, open_dialog, panel, section_title},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Emulator,
    Folders,
    Library,
}

impl Page {
    const ALL: [Self; 3] = [Self::Emulator, Self::Folders, Self::Library];

    fn label(self) -> &'static str {
        match self {
            Self::Emulator => "Emulador",
            Self::Folders => "Pastas de ROM",
            Self::Library => "Biblioteca",
        }
    }
}

/// What was found on the disk for the emulator of the page: read off the main thread.
#[derive(Default)]
struct Probe {
    program: PathBuf,
    version: Option<String>,
    bios: Option<PathBuf>,
    /// The games of the system with their file and its size.
    games: Vec<(String, PathBuf, u64)>,
}

pub struct Emulators {
    /// The system whose page is open.
    open: Option<String>,
    page: Page,
    probe: Option<Probe>,
    probing: bool,
    filter: Entity<InputState>,
    _filter_changed: Subscription,
}

impl Emulators {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = text_input("", "Buscar jogos", window, cx);
        Self {
            _filter_changed: on_typing(&filter, cx),
            filter,
            open: None,
            page: Page::Emulator,
            probe: None,
            probing: false,
        }
    }

    fn open(&mut self, system: String, cx: &mut Context<Self>) {
        self.open = Some(system);
        self.page = Page::Emulator;
        self.probe = None;
        self.refresh(cx);
    }

    /// Reads again what the disk says of the emulator of the open page.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(system) = self.open.clone() else {
            return;
        };
        let state = AppState::get(cx);
        let Some(emulator) = state.emulator_for(&system).cloned() else {
            self.probe = None;
            return cx.notify();
        };
        let games: Vec<(String, PathBuf)> = (state.config.launches.iter())
            .filter_map(|(id, launch)| {
                let path = launch
                    .path
                    .clone()
                    .filter(|path| !launcher::is_program(path))?;
                let game = state.game(*id)?;
                let platform = game.data.platform.as_deref()?;
                platform
                    .eq_ignore_ascii_case(&system)
                    .then(|| (game.data.title.clone(), path))
            })
            .collect();
        self.probing = true;
        cx.notify();
        let read = runtime().spawn_blocking(move || {
            let program = launcher::anywhere(&emulator.program);
            let mut games: Vec<(String, PathBuf, u64)> = (games.into_iter())
                .map(|(title, path)| {
                    let size = std::fs::metadata(launcher::anywhere(&path)).map_or(0, |m| m.len());
                    (title, path, size)
                })
                .collect();
            games.sort_by_cached_key(|(title, ..)| title.to_lowercase());
            Probe {
                version: pcsx2::version(&program),
                bios: pcsx2::bios_dir(Some(&program), emulator.bios.as_deref()),
                program,
                games,
            }
        });
        cx.spawn(async move |this, cx| {
            let probe = read.await.ok();
            this.update(cx, |this, cx| {
                this.probing = false;
                this.probe = probe;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The systems the supported emulators open, each with where it stands.
    fn overview(&self, cx: &mut Context<Self>) -> Div {
        let state = AppState::get(cx);
        let rows = (SUPPORTED.iter())
            .flat_map(|emulator| (emulator.systems.iter()).map(move |code| (emulator, *code)));
        let cards: Vec<Div> = rows
            .enumerate()
            .map(|(at, (emulator, code))| {
                let name = system_name(code);
                let set = state
                    .emulator_for(code)
                    .filter(|set| emulators::name_of(&set.program) == Some(emulator.name));
                let games = games_of(state, code);
                let (status, button) = match set {
                    Some(_) => (
                        format!(
                            "{} · {}",
                            emulator.name,
                            format::count(games, "jogo", "jogos")
                        ),
                        Button::new(("manage", at))
                            .soft()
                            .label("Gerenciar emulador"),
                    ),
                    None => (
                        format!("Conclua a configuração do {name} para iniciar os jogos."),
                        Button::new(("setup", at)).primary().label("Configurar"),
                    ),
                };
                let system = code.to_owned();
                let is_set = set.is_some();
                h_flex()
                    .gap_4()
                    .child(emulator.logo.tile(px(48.)))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(section_title(name))
                            .child(muted(status)),
                    )
                    .when(!is_set, |this| {
                        this.child(pill(false, "Configuração necessária"))
                    })
                    .child(
                        button.on_click(cx.listener(move |this, _, window, cx| match is_set {
                            true => this.open(system.clone(), cx),
                            false => Setup::open(system.clone(), window, cx),
                        })),
                    )
            })
            .collect();
        v_flex().gap_4().children(
            cards
                .into_iter()
                .map(|card| panel().flex_none().child(card)),
        )
    }

    fn page(&self, system: &str, cx: &mut Context<Self>) -> Div {
        let state = AppState::get(cx);
        let Some(set) = state.emulator_for(system).cloned() else {
            return self.overview(cx);
        };
        let name = emulators::supported(&set.program).map_or("Emulador", |e| e.name);
        let logo = emulators::supported(&set.program).map(|e| e.logo.tile(px(20.)));
        let games = games_of(state, system);
        let version = self.probe.as_ref().and_then(|probe| probe.version.clone());
        let header = panel().flex_none().child(
            h_flex()
                .gap_4()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(
                            div()
                                .text_step(theme::DISPLAY)
                                .font_weight(FontWeight::BOLD)
                                .text_color(color(theme::STRONG))
                                .child(system_name(system)),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .text_step(theme::CAPTION)
                                .text_color(color(theme::MUTED))
                                .children(logo)
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(theme::TEXT))
                                        .child(format!("{name} detectado")),
                                )
                                .children(version.map(|v| format!("v{v}")))
                                .child("•")
                                .child(format!(
                                    "{} encontrados",
                                    format::count(games, "jogo", "jogos")
                                )),
                        ),
                )
                .child(
                    Button::new("rescan-library")
                        .soft()
                        .icon(IconName::RefreshCw)
                        .label("Reescanear biblioteca")
                        .on_click(|_, _, cx| rom_import::look_again(true, cx)),
                ),
        );
        let selected = Page::ALL
            .iter()
            .position(|page| *page == self.page)
            .unwrap_or(0);
        let tabs = TabBar::new("emulator-pages")
            .underline()
            .selected_index(selected)
            .children(Page::ALL.map(|page| Tab::new().label(page.label())))
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                this.page = Page::ALL[*index];
                cx.notify();
            }));
        let content = match self.page {
            Page::Emulator => self.emulator_tab(system, &set, name, cx),
            Page::Folders => self.folders_tab(system, cx),
            Page::Library => self.library_tab(system, cx),
        };
        v_flex()
            .gap_5()
            .child(
                Button::new("back-to-emulators")
                    .soft()
                    .icon(IconName::ChevronLeft)
                    .label("Emuladores")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open = None;
                        cx.notify();
                    })),
            )
            .child(header)
            .child(tabs)
            .child(content)
    }

    fn emulator_tab(
        &self,
        system: &str,
        set: &Emulator,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let probe = self.probe.as_ref();
        let bios = probe.and_then(|probe| probe.bios.clone());
        let has_program = probe.is_none_or(|probe| probe.program.is_file());
        let (code, code_bios) = (system.to_owned(), system.to_owned());
        let (code_redetect, code_remove) = (system.to_owned(), system.to_owned());
        let program_section = section(
            "Caminho do executável",
            format!(
                "O Uroboros pode encontrar o {name} sozinho, ou você pode escolher o arquivo abaixo."
            ),
            pill(has_program, if has_program { "Sincronizado" } else { "Não encontrado" }),
        )
        .child(path_row(
            "program",
            Some(set.program.display().to_string()),
            "Nenhum programa escolhido",
            cx.listener(move |this, _, window, cx| this.redetect(code_redetect.clone(), window, cx)),
            cx.listener(move |this, _, window, cx| this.browse_program(code.clone(), window, cx)),
        ));
        let bios_section = section(
            "BIOS",
            format!(
                "O Uroboros encontra a BIOS do seu {name} sozinho. Se não encontrar, escolha a pasta \
                 que tem os arquivos da BIOS."
            ),
            pill(
                bios.is_some(),
                if bios.is_some() { "BIOS detectada" } else { "BIOS não detectada" },
            ),
        )
        .child(path_row(
            "bios",
            bios.or(set.bios.clone()).map(|dir| dir.display().to_string()),
            "Nenhuma pasta da BIOS",
            cx.listener(|this, _, _, cx| {
                this.refresh(cx);
            }),
            cx.listener(move |this, _, window, cx| this.browse_bios(code_bios.clone(), window, cx)),
        ))
        .child(
            h_flex()
                .gap_2()
                .text_step(theme::LABEL)
                .text_color(color(theme::MUTED))
                .child(Icon::new(IconName::Info).size_3p5().flex_none())
                .child(format!(
                    "Os arquivos da BIOS são do {name}. O Uroboros não pode instalar a BIOS para \
                     você: configure-a dentro do {name}."
                )),
        );
        v_flex()
            .gap_6()
            .child(program_section)
            .child(bios_section)
            .child(
                div().child(
                    Button::new("remove-emulator")
                        .soft()
                        .icon(IconName::Trash)
                        .label("Remover emulador")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let system = code_remove.clone();
                            update(cx, |emulators| {
                                emulators.remove(&system);
                            });
                            this.open = None;
                            toast::success("Emulador removido", window, cx);
                        })),
                ),
            )
    }

    fn folders_tab(&self, system: &str, cx: &mut Context<Self>) -> Div {
        let state = AppState::get(cx);
        let now = Utc::now();
        let folders: Vec<_> = (state.config.rom_folders.iter())
            .filter(|folder| folder.system.eq_ignore_ascii_case(system))
            .cloned()
            .collect();
        let rows = folders.into_iter().enumerate().map(|(at, folder)| {
            let games = games_in(state, &folder.path);
            let scanned = folder
                .scanned_at
                .map_or("Ainda não escaneada".to_owned(), |at| {
                    format!("Último escaneamento {}", format::ago(at, now))
                });
            let (toggle, remove) = (folder.path.clone(), folder.path.clone());
            h_flex()
                .gap_4()
                .p_4()
                .rounded(theme::RADIUS_LG)
                .border_1()
                .border_color(color(theme::BORDER))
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
                        .gap_0p5()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(folder.path.display().to_string()),
                        )
                        .child(muted(format!(
                            "{} · {scanned}",
                            format::count(games, "jogo", "jogos")
                        ))),
                )
                .child(
                    Checkbox::new(("subfolders", at))
                        .label("Escanear subpastas")
                        .checked(folder.subfolders)
                        .on_click(move |checked: &bool, _, cx| {
                            set_subfolders(&toggle, *checked, cx);
                        }),
                )
                .child(
                    Button::new(("remove-folder", at))
                        .secondary()
                        .icon(IconName::X)
                        .tooltip("Parar de olhar esta pasta")
                        .on_click(move |_, _, cx| forget_folder(&remove, cx)),
                )
        });
        let code = system.to_owned();
        section(
            "Pastas de ROM",
            "O Uroboros só lê as pastas que você adicionar aqui. Suas ROMs continuam no seu \
             computador."
                .to_owned(),
            Button::new("add-folder")
                .soft()
                .icon(IconName::Plus)
                .label("Adicionar pasta")
                .on_click(move |_, window, cx| add_folder(code.clone(), window, cx))
                .into_any_element(),
        )
        .children(rows)
    }

    fn library_tab(&self, system: &str, cx: &mut Context<Self>) -> Div {
        let state = AppState::get(cx);
        let games = self
            .probe
            .as_ref()
            .map_or(&[][..], |probe| probe.games.as_slice());
        let size: u64 = games.iter().map(|(.., size)| size).sum();
        let folders = (state.config.rom_folders.iter())
            .filter(|folder| folder.system.eq_ignore_ascii_case(system))
            .count();
        let last = (state.config.rom_folders.iter())
            .filter(|folder| folder.system.eq_ignore_ascii_case(system))
            .filter_map(|folder| folder.scanned_at)
            .max();
        let stat = |icon: IconName, label: &'static str, value: String, about: String| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .p_4()
                .rounded(theme::RADIUS_LG)
                .border_1()
                .border_color(color(theme::BORDER))
                .child(
                    h_flex()
                        .gap_2()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(Icon::new(icon).size_3p5())
                        .child(label),
                )
                .child(
                    div()
                        .text_step(theme::DISPLAY)
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(theme::STRONG))
                        .child(value),
                )
                .child(muted(about))
        };
        let stats = h_flex()
            .gap_3()
            .child(stat(
                IconName::Gamepad2,
                "JOGOS",
                games.len().to_string(),
                format!("de {} na sua Biblioteca", system_name(system)),
            ))
            .child(stat(
                IconName::HardDrive,
                "ARMAZENAMENTO",
                format::bytes(size),
                format!(
                    "Em {} de {}",
                    format::count(games.len(), "arquivo", "arquivos"),
                    format::count(folders, "pasta", "pastas")
                ),
            ))
            .child(stat(
                IconName::Clock,
                "ÚLTIMO ESCANEAMENTO",
                last.map_or("Nunca".to_owned(), |at| format::ago(at, Utc::now())),
                "Das pastas de ROM".to_owned(),
            ));
        let query = format::fold(self.filter.read(cx).value().trim());
        let rows = games
            .iter()
            .filter(|(title, ..)| query.is_empty() || format::fold(title).contains(&query))
            .map(|(title, path, size)| {
                h_flex()
                    .gap_3()
                    .py_2()
                    .border_b_1()
                    .border_color(color(theme::BORDER))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(theme::STRONG))
                                    .child(title.clone()),
                            )
                            .child(div().truncate().child(muted(path.display().to_string()))),
                    )
                    .child(muted(format::bytes(*size)))
            });
        v_flex()
            .gap_6()
            .child(
                section(
                    "Biblioteca",
                    format!("Os jogos de {} que o Uroboros abre.", system_name(system)),
                    div().into_any_element(),
                )
                .child(stats),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(block_title("ROMs detectadas"))
                    .child(Input::new(&self.filter).prefix(Icon::new(IconName::Search).size_4()))
                    .when(self.probing && games.is_empty(), |this| {
                        this.child(muted("Lendo as ROMs…"))
                    })
                    .when(!self.probing && games.is_empty(), |this| {
                        this.child(muted("Nenhum jogo deste sistema na Biblioteca ainda."))
                    })
                    .children(rows),
            )
    }

    fn redetect(&mut self, system: String, window: &mut Window, cx: &mut Context<Self>) {
        let found = runtime().spawn_blocking(pcsx2::detect);
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await.ok().flatten();
            this.update_in(cx, |this, window, cx| {
                let Some(program) = found else {
                    return notify_error("Não foi possível encontrar o PCSX2 sozinho.", window, cx);
                };
                let changed = AppState::get(cx)
                    .emulator_for(&system)
                    .is_none_or(|set| set.program != program);
                set_program(&system, program, cx);
                let message = match changed {
                    true => "Caminho do executável atualizado",
                    false => "Executável válido encontrado",
                };
                toast::success(message, window, cx);
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    fn browse_program(&mut self, system: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        pick(
            false,
            "Escolher o PCSX2",
            window,
            cx,
            move |program, window, cx| {
                if !pcsx2::is_program(&program) {
                    return notify_error(
                        "Esse arquivo não é o programa do PCSX2. Escolha o pcsx2-qt.exe.",
                        window,
                        cx,
                    );
                }
                set_program(&system, program, cx);
                view.update(cx, |this, cx| this.refresh(cx)).ok();
            },
        );
    }

    fn browse_bios(&mut self, system: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        pick(
            true,
            "Escolher a pasta da BIOS",
            window,
            cx,
            move |folder, window, cx| {
                let of = folder.clone();
                let has = runtime().spawn_blocking(move || pcsx2::has_bios(&of));
                let view = view.clone();
                window
                    .spawn(cx, async move |cx| {
                        let has = has.await.unwrap_or(false);
                        cx.update(|window, cx| {
                            if !has {
                                return notify_error(
                                    "Nenhuma BIOS do PS2 nessa pasta.",
                                    window,
                                    cx,
                                );
                            }
                            update(cx, |emulators| {
                                if let Some(set) = emulators.get_mut(&system) {
                                    set.bios = Some(folder);
                                }
                            });
                            toast::success("BIOS detectada", window, cx);
                            view.update(cx, |this, cx| this.refresh(cx)).ok();
                        })
                        .ok();
                    })
                    .detach();
            },
        );
    }
}

impl Render for Emulators {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.open.clone() {
            Some(system) => self.page(&system, cx),
            None => self.overview(cx),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Find,
    Bios,
    Folders,
    Done,
}

impl Step {
    const COUNTED: [Self; 3] = [Self::Find, Self::Bios, Self::Folders];

    fn label(self) -> &'static str {
        match self {
            Self::Find => "Encontrar emulador",
            Self::Bios => "BIOS",
            Self::Folders => "Pasta de ROM",
            Self::Done => "Concluído",
        }
    }
}

/// A folder the setup will read, with how many games it seems to have.
struct NewFolder {
    path: PathBuf,
    subfolders: bool,
    files: Option<usize>,
}

/// The steps that set up the emulator of a system, as Hydra Launcher asks them.
pub struct Setup {
    system: String,
    emulator: &'static Supported,
    step: Step,
    program: Option<PathBuf>,
    version: Option<String>,
    detecting: bool,
    bios_chosen: Option<PathBuf>,
    bios: Option<PathBuf>,
    checking_bios: bool,
    folders: Vec<NewFolder>,
    added: usize,
}

impl Setup {
    pub fn open(system: String, window: &mut Window, cx: &mut App) {
        let Some(emulator) = emulators::for_system(&system).next() else {
            let problem = format!("Nenhum emulador suportado abre os jogos de {system} ainda.");
            return notify_error(problem, window, cx);
        };
        let title = format!("Configuração do {}", system_name(&system));
        let view = cx.new(|cx| {
            let mut setup = Self {
                system,
                emulator,
                step: Step::Find,
                program: None,
                version: None,
                detecting: false,
                bios_chosen: None,
                bios: None,
                checking_bios: false,
                folders: Vec::new(),
                added: 0,
            };
            setup.detect(cx);
            setup
        });
        open_dialog(window, cx, move |dialog, _, cx| {
            let step = view.read(cx).step;
            let subtitle = match Step::COUNTED.iter().position(|counted| *counted == step) {
                Some(at) => format!(
                    "Passo {} de {} · {}",
                    at + 1,
                    Step::COUNTED.len(),
                    step.label()
                ),
                None => step.label().to_owned(),
            };
            dialog
                .title(dialog_title(title.clone(), Some(subtitle.into())))
                .w(theme::DIALOG_SM)
                .centered()
                .child(view.clone())
        });
    }

    /// The program it had, or the one found on the disk.
    fn detect(&mut self, cx: &mut Context<Self>) {
        let known = (AppState::get(cx).emulator_for(&self.system))
            .map(|set| launcher::anywhere(&set.program))
            .filter(|program| pcsx2::is_program(program));
        self.detecting = true;
        cx.notify();
        let found = runtime().spawn_blocking(move || {
            let program = known
                .filter(|program| program.is_file())
                .or_else(pcsx2::detect)?;
            let version = pcsx2::version(&program);
            Some((program, version))
        });
        cx.spawn(async move |this, cx| {
            let found = found.await.ok().flatten();
            this.update(cx, |this, cx| {
                this.detecting = false;
                if let Some((program, version)) = found {
                    this.program = Some(program);
                    this.version = version;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn check_bios(&mut self, cx: &mut Context<Self>) {
        let (program, chosen) = (self.program.clone(), self.bios_chosen.clone());
        self.checking_bios = true;
        cx.notify();
        let found = runtime()
            .spawn_blocking(move || pcsx2::bios_dir(program.as_deref(), chosen.as_deref()));
        cx.spawn(async move |this, cx| {
            let found = found.await.ok().flatten();
            this.update(cx, |this, cx| {
                this.checking_bios = false;
                this.bios = found;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The folders PCSX2 already searches, that the app does not read yet.
    fn known_folders(&mut self, cx: &mut Context<Self>) {
        let watched: BTreeSet<String> = (AppState::get(cx).config.rom_folders.iter())
            .map(|folder| roms::key(&folder.path))
            .collect();
        let program = self.program.clone();
        let read = runtime().spawn_blocking(move || {
            (pcsx2::game_folders(program.as_deref()).into_iter())
                .filter(|path| path.is_dir() && !watched.contains(&roms::key(path)))
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let found = read.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                for path in found {
                    this.add(path, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn add(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let key = roms::key(&path);
        if self
            .folders
            .iter()
            .any(|folder| roms::key(&folder.path) == key)
        {
            return;
        }
        self.folders.push(NewFolder {
            path: path.clone(),
            subfolders: true,
            files: None,
        });
        self.count(path, true, cx);
    }

    fn count(&mut self, path: PathBuf, deep: bool, cx: &mut Context<Self>) {
        let of = path.clone();
        let counted = runtime().spawn_blocking(move || pcsx2::count_roms(&of, deep).0);
        cx.spawn(async move |this, cx| {
            let files = counted.await.ok();
            this.update(cx, |this, cx| {
                if let Some(folder) = (this.folders.iter_mut())
                    .find(|folder| folder.path == path && folder.subfolders == deep)
                {
                    folder.files = files;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn go(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        match step {
            Step::Bios => self.check_bios(cx),
            Step::Folders if self.folders.is_empty() => self.known_folders(cx),
            Step::Done => self.finish(window, cx),
            _ => {}
        }
        self.step = step;
        cx.notify();
    }

    /// Keeps the emulator and the folders, and reads them for games.
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(program) = self.program.clone() else {
            return;
        };
        let system = self.system.clone();
        let bios = self.bios_chosen.clone();
        update(cx, |emulators| {
            emulators.insert(system, Emulator { program, bios });
        });
        self.added = self.folders.len();
        for folder in &self.folders {
            let (path, system) = (folder.path.clone(), self.system.clone());
            rom_import::watch_folder(path, system, BTreeSet::new(), folder.subfolders, cx);
        }
        rom_import::look_again(true, cx);
        let name = self.emulator.name;
        toast::success(format!("{name} configurado"), window, cx);
    }

    fn find_step(&self, cx: &mut Context<Self>) -> Div {
        let name = self.emulator.name;
        let status: AnyElement = match (&self.program, self.detecting) {
            (_, true) => muted(format!("Procurando o {name}…")).into_any_element(),
            (Some(program), false) => h_flex()
                .gap_3()
                .p_3()
                .rounded(theme::RADIUS_LG)
                .border_1()
                .border_color(color(theme::SUCCESS))
                .child(self.emulator.logo.tile(px(32.)))
                .child(
                    v_flex()
                        .min_w_0()
                        .child(block_title(format!("{name} encontrado")))
                        .child(muted(match &self.version {
                            Some(version) => format!("v{version} · {}", program.display()),
                            None => program.display().to_string(),
                        })),
                )
                .into_any_element(),
            (None, false) => v_flex()
                .gap_1()
                .child(pill(false, format!("{name} não detectado")))
                .child(muted(
                    "Clique em Explorar manualmente para apontar o Uroboros para o programa.",
                ))
                .into_any_element(),
        };
        v_flex()
            .gap_4()
            .child(block_title(format!("Encontrar o {name} no seu computador")))
            .child(muted(format!(
                "O Uroboros precisa saber onde o {name} está instalado para abrir seus jogos. \
                 Tentamos encontrá-lo sozinhos."
            )))
            .child(status)
            .child(
                h_flex()
                    .gap_2()
                    .child(muted(match self.program {
                        Some(_) => "Não é o certo?",
                        None => "Está em outro lugar?",
                    }))
                    .child(
                        Button::new("browse-program")
                            .soft()
                            .label("Explorar manualmente")
                            .on_click(cx.listener(|_, _, window, cx| {
                                let view = cx.entity().downgrade();
                                pick(
                                    false,
                                    "Escolher o PCSX2",
                                    window,
                                    cx,
                                    move |program, window, cx| {
                                        if !pcsx2::is_program(&program) {
                                            return notify_error(
                                                "Esse arquivo não é o programa do PCSX2. Escolha o \
                                             pcsx2-qt.exe.",
                                                window,
                                                cx,
                                            );
                                        }
                                        view.update(cx, |this, cx| {
                                            this.program = Some(program.clone());
                                            this.version = None;
                                            let read = runtime()
                                                .spawn_blocking(move || pcsx2::version(&program));
                                            cx.spawn(async move |this, cx| {
                                                let version = read.await.ok().flatten();
                                                this.update(cx, |this, cx| {
                                                    this.version = version;
                                                    cx.notify();
                                                })
                                                .ok();
                                            })
                                            .detach();
                                            cx.notify();
                                        })
                                        .ok();
                                    },
                                );
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(muted(format!("Não tem o {name}?")))
                    .child(
                        div().text_step(theme::CAPTION).child(
                            Link::new("emulator-site")
                                .href(self.emulator.site)
                                .child(format!("Baixar no site oficial do {name}")),
                        ),
                    ),
            )
    }

    fn bios_step(&self, cx: &mut Context<Self>) -> Div {
        let name = self.emulator.name;
        let system = system_name(&self.system);
        let status: AnyElement = match (&self.bios, self.checking_bios) {
            (_, true) => muted("Procurando a BIOS…").into_any_element(),
            (Some(dir), false) => v_flex()
                .gap_1()
                .child(pill(true, "BIOS detectada"))
                .child(muted(format!("Na pasta {}", dir.display())))
                .into_any_element(),
            (None, false) => v_flex()
                .gap_1()
                .child(pill(false, "BIOS ainda não detectada"))
                .child(muted("Vamos procurar de novo quando você continuar."))
                .into_any_element(),
        };
        v_flex()
            .gap_4()
            .child(block_title(format!("Adicione a BIOS do {system}")))
            .child(muted(format!(
                "A emulação do {system} precisa de uma BIOS tirada do seu próprio console. O \
                 Uroboros não pode trazê-la nem baixá-la para você."
            )))
            .child(
                v_flex()
                    .gap_1()
                    .child(muted("1. Extraia a BIOS do seu próprio PlayStation 2."))
                    .child(muted(format!(
                        "2. Coloque o arquivo na pasta bios do {name} (Configurações → BIOS)."
                    ))),
            )
            .child(status)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("check-bios")
                            .soft()
                            .icon(IconName::RefreshCw)
                            .label("Verificar de novo")
                            .on_click(cx.listener(|this, _, _, cx| this.check_bios(cx))),
                    )
                    .child(
                        Button::new("choose-bios")
                            .soft()
                            .icon(IconName::Folder)
                            .label("Selecionar pasta da BIOS")
                            .on_click(cx.listener(|_, _, window, cx| {
                                let view = cx.entity().downgrade();
                                pick(
                                    true,
                                    "Escolher a pasta da BIOS",
                                    window,
                                    cx,
                                    move |dir, _, cx| {
                                        view.update(cx, |this, cx| {
                                            this.bios_chosen = Some(dir);
                                            this.check_bios(cx);
                                        })
                                        .ok();
                                    },
                                );
                            })),
                    ),
            )
    }

    fn folders_step(&self, cx: &mut Context<Self>) -> Div {
        let system = system_name(&self.system);
        let rows = self.folders.iter().enumerate().map(|(at, folder)| {
            let found = match folder.files {
                None => "Contando…".to_owned(),
                Some(count) => format!(
                    "{} de {system}",
                    format::count(count, "provável arquivo", "prováveis arquivos")
                ),
            };
            h_flex()
                .gap_3()
                .p_3()
                .rounded(theme::RADIUS_LG)
                .border_1()
                .border_color(color(theme::BORDER))
                .child(Icon::new(IconName::Folder).size_5().flex_none())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(folder.path.display().to_string()),
                        )
                        .child(muted(found)),
                )
                .child(
                    Checkbox::new(("setup-subfolders", at))
                        .label("Subpastas")
                        .checked(folder.subfolders)
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            if let Some(folder) = this.folders.get_mut(at) {
                                folder.subfolders = *checked;
                                folder.files = None;
                                let path = folder.path.clone();
                                this.count(path, *checked, cx);
                            }
                        })),
                )
                .child(
                    Button::new(("setup-remove", at))
                        .secondary()
                        .icon(IconName::X)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if at < this.folders.len() {
                                this.folders.remove(at);
                            }
                            cx.notify();
                        })),
                )
        });
        v_flex()
            .gap_4()
            .child(block_title(format!("Onde estão seus jogos de {system}?")))
            .child(muted(format!(
                "Aponte o Uroboros para a pasta onde você guarda seus ISOs de {system}. Ele só lê \
                 as pastas que você escolher. Subpastas servem quando cada jogo tem a sua."
            )))
            .when(self.folders.is_empty(), |this| {
                this.child(muted("Nenhuma pasta escolhida ainda."))
            })
            .children(rows)
            .child(
                div().child(
                    Button::new("setup-add-folder")
                        .soft()
                        .icon(IconName::Plus)
                        .label(match self.folders.is_empty() {
                            true => "Escolher pasta",
                            false => "Adicionar outra pasta",
                        })
                        .on_click(cx.listener(|_, _, window, cx| {
                            let view = cx.entity().downgrade();
                            pick(
                                true,
                                "Escolher a pasta dos jogos",
                                window,
                                cx,
                                move |dir, _, cx| {
                                    view.update(cx, |this, cx| this.add(dir, cx)).ok();
                                },
                            );
                        })),
                ),
            )
    }

    fn done_step(&self) -> Div {
        let system = system_name(&self.system);
        v_flex()
            .gap_3()
            .items_center()
            .py_6()
            .child(
                Icon::new(IconName::CircleCheck)
                    .size_10()
                    .text_color(color(theme::SUCCESS)),
            )
            .child(section_title(format!("{system} está pronto!")))
            .child(muted(match self.added {
                0 => "Adicione pastas de ROM na página do emulador quando quiser.".to_owned(),
                count => format!(
                    "Os jogos de {} estão entrando na Biblioteca.",
                    format::count(count, "pasta", "pastas")
                ),
            }))
    }
}

impl Render for Setup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let step = self.step;
        let body = match step {
            Step::Find => self.find_step(cx),
            Step::Bios => self.bios_step(cx),
            Step::Folders => self.folders_step(cx),
            Step::Done => self.done_step(),
        };
        let previous = match step {
            Step::Bios => Some(Step::Find),
            Step::Folders => Some(Step::Bios),
            _ => None,
        };
        let next = match step {
            Step::Find => Some(Step::Bios),
            Step::Bios => Some(Step::Folders),
            Step::Folders => Some(Step::Done),
            Step::Done => None,
        };
        let blocked = step == Step::Find && (self.program.is_none() || self.detecting);
        let footer = h_flex()
            .pt_2()
            .gap_2()
            .justify_end()
            .children(previous.map(|previous| {
                Button::new("setup-back")
                    .soft()
                    .label("Voltar")
                    .on_click(cx.listener(move |this, _, window, cx| this.go(previous, window, cx)))
            }))
            .child(match next {
                Some(next) => Button::new("setup-next")
                    .primary()
                    .label("Continuar")
                    .disabled(blocked)
                    .on_click(cx.listener(move |this, _, window, cx| this.go(next, window, cx))),
                None => Button::new("setup-close")
                    .primary()
                    .label("Concluir")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            });
        v_flex()
            .pt_2()
            .gap_5()
            .child(body.min_h(px(260.)))
            .child(footer)
    }
}

/// A part of a page: its title and what it is for, with what goes at its right.
fn section(title: &'static str, about: String, side: impl IntoElement) -> Div {
    v_flex().gap_3().child(
        h_flex()
            .gap_4()
            .items_start()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(section_title(title))
                    .child(muted(about)),
            )
            .child(div().flex_none().child(side)),
    )
}

/// A path the app found or the user chose, with the ways to find or choose it again.
fn path_row(
    id: &'static str,
    path: Option<String>,
    none: &'static str,
    redetect: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    browse: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let has_path = path.is_some();
    h_flex()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px_3()
                .py_2()
                .rounded(theme::RADIUS)
                .border_1()
                .border_color(color(theme::BORDER))
                .truncate()
                .text_color(color(if has_path { theme::TEXT } else { theme::MUTED }))
                .child(path.unwrap_or_else(|| none.to_owned())),
        )
        .child(
            Button::new(SharedString::from(format!("{id}-redetect")))
                .soft()
                .icon(IconName::RefreshCw)
                .label("Detectar de novo")
                .on_click(redetect),
        )
        .child(
            Button::new(SharedString::from(format!("{id}-browse")))
                .soft()
                .icon(IconName::Folder)
                .label("Procurar")
                .on_click(browse),
        )
}

fn pill(is_good: bool, label: impl Into<SharedString>) -> AnyElement {
    let tint = if is_good { theme::SUCCESS } else { theme::GOLD };
    h_flex()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_full()
        .bg(color(tint).opacity(0.12))
        .text_step(theme::LABEL)
        .text_color(color(tint))
        .child(
            Icon::new(if is_good {
                IconName::CircleCheck
            } else {
                IconName::TriangleAlert
            })
            .size_3p5(),
        )
        .child(label.into())
        .into_any_element()
}

fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_step(theme::CAPTION)
        .text_color(color(theme::MUTED))
        .child(text.into())
}

fn system_name(code: &str) -> &'static str {
    systems::find(code).map_or("este sistema", |system| system.name)
}

/// The games of `system` this computer opens from a file.
fn games_of(state: &AppState, system: &str) -> usize {
    (state.config.launches.iter())
        .filter(|(id, launch)| {
            launch
                .path
                .as_deref()
                .is_some_and(|path| !launcher::is_program(path))
                && (state.game(**id))
                    .and_then(|game| game.data.platform.as_deref())
                    .is_some_and(|platform| platform.eq_ignore_ascii_case(system))
        })
        .count()
}

/// The games whose file is in `folder`.
fn games_in(state: &AppState, folder: &Path) -> usize {
    let folder = roms::key(folder);
    let folder = format!("{}\\", folder.trim_end_matches('\\'));
    (state.config.launches.values())
        .filter_map(|launch| launch.path.as_deref())
        .filter(|path| roms::key(path).starts_with(&folder))
        .count()
}

/// Makes `program` the emulator of `system`, keeping the BIOS it was told of.
fn set_program(system: &str, program: PathBuf, cx: &mut App) {
    let system = system.to_owned();
    update(cx, move |emulators| {
        emulators.entry(system).or_default().program = program;
    });
}

fn set_subfolders(path: &Path, subfolders: bool, cx: &mut App) {
    let key = roms::key(path);
    let saved = AppState::global(cx).update(cx, |state, cx| {
        let folder = (state.config.rom_folders.iter_mut()).find(|f| roms::key(&f.path) == key);
        if let Some(folder) = folder {
            folder.subfolders = subfolders;
        }
        cx.notify();
        state.config.save()
    });
    if let Err(error) = saved {
        eprintln!("cannot save the folders of roms: {error:#}");
    }
}

/// Stops reading the folder. Its games stay in the library.
fn forget_folder(path: &Path, cx: &mut App) {
    let key = roms::key(path);
    let saved = AppState::global(cx).update(cx, |state, cx| {
        state
            .config
            .rom_folders
            .retain(|folder| roms::key(&folder.path) != key);
        cx.notify();
        state.config.save()
    });
    if let Err(error) = saved {
        eprintln!("cannot save the folders of roms: {error:#}");
    }
}

/// Asks for a folder of games of `system`, then reads it.
fn add_folder(system: String, window: &mut Window, cx: &mut App) {
    pick(
        true,
        "Escolher a pasta dos jogos",
        window,
        cx,
        move |path, window, cx| {
            let key = roms::key(&path);
            let known = (AppState::get(cx).config.rom_folders.iter())
                .any(|folder| roms::key(&folder.path) == key);
            if known {
                return notify_error("Essa pasta já está na sua Biblioteca.", window, cx);
            }
            rom_import::watch_folder(path, system.clone(), BTreeSet::new(), true, cx);
            toast::success(
                "Pasta adicionada. Os jogos dela já vão entrar na Biblioteca.",
                window,
                cx,
            );
            rom_import::look_again(true, cx);
        },
    );
}

/// The line of a dialog that says which emulator opens the games of `system`, with the way to set
/// it up.
pub fn emulator_line(system: Option<String>, cx: &App) -> Div {
    let emulator = (system.as_deref())
        .and_then(|system| AppState::get(cx).emulator_for(system))
        .map(|emulator| program_name(&emulator.program));
    let (icon, tint, text) = match (&system, &emulator) {
        (None, _) => (
            IconName::Info,
            theme::MUTED,
            "A plataforma diz que emulador abre o jogo.".to_owned(),
        ),
        (Some(system), None) => (
            IconName::TriangleAlert,
            theme::GOLD,
            format!("Falta o emulador que abre os jogos de {system}."),
        ),
        (Some(system), Some(emulator)) => (
            IconName::CircleCheck,
            theme::SUCCESS,
            format!("Abre no {emulator}, o emulador de {system}."),
        ),
    };
    let setup = system.filter(|_| emulator.is_none()).map(|system| {
        Button::new("setup-emulator")
            .label("Configurar emulador…")
            .on_click(move |_, window, cx| choose_program(system.clone(), window, cx))
    });
    h_flex()
        .gap_2()
        .text_step(theme::CAPTION)
        .text_color(color(tint))
        .child(Icon::new(icon).size_4().flex_none())
        .child(div().flex_1().min_w_0().child(text))
        .children(setup)
}

/// Sets up the emulator of `system`, by its steps.
pub fn choose_program(system: String, window: &mut Window, cx: &mut App) {
    Setup::open(system, window, cx);
}

/// Asks for a file or a folder, then does `then` with it.
fn pick(
    directories: bool,
    prompt: &'static str,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(PathBuf, &mut Window, &mut App) + 'static,
) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: !directories,
        directories,
        multiple: false,
        prompt: Some(prompt.into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            cx.update(|window, cx| then(path, window, cx)).ok();
        })
        .detach();
}

/// Changes the emulators and keeps them in the config file.
fn update(cx: &mut App, change: impl FnOnce(&mut std::collections::BTreeMap<String, Emulator>)) {
    let saved = AppState::global(cx).update(cx, |state, cx| {
        change(&mut state.config.emulators);
        // What the games can start with changed.
        state.revision += 1;
        cx.notify();
        state.config.save()
    });
    if let Err(error) = saved {
        eprintln!("cannot save the emulators: {error:#}");
    }
}
