//! The programs that open the games of each system, set once on this computer.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    config::Emulator,
    state::{AppState, notify_error},
    systems,
    theme::{self, color},
    views::{
        game_form::text_input,
        game_page::file_name,
        system_select::{SystemSelect, chosen_system, system_field, system_select},
    },
};

pub struct Emulators {
    /// The system of the next emulator to add.
    system: Entity<SystemSelect>,
    /// What each emulator is given, by the code of its system.
    arguments: HashMap<String, (Entity<InputState>, Subscription)>,
}

impl Emulators {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            system: system_select(None, window, cx),
            arguments: HashMap::new(),
        }
    }

    /// One field for each emulator set, made as they appear.
    fn keep_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let emulators = AppState::get(cx).config.emulators.clone();
        self.arguments
            .retain(|code, _| emulators.contains_key(code));
        for (code, emulator) in emulators {
            if self.arguments.contains_key(&code) {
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

    /// Asks for the program of `system`, which replaces the one it had.
    fn choose_program(system: String, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Escolher emulador".into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(program) = paths.into_iter().next() else {
                return;
            };
            cx.update(|_, cx| {
                update(cx, move |emulators| {
                    emulators.entry(system).or_default().program = program;
                });
            })
            .ok();
        })
        .detach();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match chosen_system(&self.system, cx) {
            Some(system) => Self::choose_program(system, window, cx),
            None => notify_error("Escolha a plataforma do emulador.", window, cx),
        }
    }

    fn row(&self, code: &str, program: &Path, cx: &mut Context<Self>) -> Div {
        let system = systems::find(code);
        let name = system.map_or(code, |system| system.name);
        let input = self.arguments.get(code).map(|(input, _)| input.clone());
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
                            .text_sm()
                            .text_color(color(theme::MUTED))
                            .child(file_name(program))
                            .tooltip(move |window, cx| {
                                Tooltip::new(path.clone()).build(window, cx)
                            }),
                    )
                    .child(
                        Button::new(SharedString::from(format!("change-{code}")))
                            .small()
                            .label("Trocar…")
                            .on_click(cx.listener(move |_, _, window, cx| {
                                Self::choose_program(to_change.clone(), window, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("remove-{code}")))
                            .small()
                            .ghost()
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
            .child(div().text_sm().text_color(color(theme::MUTED)).child(
                "O programa que abre os jogos de cada plataforma. Em cada jogo, \
                         escolha a ROM ou ISO em Editar jogo › Como abrir. Nos argumentos, \
                         {rom} marca onde vai o arquivo; sem ele, o arquivo vai no fim.",
            ))
            .child(
                h_flex()
                    .items_end()
                    .gap_2()
                    .child(system_field(&self.system).flex_1())
                    .child(
                        Button::new("add-emulator")
                            .icon(Icon::new(IconName::Plus))
                            .label("Escolher emulador…")
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    ),
            )
            .children(rows)
    }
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
