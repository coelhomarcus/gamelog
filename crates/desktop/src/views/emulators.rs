//! The programs that open the games of each system, set once on this computer.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Selectable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    link::Link,
    switch::Switch,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    api::runtime,
    config::Emulator,
    emulators::{self, OptKind, SUPPORTED, Supported},
    format,
    menu::{Dropdown, Menu, MenuItem},
    state::{AppState, notify_error},
    systems,
    theme::{self, TypeScale as _, color},
    toast,
    views::{
        game_form::text_input,
        game_page::{file_name, program_name},
        rom_import::{self, RomImport},
    },
    widgets::{Soft as _, block_title, dialog_title, open_dialog, panel, section_title},
};

#[derive(Default)]
pub struct Emulators {
    /// What each emulator is given, by the code of its system.
    arguments: HashMap<String, (Entity<InputState>, Subscription)>,
    /// A folder of ROMs to save for each system, as typed or chosen.
    new_folders: HashMap<String, Entity<InputState>>,
}

impl Emulators {
    /// One field for each emulator set, made as they appear.
    fn keep_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let emulators = AppState::get(cx).config.emulators.clone();
        self.arguments
            .retain(|code, _| emulators.contains_key(code));
        for code in emulators.keys() {
            if !self.new_folders.contains_key(code) {
                let input = text_input("", r"D:\ROMs\PS2", window, cx);
                self.new_folders.insert(code.clone(), input);
            }
        }
        for (code, emulator) in emulators {
            if let Some((input, _)) = self.arguments.get(&code) {
                // Another program was chosen, and brought arguments of its own.
                if input.read(cx).value().trim() != emulator.arguments {
                    input.update(cx, |input, cx| {
                        input.set_value(emulator.arguments, window, cx);
                    });
                }
                continue;
            }
            let input = text_input(&emulator.arguments, "Argumentos (opcional)", window, cx);
            let system = code.clone();
            let changed = cx.subscribe(&input, move |_, input, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let arguments = input.read(cx).value().trim().to_owned();
                    let system = system.clone();
                    update(cx, move |emulators| {
                        if let Some(emulator) = emulators.get_mut(&system) {
                            emulator.arguments = arguments;
                        }
                    });
                }
            });
            self.arguments.insert(code, (input, changed));
        }
    }

    /// The program of one system, what it is given and the options of the emulator over it.
    fn system_setup(
        &self,
        code: &str,
        emulator: &Emulator,
        show_system: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let program = &emulator.program;
        let to_set = code.to_owned();
        let options = emulator_options(
            code,
            program,
            &emulator.arguments,
            move |arguments, _, cx| {
                let system = to_set.clone();
                update(cx, move |emulators| {
                    if let Some(emulator) = emulators.get_mut(&system) {
                        emulator.arguments = arguments;
                    }
                });
            },
        );
        let system = systems::find(code);
        let input = self.arguments.get(code).map(|(input, _)| input.clone());
        let to_import = code.to_owned();
        let to_change = code.to_owned();
        let to_remove = code.to_owned();
        let path = program.display().to_string();
        let unknown = emulators::unknown_options(program, &emulator.arguments);
        v_flex()
            .gap_4()
            .when(show_system, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .font_weight(FontWeight::MEDIUM)
                        .children(system.map(|system| system.icon().size_4()))
                        .child(system.map_or(code, |system| system.name).to_owned()),
                )
            })
            .child(
                h_flex()
                    .gap_3()
                    .p_3()
                    .rounded(theme::RADIUS_LG)
                    .bg(color(theme::RAISED))
                    .child(
                        Icon::new(IconName::AppWindow)
                            .size_4()
                            .flex_none()
                            .text_color(color(theme::MUTED)),
                    )
                    .child(
                        v_flex()
                            .id(SharedString::from(format!("program-{code}")))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_step(theme::CAPTION)
                                    .text_color(color(theme::TEXT))
                                    .child(file_name(program)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_step(theme::LABEL)
                                    .text_color(color(theme::MUTED))
                                    .child(path.clone()),
                            )
                            .tooltip(move |window, cx| {
                                Tooltip::new(path.clone()).build(window, cx)
                            }),
                    )
                    .child(
                        Button::new(SharedString::from(format!("change-{code}")))
                            .soft()
                            .label("Trocar…")
                            .on_click(move |_, window, cx| {
                                choose_program(to_change.clone(), window, cx);
                            }),
                    )
                    .child(
                        Button::new(SharedString::from(format!("remove-{code}")))
                            .secondary()
                            .icon(IconName::Trash)
                            .tooltip("Esquecer este programa")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let system = to_remove.clone();
                                update(cx, move |emulators| {
                                    emulators.remove(&system);
                                });
                            })),
                    ),
            )
            .children(options.map(|options| {
                v_flex()
                    .gap_3()
                    .child(block_title("Opções, para todos os jogos"))
                    .child(options)
                    .child(muted(
                        "Um jogo pode ter as suas, na Inicialização dele. O Uroboros sempre fecha \
                         o emulador junto com o jogo.",
                    ))
            }))
            .child(
                v_flex()
                    .gap_1p5()
                    .child(block_title("Argumentos"))
                    .children(input.map(|input| Input::new(&input)))
                    .child(muted(
                        "O que as opções acima escrevem, e o que mais quiser. {rom} marca onde vai \
                         o arquivo do jogo.",
                    ))
                    .when(!unknown.is_empty(), |this| {
                        this.child(warning(format!(
                            "O emulador não conhece {}: ele mostra um erro e não abre nenhum jogo.",
                            unknown.join(", ")
                        )))
                    }),
            )
            .child(rom_folders(
                code,
                &to_import,
                self.new_folders.get(code).cloned(),
                cx,
            ))
    }

    /// Everything about one supported emulator: where to get it, its program, options and folders.
    fn card(&self, at: usize, emulator: &'static Supported, cx: &mut Context<Self>) -> Div {
        let configured: Vec<(String, Emulator)> = (AppState::get(cx).config.emulators.iter())
            .filter(|(code, set)| {
                emulator.opens(code) && emulators::name_of(&set.program) == Some(emulator.name)
            })
            .map(|(code, set)| (code.clone(), set.clone()))
            .collect();
        let systems: Vec<&str> = (emulator.systems.iter())
            .map(|code| systems::find(code).map_or(*code, |system| system.name))
            .collect();
        let is_ready = !configured.is_empty();
        let (tint, status) = match is_ready {
            true => (theme::SUCCESS, "Pronto"),
            false => (theme::MUTED, "Não configurado"),
        };
        let header = h_flex()
            .gap_3()
            .child(emulator.logo.tile(px(48.)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(section_title(emulator.name))
                    .child(
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child(format!(
                                "{} · {}",
                                systems.join(", "),
                                emulator.files.join(" ").to_uppercase()
                            )),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .bg(color(tint).opacity(0.12))
                    .text_step(theme::LABEL)
                    .text_color(color(tint))
                    .child(status),
            );
        let show_system = emulator.systems.len() > 1;
        let setups: Vec<Div> = (configured.iter())
            .map(|(code, set)| self.system_setup(code, set, show_system, cx))
            .collect();
        let missing = (!is_ready).then(|| {
            h_flex()
                .gap_3()
                .p_3()
                .rounded(theme::RADIUS_LG)
                .border_1()
                .border_dashed()
                .border_color(color(theme::BORDER))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().text_step(theme::CAPTION).child(format!(
                            "Escolha o {}, para os jogos abrirem nele.",
                            emulator.program_hint
                        )))
                        .child(
                            div().text_step(theme::CAPTION).child(
                                Link::new(("emulator-site", at))
                                    .href(emulator.site)
                                    .child(format!("Baixar o {}", emulator.name)),
                            ),
                        ),
                )
                .child(
                    Button::new(("choose-emulator", at))
                        .primary()
                        .label("Escolher o programa…")
                        .on_click(move |_, window, cx| choose(emulator, None, window, cx)),
                )
        });
        panel()
            .flex_none()
            .gap_5()
            .child(header)
            .children(missing)
            .children(setups.into_iter().enumerate().flat_map(|(at, setup)| {
                let line = (at > 0).then(|| div().h(theme::HAIRLINE).bg(color(theme::BORDER)));
                line.into_iter().chain([setup])
            }))
    }

    /// The systems set to programs no emulator supported is: they still open their games.
    fn others(&self, cx: &mut Context<Self>) -> Option<Div> {
        let others: Vec<(String, Emulator)> = (AppState::get(cx).config.emulators.iter())
            .filter(|(code, set)| {
                (emulators::supported(&set.program)).is_none_or(|emulator| !emulator.opens(code))
            })
            .map(|(code, set)| (code.clone(), set.clone()))
            .collect();
        if others.is_empty() {
            return None;
        }
        let setups: Vec<Div> = (others.iter())
            .map(|(code, set)| self.system_setup(code, set, true, cx))
            .collect();
        Some(
            panel()
                .flex_none()
                .gap_5()
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(section_title("Outros programas"))
                        .child(warning(
                            "Escolhidos antes de o Uroboros suportar só alguns emuladores. Ainda \
                             abrem os jogos, mas sem as opções e o cuidado dos suportados.",
                        )),
                )
                .children(setups),
        )
    }
}

impl Render for Emulators {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_fields(window, cx);
        let cards: Vec<Div> = (SUPPORTED.iter().enumerate())
            .map(|(at, emulator)| self.card(at, emulator, cx))
            .collect();
        let others = self.others(cx);
        v_flex()
            .gap_4()
            .child(
                panel().flex_none().child(
                    h_flex()
                        .gap_3()
                        .items_start()
                        .child(
                            Icon::new(IconName::Gamepad2)
                                .size_5()
                                .flex_none()
                                .text_color(color(theme::ACCENT)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(block_title("Um emulador de cada vez"))
                                .child(muted(
                                    "O Uroboros abre os jogos só nos emuladores que conhece bem: \
                                     sabe o programa, os arquivos que ele lê e as opções dele. Por \
                                     enquanto, o PCSX2; os outros entram quando funcionarem tão \
                                     bem quanto ele.",
                                )),
                        ),
                ),
            )
            .children(cards)
            .children(others)
    }
}

/// The folders of ROMs of `system` read again from time to time, with the way to add one.
fn rom_folders(
    system: &str,
    to_import: &str,
    new_folder: Option<Entity<InputState>>,
    cx: &mut Context<Emulators>,
) -> Div {
    let folders: Vec<_> = (AppState::get(cx).config.rom_folders.iter())
        .filter(|folder| folder.system.eq_ignore_ascii_case(system))
        .cloned()
        .collect();
    let to_import = to_import.to_owned();
    let rows = folders.into_iter().enumerate().map(|(at, folder)| {
        let path = folder.path.display().to_string();
        let key = crate::roms::key(&folder.path);
        h_flex()
            .gap_3()
            .py_2()
            .border_t_1()
            .border_color(color(theme::BORDER))
            .child(
                Icon::new(IconName::Folder)
                    .size_4()
                    .flex_none()
                    .text_color(color(theme::MUTED)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_step(theme::CAPTION)
                    .child(path),
            )
            .child(
                Button::new(SharedString::from(format!("unwatch-{system}-{at}")))
                    .soft()
                    .label("Parar de olhar")
                    .on_click(move |_, _, cx| {
                        let key = key.clone();
                        let saved = AppState::global(cx).update(cx, |state, cx| {
                            let folders = &mut state.config.rom_folders;
                            folders.retain(|folder| crate::roms::key(&folder.path) != key);
                            cx.notify();
                            state.config.save()
                        });
                        if let Err(error) = saved {
                            eprintln!("cannot save the folders of roms: {error:#}");
                        }
                    }),
            )
    });
    let has_folders = AppState::get(cx)
        .config
        .rom_folders
        .iter()
        .any(|folder| folder.system.eq_ignore_ascii_case(system));
    v_flex()
        .gap_1p5()
        .child(
            h_flex()
                .gap_2()
                .child(div().flex_1().child(block_title("Pastas de ROMs")))
                .when(has_folders, |this| {
                    this.child(
                        Button::new(SharedString::from(format!("look-again-{system}")))
                            .soft()
                            .icon(IconName::RefreshCw)
                            .label("Procurar agora")
                            .on_click(|_, _, cx| rom_import::look_again(true, cx)),
                    )
                })
                .child(
                    Button::new(SharedString::from(format!("import-{system}")))
                        .soft()
                        .icon(IconName::FolderOpen)
                        .label("Importar ROMs…")
                        .on_click(move |_, window, cx| {
                            RomImport::open(Some(&to_import), window, cx);
                        }),
                ),
        )
        .child(muted(
            "Salve uma pasta e os jogos dela entram na Biblioteca; depois, os novos entram sozinhos \
             a cada 30 minutos. Para escolher um por um antes, use Importar ROMs.",
        ))
        .children(rows)
        .children(new_folder.map(|input| {
            let (to_pick, to_save, system) = (input.clone(), input.clone(), system.to_owned());
            h_flex()
                .gap_2()
                .pt_1()
                .child(div().flex_1().min_w_0().child(Input::new(&input).cleanable(true)))
                .child(
                    Button::new(SharedString::from(format!("pick-folder-{system}")))
                        .icon(IconName::Folder)
                        .label("Escolher…")
                        .on_click(move |_, window, cx| pick_folder(to_pick.clone(), window, cx)),
                )
                .child(
                    Button::new(SharedString::from(format!("save-folder-{system}")))
                        .primary()
                        .label("Salvar pasta")
                        .on_click(move |_, window, cx| {
                            save_folder(system.clone(), to_save.clone(), window, cx);
                        }),
                )
        }))
}

fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_step(theme::CAPTION)
        .text_color(color(theme::MUTED))
        .child(text.into())
}

fn warning(text: impl Into<SharedString>) -> Div {
    h_flex()
        .gap_1p5()
        .items_start()
        .text_step(theme::CAPTION)
        .text_color(color(theme::GOLD))
        .child(
            Icon::new(IconName::TriangleAlert)
                .size_3p5()
                .flex_none()
                .mt_0p5(),
        )
        .child(div().flex_1().min_w_0().child(text.into()))
}
/// What the user may choose about how `program` starts, over its `arguments`. `set` is given the
/// arguments as they become. Nothing for a program whose options are not known.
pub fn emulator_options(
    id: &str,
    program: &Path,
    arguments: &str,
    set: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
) -> Option<Div> {
    let options = emulators::options_of(program);
    if options.is_empty() {
        return None;
    }
    let rows = options.iter().enumerate().map(|(at, option)| {
        let id = SharedString::from(format!("{id}-option-{at}"));
        let arguments = arguments.to_owned();
        let set = set.clone();
        let control = match option.kind {
            OptKind::Switch { .. } => Switch::new(id)
                .checked(option.is_on(&arguments))
                .on_click(move |is_on: &bool, window, cx| {
                    set(option.switch(&arguments, *is_on), window, cx);
                })
                .into_any_element(),
            OptKind::Choice { values, .. } => {
                let chosen = option.chosen(&arguments).map(str::to_owned);
                let label = (values.iter())
                    .find(|(value, _)| Some(*value) == chosen.as_deref())
                    .map_or("Nada", |(_, label)| label);
                Dropdown::new(
                    id.clone(),
                    move |is_open| {
                        Button::new(id)
                            .soft()
                            .label(label)
                            .dropdown_caret(true)
                            .selected(is_open)
                    },
                    move |_, _| {
                        let item = |value: Option<&'static str>, label: &'static str| {
                            let arguments = arguments.clone();
                            let set = set.clone();
                            MenuItem::new(label)
                                .checked(chosen.as_deref() == value)
                                .on_click(move |window, cx| {
                                    set(option.choose(&arguments, value), window, cx);
                                })
                        };
                        (values.iter()).fold(
                            Menu::new()
                                .min_w(px(200.))
                                .item(item(None, "Nada"))
                                .separator(),
                            |menu, (value, label)| menu.item(item(Some(value), label)),
                        )
                    },
                )
                .into_any_element()
            }
        };
        h_flex()
            .justify_between()
            .gap_6()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::TEXT))
                            .child(option.label),
                    )
                    .child(
                        div()
                            .text_step(theme::LABEL)
                            .text_color(color(theme::MUTED))
                            .child(option.about),
                    ),
            )
            .child(div().flex_none().child(control))
    });
    Some(v_flex().gap_3().children(rows))
}

/// The emulator that opens the games of `system`, or what is missing, beside the way to choose one.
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
    let choose = system.map(|system| {
        Button::new("choose-emulator")
            .when(emulator.is_some(), |this| this.soft())
            .label(match emulator {
                Some(_) => "Trocar emulador…",
                None => "Escolher emulador…",
            })
            .on_click(move |_, window, cx| choose_program(system.clone(), window, cx))
    });
    h_flex()
        .gap_2()
        .text_step(theme::CAPTION)
        .text_color(color(tint))
        .child(Icon::new(icon).size_4().flex_none())
        .child(div().flex_1().min_w_0().child(text))
        .children(choose)
}

/// Asks for the emulator of `system`, which replaces the one it had.
pub fn choose_program(system: String, window: &mut Window, cx: &mut App) {
    if emulators::for_system(&system).next().is_none() {
        let problem = format!(
            "Nenhum emulador suportado abre os jogos de {system} ainda. Por enquanto, só o PCSX2, \
             de PlayStation 2."
        );
        return notify_error(problem, window, cx);
    }
    open_picker(Some(system), window, cx);
}

/// The supported emulators, those of `system` or all, each with where to get it and the way to
/// choose its program.
fn open_picker(system: Option<String>, window: &mut Window, cx: &mut App) {
    open_dialog(window, cx, move |dialog, _, _| {
        let cards = (SUPPORTED.iter())
            .filter(|emulator| {
                system
                    .as_deref()
                    .is_none_or(|system| emulator.opens(system))
            })
            .map(|emulator| emulator_card(emulator, system.clone()));
        dialog
            .title(dialog_title("Adicionar emulador", None))
            .w(theme::DIALOG_SM)
            .centered()
            .child(
                v_flex()
                    .pt_2()
                    .gap_3()
                    .child(
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child(
                                "Os emuladores que o Uroboros sabe abrir. Outros entram um de cada \
                                 vez, quando cada um funcionar bem.",
                            ),
                    )
                    .children(cards),
            )
    });
}

fn emulator_card(emulator: &'static Supported, system: Option<String>) -> Div {
    let systems: Vec<&str> = (emulator.systems.iter())
        .map(|code| systems::find(code).map_or(*code, |system| system.name))
        .collect();
    h_flex()
        .gap_3()
        .p_3()
        .rounded(theme::RADIUS_LG)
        .border_1()
        .border_color(color(theme::BORDER))
        .child(emulator.logo.tile(px(40.)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(block_title(emulator.name))
                .child(
                    div()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(format!("Jogos de {}", systems.join(", "))),
                )
                .child(
                    div().text_step(theme::CAPTION).child(
                        Link::new(SharedString::from(format!("site-{}", emulator.name)))
                            .href(emulator.site)
                            .child(format!("Baixar o {}", emulator.name)),
                    ),
                ),
        )
        .child(
            Button::new(SharedString::from(format!("choose-{}", emulator.name)))
                .primary()
                .label("Escolher o programa…")
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    choose(emulator, system.clone(), window, cx);
                }),
        )
}

/// Asks for the program of `emulator`, and makes it the one of `system`, or of all its systems.
pub fn choose(
    emulator: &'static Supported,
    system: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    ask_program(window, cx, move |program, window, cx| {
        if emulators::name_of(&program) != Some(emulator.name) {
            let problem = format!(
                "Esse não é o {}. Escolha o {}.",
                emulator.name, emulator.program_hint
            );
            return notify_error(problem, window, cx);
        }
        let systems = match system {
            Some(system) => vec![system],
            None => (emulator.systems.iter())
                .map(|system| (*system).to_owned())
                .collect(),
        };
        give(program, systems, window, cx);
    });
}

/// Makes `program` the emulator of `systems`, with the arguments it is known to need.
fn give(program: PathBuf, systems: Vec<String>, window: &mut Window, cx: &mut App) {
    let of = program.clone();
    let known = runtime().spawn_blocking(move || {
        (systems.into_iter())
            .map(|system| {
                let arguments = emulators::arguments_for(&of, &system);
                (system, arguments)
            })
            .collect::<Vec<_>>()
    });
    window
        .spawn(cx, async move |cx| {
            let known = known.await.unwrap_or_default();
            cx.update(|window, cx| {
                let name = program_name(&program);
                let message = match known.as_slice() {
                    [(system, _)] => format!("{name} abre os jogos de {system}"),
                    systems => format!(
                        "{name} abre os jogos de {}",
                        format::count(systems.len(), "plataforma", "plataformas")
                    ),
                };
                update(cx, move |emulators| {
                    for (system, arguments) in known {
                        set_program(emulators.entry(system).or_default(), &program, arguments);
                    }
                });
                toast::success(message, window, cx);
            })
            .ok();
        })
        .detach();
}

/// The arguments of another program would mean nothing to this one. Those typed for the same one,
/// maybe an older version in another folder, are the user's, and stay.
pub fn set_program(emulator: &mut Emulator, program: &Path, known: Option<String>) {
    let is_same = emulator.program.file_name() == program.file_name();
    if !is_same || emulator.arguments.is_empty() {
        emulator.arguments = known.unwrap_or_default();
    }
    emulator.program = program.to_path_buf();
}

pub fn ask_program(
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(PathBuf, &mut Window, &mut App) + 'static,
) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Escolher emulador".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(program) = paths.into_iter().next() else {
                return;
            };
            cx.update(|window, cx| then(program, window, cx)).ok();
        })
        .detach();
}

/// Changes the emulators and keeps them in the config file.
fn update(cx: &mut App, change: impl FnOnce(&mut BTreeMap<String, Emulator>)) {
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

/// Keeps the folder typed or chosen for `system`: its games enter the library at once, and the
/// new ones every 30 minutes.
fn save_folder(system: String, input: Entity<InputState>, window: &mut Window, cx: &mut App) {
    let typed = input
        .read(cx)
        .value()
        .trim()
        .trim_matches('"')
        .trim()
        .to_owned();
    if typed.is_empty() {
        return notify_error("Escolha a pasta das ROMs.", window, cx);
    }
    let path = PathBuf::from(typed);
    let of = path.clone();
    let exists = runtime().spawn_blocking(move || of.is_dir());
    window
        .spawn(cx, async move |cx| {
            let exists = exists.await.unwrap_or(false);
            cx.update(|window, cx| {
                if !exists {
                    return notify_error("Essa pasta não existe neste computador.", window, cx);
                }
                rom_import::watch_folder(path, system, BTreeSet::new(), cx);
                input.update(cx, |input, cx| input.set_value("", window, cx));
                toast::success(
                    "Pasta salva. Os jogos dela já vão entrar na Biblioteca.",
                    window,
                    cx,
                );
                rom_import::look_again(true, cx);
            })
            .ok();
        })
        .detach();
}

/// Puts the folder the user picks in `input`, to be saved.
fn pick_folder(input: Entity<InputState>, window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Escolher pasta".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            cx.update(|window, cx| {
                let shown = folder.display().to_string();
                input.update(cx, |input, cx| input.set_value(shown, window, cx));
            })
            .ok();
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::set_program;
    use crate::config::Emulator;

    #[test]
    fn another_program_brings_its_own_arguments() {
        let known = || Some("-fullscreen".to_owned());
        let mut emulator = Emulator::default();
        set_program(&mut emulator, Path::new(r"C:\1.6\pcsx2.exe"), known());
        assert_eq!(emulator.arguments, "-fullscreen");
        emulator.arguments = "-meus".into();
        set_program(&mut emulator, Path::new(r"C:\1.7\pcsx2.exe"), known());
        assert_eq!(emulator.arguments, "-meus", "typed for this program");
        set_program(&mut emulator, Path::new(r"C:\2\pcsx2-qt.exe"), known());
        assert_eq!(emulator.arguments, "-fullscreen");
        set_program(&mut emulator, Path::new(r"C:\novo.exe"), None);
        assert_eq!(emulator.arguments, "");
    }
}
