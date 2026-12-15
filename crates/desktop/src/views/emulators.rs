//! The programs that open the games of each system, set once on this computer.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    api::runtime,
    config::Emulator,
    emulators, format,
    state::{AppState, notify_error},
    systems,
    theme::{self, TypeScale as _, color},
    toast,
    views::{
        game_form::text_input,
        game_page::{file_name, program_name},
        rom_import::RomImport,
        system_select::{SystemSelect, chosen_system, system_field, system_select},
    },
    widgets::{Soft as _, dialog_title, form_footer, open_dialog, system_icon, toggle},
};

#[derive(Default)]
pub struct Emulators {
    /// What each emulator is given, by the code of its system.
    arguments: HashMap<String, (Entity<InputState>, Subscription)>,
}

impl Emulators {
    /// One field for each emulator set, made as they appear.
    fn keep_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let emulators = AppState::get(cx).config.emulators.clone();
        self.arguments
            .retain(|code, _| emulators.contains_key(code));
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

    fn row(&self, code: &str, program: &Path, cx: &mut Context<Self>) -> Div {
        let system = systems::find(code);
        let name = system.map_or(code, |system| system.name);
        let input = self.arguments.get(code).map(|(input, _)| input.clone());
        let to_import = code.to_owned();
        let to_change = code.to_owned();
        let to_remove = code.to_owned();
        let path = program.display().to_string();
        v_flex()
            .gap_2()
            .py_3()
            .border_t_1()
            .border_color(color(theme::BORDER))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .w(px(190.))
                            .flex_none()
                            .gap_2()
                            .font_weight(FontWeight::MEDIUM)
                            .children(system.map(|system| system.icon().size_4()))
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("program-{code}")))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child(file_name(program))
                            .tooltip(move |window, cx| {
                                Tooltip::new(path.clone()).build(window, cx)
                            }),
                    )
                    .child(
                        Button::new(SharedString::from(format!("import-{code}")))
                            .small()
                            .soft()
                            .icon(IconName::FolderOpen)
                            .label("Importar ROMs…")
                            .on_click(move |_, window, cx| {
                                RomImport::open(Some(&to_import), window, cx);
                            }),
                    )
                    .child(
                        Button::new(SharedString::from(format!("change-{code}")))
                            .small()
                            .label("Trocar…")
                            .on_click(move |_, window, cx| {
                                choose_program(to_change.clone(), window, cx);
                            }),
                    )
                    .child(
                        Button::new(SharedString::from(format!("remove-{code}")))
                            .small()
                            .secondary()
                            .icon(IconName::Trash)
                            .tooltip("Remover")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let system = to_remove.clone();
                                update(cx, move |emulators| {
                                    emulators.remove(&system);
                                });
                            })),
                    ),
            )
            .children(input.map(|input| Input::new(&input).small()))
    }
}

impl Render for Emulators {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_fields(window, cx);
        let emulators = AppState::get(cx).config.emulators.clone();
        let rows: Vec<Div> = emulators
            .iter()
            .map(|(code, emulator)| self.row(code, &emulator.program, cx))
            .collect();
        v_flex()
            .gap_3()
            .child(div().text_step(theme::CAPTION).text_color(color(theme::MUTED)).child(
                "O programa que abre os jogos de cada plataforma. Escolha o .exe: dos emuladores \
                 conhecidos, o Uroboros já sabe a plataforma e os argumentos. Neles, {rom} marca \
                 onde vai o arquivo do jogo; sem ele, o arquivo vai no fim.",
            ))
            .child(
                h_flex().child(
                    Button::new("add-emulator")
                        .icon(IconName::Plus)
                        .label("Adicionar emulador…")
                        .on_click(|_, window, cx| add_program(window, cx)),
                ),
            )
            .children(rows)
    }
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
            .small()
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

/// Asks for an emulator, and then for its systems when its program does not say which.
fn add_program(window: &mut Window, cx: &mut App) {
    ask_program(window, cx, |program, window, cx| {
        let of = program.clone();
        let known = runtime().spawn_blocking(move || emulators::systems_of(&of));
        window
            .spawn(cx, async move |cx| {
                let known = known.await.unwrap_or_default();
                cx.update(|window, cx| match known.as_slice() {
                    [only] => give(program, vec![(*only).to_owned()], window, cx),
                    _ => Setup::open(program, known, window, cx),
                })
                .ok();
            })
            .detach();
    });
}

/// Asks for the program of `system`, which replaces the one it had.
pub fn choose_program(system: String, window: &mut Window, cx: &mut App) {
    ask_program(window, cx, move |program, window, cx| {
        give(program, vec![system], window, cx);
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

/// Asks what systems a program opens: some of those it is known for, or any for one not known.
struct Setup {
    program: PathBuf,
    /// Each system it is known for, and whether it will open it.
    known: Vec<(&'static str, bool)>,
    other: Option<Entity<SystemSelect>>,
}

impl Setup {
    fn open(program: PathBuf, known: Vec<&'static str>, window: &mut Window, cx: &mut App) {
        let name = SharedString::from(program_name(&program));
        let known: Vec<_> = (known.into_iter())
            // One that already has an emulator only changes when the user says so.
            .map(|system| (system, AppState::get(cx).emulator_for(system).is_none()))
            .collect();
        let other = (known.is_empty()).then(|| system_select(None, window, cx));
        let view = cx.new(|_| Self {
            program,
            known,
            other,
        });
        open_dialog(window, cx, move |dialog, _, _| {
            let (save, on_enter) = (view.clone(), view.clone());
            dialog
                .title(dialog_title("Adicionar emulador", Some(name.clone())))
                .w(theme::DIALOG_SM)
                .centered()
                .on_ok(move |_, window, cx| {
                    on_enter.update(cx, |this, cx| this.save(window, cx));
                    false
                })
                .child(view.clone())
                .footer(form_footer(None, "Adicionar", false, move |window, cx| {
                    save.update(cx, |this, cx| this.save(window, cx));
                }))
        });
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let systems: Vec<String> = match &self.other {
            Some(other) => chosen_system(other, cx).into_iter().collect(),
            None => (self.known.iter())
                .filter(|(_, is_chosen)| *is_chosen)
                .map(|(system, _)| (*system).to_owned())
                .collect(),
        };
        if systems.is_empty() {
            return notify_error("Escolha a plataforma do emulador.", window, cx);
        }
        window.close_dialog(cx);
        give(self.program.clone(), systems, window, cx);
    }
}

impl Render for Setup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = match &self.other {
            Some(_) if emulators::name_of(&self.program).is_some() => {
                "O RetroArch não tem nenhum núcleo conhecido instalado. Baixe um nele, ou escolha a \
                 plataforma e preencha os argumentos na lista."
            }
            Some(_) => {
                "O Uroboros não conhece este programa. Escolha a plataforma que ele abre; os \
                 argumentos, se precisar, ficam na lista de emuladores."
            }
            None => "Que plataformas ele vai abrir neste computador?",
        };
        let rows = (self.known.iter().enumerate()).map(|(at, &(code, is_chosen))| {
            let name = systems::find(code).map_or(code, |system| system.name);
            let current = (AppState::get(cx).emulator_for(code))
                .filter(|emulator| emulator.program != self.program)
                .map(|emulator| format!("Hoje: {}", program_name(&emulator.program)));
            h_flex()
                .justify_between()
                .gap_3()
                .child(
                    toggle(code, "", is_chosen)
                        .children(system_icon(code))
                        .child(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.known[at].1 = !is_chosen;
                            cx.notify();
                        })),
                )
                .children(current.map(|current| {
                    div()
                        .truncate()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(current)
                }))
        });
        v_flex()
            .pt_2()
            .gap_4()
            .child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child(about),
            )
            .children(self.other.as_ref().map(system_field))
            .child(v_flex().gap_1().children(rows))
    }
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
