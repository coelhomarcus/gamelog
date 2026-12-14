//! "Como abrir": how this computer starts a game, how it starts, and the shortcut that starts it from
//! the desktop. All of it stays on this computer.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    switch::Switch,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameInput, Platform};

use crate::{
    api::runtime,
    config::{Emulator, IconSource, Launch},
    emulators, format,
    images::{self, ImageSize},
    launcher,
    state::{AppState, SettingsTab, notify_error, put_on_desktop},
    theme::{self, color},
    toast,
    views::{
        artwork_picker::ArtworkPicker,
        emulators::{ask_program, set_program},
        game_page::{file_name, program_name},
    },
    widgets::{form_footer, open_form_dialog, platform_icon},
};

/// Pictures that can become the icon of a shortcut, and files that already are one.
const ICON_FILES: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "ico", "exe"];
const PREVIEW: Pixels = px(64.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Steam,
    /// A program or a shortcut.
    Program,
    /// The file an emulator opens.
    File,
}

pub struct LaunchDialog {
    game_id: i64,
    game: GameInput,
    /// As the dialog opened, to tell whether anything changed.
    opened: Launch,
    mode: Mode,
    path: Entity<InputState>,
    /// The program of an emulator for this game alone, and what it is given.
    emulator: Option<PathBuf>,
    emulator_arguments: Entity<InputState>,
    arguments: Entity<InputState>,
    folder: Entity<InputState>,
    as_admin: bool,
    minimize: bool,
    icon: Option<IconSource>,
    _subscriptions: Vec<Subscription>,
}

impl LaunchDialog {
    pub fn open(game_id: i64, window: &mut Window, cx: &mut App) {
        let state = AppState::get(cx);
        let Some(game) = state.game(game_id) else {
            return;
        };
        let game = game.data.clone();
        let launch = (state.config.launches.get(&game_id))
            .cloned()
            .unwrap_or_default();
        let title = SharedString::from(game.title.clone());
        let view = cx.new(|cx| Self::new(game_id, game, launch, window, cx));
        let dirty = view.clone();
        open_form_dialog(
            window,
            cx,
            move |cx| dirty.read(cx).is_dirty(cx),
            move |dialog, _, _| {
                let save = view.clone();
                dialog
                    .title(
                        v_flex().child("Como abrir").child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(color(theme::MUTED))
                                .child(title.clone()),
                        ),
                    )
                    .w(theme::DIALOG_MD)
                    .centered()
                    .child(view.clone())
                    .footer(form_footer(None, "Salvar", false, move |window, cx| {
                        save.update(cx, |dialog, cx| dialog.save(window, cx));
                    }))
            },
        );
    }

    fn new(
        game_id: i64,
        game: GameInput,
        launch: Launch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text =
            |value: String, placeholder: &str, window: &mut Window, cx: &mut Context<Self>| {
                let placeholder = SharedString::from(placeholder.to_owned());
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(value)
                })
            };
        let shown = |path: &Option<PathBuf>| {
            path.as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        };
        let path = text(shown(&launch.path), r"C:\Jogos\...", window, cx);
        let arguments = text(launch.arguments.clone(), "-windowed -nointro", window, cx);
        let own = launch.emulator.clone().unwrap_or_default();
        let emulator_arguments = text(own.arguments, "Argumentos (opcional)", window, cx);
        let folder = text(shown(&launch.folder), "A pasta do programa", window, cx);
        // What is below the fields follows what they hold.
        let redraw =
            |_: &mut Self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            };
        let subscriptions = vec![cx.subscribe(&path, redraw), cx.subscribe(&folder, redraw)];
        Self {
            game_id,
            game,
            mode: match &launch.path {
                // A game Steam has nothing to do with is opened some other way.
                None if AppState::get(cx).steam_app_of(game_id).is_none() => Mode::Program,
                None => Mode::Steam,
                Some(path) if launcher::is_program(path) => Mode::Program,
                Some(_) => Mode::File,
            },
            path,
            emulator: launch.emulator.as_ref().map(|own| own.program.clone()),
            emulator_arguments,
            arguments,
            folder,
            as_admin: launch.as_admin,
            minimize: launch.minimize,
            icon: launch.icon.clone(),
            opened: launch,
            _subscriptions: subscriptions,
        }
    }

    /// A path as typed. Explorer's "Copiar como caminho" puts quotes around it.
    fn typed_path(input: &Entity<InputState>, cx: &App) -> Option<PathBuf> {
        let value = input.read(cx).value();
        let value = value.trim().trim_matches('"').trim();
        (!value.is_empty()).then(|| PathBuf::from(value))
    }

    /// What the fields say, as it would be kept.
    fn launch(&self, cx: &App) -> Launch {
        let starts_program = self.mode != Mode::Steam;
        Launch {
            path: match starts_program {
                true => Self::typed_path(&self.path, cx),
                false => None,
            },
            emulator: (self.emulator.clone())
                .filter(|_| self.mode == Mode::File)
                .map(|program| Emulator {
                    program,
                    arguments: (self.emulator_arguments.read(cx).value().trim()).to_owned(),
                }),
            arguments: match starts_program {
                true => self.arguments.read(cx).value().trim().to_owned(),
                false => String::new(),
            },
            folder: Self::typed_path(&self.folder, cx).filter(|_| starts_program),
            as_admin: self.as_admin && starts_program,
            minimize: self.minimize,
            icon: self.icon.clone(),
        }
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.launch(cx) != self.opened
    }

    /// What is wrong with the fields, in words, before anything is kept.
    fn problem(&self, launch: &Launch) -> Option<&'static str> {
        let path = launch.path.as_deref();
        match self.mode {
            Mode::Steam => None,
            Mode::Program => match path {
                Some(path) if launcher::is_program(path) => None,
                Some(_) => Some("Esse arquivo não é um programa. Para uma ROM, escolha Emulador."),
                None => Some("Escolha o programa ou o atalho que abre o jogo."),
            },
            Mode::File => match path {
                Some(path) if launcher::is_program(path) => {
                    Some("Esse arquivo é um programa. Para abri-lo direto, escolha Programa.")
                }
                Some(_) => None,
                None => Some("Escolha o arquivo do jogo que o emulador abre."),
            },
        }
    }

    /// Keeps what the fields say. Answers whether it could.
    fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let launch = self.launch(cx);
        if let Some(problem) = self.problem(&launch) {
            notify_error(problem, window, cx);
            return false;
        }
        let id = self.game_id;
        let kept = launch.clone();
        let saved = AppState::global(cx).update(cx, |state, cx| state.set_launch(id, kept, cx));
        match saved {
            Ok(()) => {
                self.opened = launch;
                true
            }
            Err(error) => {
                notify_error(format!("Não foi possível salvar: {error}"), window, cx);
                false
            }
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keep(window, cx) {
            window.close_dialog(cx);
            toast::success(format!("Como abrir {} salvo", self.game.title), window, cx);
        }
    }

    fn choose(
        &self,
        folder: bool,
        set: fn(&mut Self, PathBuf, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some("Escolher".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                set(this, path, window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // A program chosen under "Emulador", or a ROM under "Programa", says which it is.
        if self.mode != Mode::Steam {
            self.mode = match launcher::is_program(&path) {
                true => Mode::Program,
                false => Mode::File,
            };
        }
        let shown = path.display().to_string();
        self.path
            .update(cx, |input, cx| input.set_value(shown, window, cx));
    }

    fn set_folder(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let shown = path.display().to_string();
        self.folder
            .update(cx, |input, cx| input.set_value(shown, window, cx));
    }

    /// Asks for an emulator for this game alone, with what it is known to need for its system.
    fn choose_emulator(&self, window: &mut Window, cx: &mut Context<Self>) {
        let system = self.game.platform.clone().unwrap_or_default();
        let view = cx.entity().downgrade();
        ask_program(window, cx, move |program, window, cx| {
            let of = program.clone();
            let known = runtime().spawn_blocking(move || emulators::arguments_for(&of, &system));
            window
                .spawn(cx, async move |cx| {
                    let known = known.await.ok().flatten();
                    view.update_in(cx, |this, window, cx| {
                        let mut own = Emulator {
                            program: this.emulator.take().unwrap_or_default(),
                            arguments: this.emulator_arguments.read(cx).value().to_string(),
                        };
                        set_program(&mut own, &program, known);
                        this.emulator = Some(own.program);
                        this.emulator_arguments.update(cx, |input, cx| {
                            input.set_value(own.arguments, window, cx);
                        });
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
        });
    }

    fn set_icon_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !has_extension(&path, &ICON_FILES) {
            return notify_error(
                "Escolha uma imagem (PNG, JPG, WebP), um ícone ou um programa.",
                window,
                cx,
            );
        }
        self.icon = Some(IconSource::File(path));
    }

    /// The three ways a game opens, side by side.
    fn modes(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let steam = match state.installed_of(self.game_id) {
            Some(installed) => format!("Instalado · {}", format::bytes(installed.size)),
            None => "Não instalado pela Steam".to_owned(),
        };
        let options = [
            (Mode::Steam, platform_icon(Platform::Steam), "Steam", steam),
            (
                Mode::Program,
                Icon::new(IconName::Play),
                "Programa",
                "Um .exe ou um atalho".to_owned(),
            ),
            (
                Mode::File,
                Icon::new(IconName::Gamepad2),
                "Emulador",
                "A ROM ou a ISO do jogo".to_owned(),
            ),
        ];
        h_flex()
            .gap_3()
            .children(options.into_iter().map(|(mode, icon, title, about)| {
                let selected = self.mode == mode;
                h_flex()
                    .id(title)
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .p_3()
                    .rounded(theme::RADIUS_LG)
                    .border_1()
                    .border_color(color(if selected {
                        theme::PRIMARY
                    } else {
                        theme::BORDER
                    }))
                    .when(selected, |this| this.bg(color(theme::PRIMARY).opacity(0.1)))
                    .cursor_pointer()
                    .hover(|this| this.border_color(color(theme::PRIMARY)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.mode = mode;
                        cx.notify();
                    }))
                    .child(icon.size_5().flex_none().text_color(color(if selected {
                        theme::PRIMARY
                    } else {
                        theme::MUTED
                    })))
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(theme::STRONG))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(color(theme::MUTED))
                                    .child(about),
                            ),
                    )
            }))
    }

    /// The file to open, and what will open it.
    fn file(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (label, hint) = match self.mode {
            Mode::Steam => return None,
            Mode::Program => (
                "Programa ou atalho",
                Some("O Uroboros abre esse programa e mede o tempo enquanto ele roda.".to_owned()),
            ),
            Mode::File => ("Arquivo do jogo", None),
        };
        let emulator = (self.mode == Mode::File).then(|| self.emulator(cx));
        Some(
            labelled(label)
                .child(
                    h_flex()
                        .gap_2()
                        .child(Input::new(&self.path).cleanable(true).flex_1())
                        .child(Button::new("choose-path").label("Escolher…").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.choose(false, Self::set_path, window, cx);
                            }),
                        )),
                )
                .children(hint.map(note))
                .children(emulator),
        )
    }

    /// What opens the file: the emulator of the system, or one of this game alone.
    fn emulator(&self, cx: &mut Context<Self>) -> Div {
        let system = (self.game.platform.clone()).filter(|system| !system.trim().is_empty());
        let shared = (system.as_deref())
            .and_then(|system| AppState::get(cx).emulator_for(system))
            .map(|emulator| program_name(&emulator.program));
        let opens = |text: String| {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .text_color(color(theme::MUTED))
                .child(
                    Icon::new(IconName::CircleCheck)
                        .size_3p5()
                        .flex_none()
                        .text_color(color(theme::SUCCESS)),
                )
                .child(div().min_w_0().child(text))
        };
        let line = match (&self.emulator, shared, &system) {
            (Some(own), ..) => opens(format!("Abre no {}, só este jogo.", program_name(own))),
            (None, Some(shared), Some(system)) => {
                opens(format!("Abre no {shared}, o emulador de {system}."))
            }
            (None, _, Some(system)) => {
                self.missing_emulator(format!("Falta definir o emulador de {system}."), cx)
            }
            (None, _, None) => self.missing_emulator(
                "Defina a plataforma do jogo em Editar, para saber qual emulador o abre."
                    .to_owned(),
                cx,
            ),
        };
        let has_own = self.emulator.is_some();
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(line)
                    .when(has_own, |this| {
                        this.child(
                            Button::new("shared-emulator")
                                .ghost()
                                .xsmall()
                                .label("Usar o da plataforma")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.emulator = None;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("own-emulator")
                            .ghost()
                            .xsmall()
                            .label(match has_own {
                                true => "Trocar…",
                                false => "Usar outro neste jogo…",
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_emulator(window, cx);
                            })),
                    ),
            )
            .when(has_own, |this| {
                this.child(
                    labelled("Argumentos do emulador")
                        .child(Input::new(&self.emulator_arguments).cleanable(true))
                        .child(note(
                            "{rom} marca onde vai o arquivo do jogo; sem ele, o arquivo vai no fim.",
                        )),
                )
            })
    }

    fn missing_emulator(&self, problem: String, cx: &mut Context<Self>) -> Div {
        h_flex()
            .gap_2()
            .text_color(color(theme::GOLD))
            .child(Icon::new(IconName::TriangleAlert).size_3p5())
            .child(problem)
            .child(
                Button::new("emulators")
                    .ghost()
                    .xsmall()
                    .label("Configurar emuladores")
                    .on_click(cx.listener(|_, _, window, cx| {
                        window.close_dialog(cx);
                        AppState::open_settings(SettingsTab::Games, cx);
                    })),
            )
    }

    /// What the program is given and where it starts. A shortcut keeps its own.
    fn startup(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.mode == Mode::Steam {
            return None;
        }
        let path = Self::typed_path(&self.path, cx);
        if path.as_deref().is_some_and(launcher::is_shortcut) {
            return Some(block("Inicialização").child(note(
                "Um atalho já guarda os argumentos, a pasta e se abre como administrador: \
                     mude-os nas propriedades dele.",
            )));
        }
        let program_folder = match self.mode {
            Mode::Program => path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
            _ => {
                let state = AppState::get(cx);
                let system = self.game.platform.as_deref();
                let shared = || state.emulator_for(system?).map(|shared| &shared.program);
                (self.emulator.as_ref().or_else(shared))
                    .and_then(|program| program.parent().map(Path::to_path_buf))
            }
        };
        let arguments_hint = match self.mode {
            Mode::File => "Só deste jogo. Vão depois dos argumentos do emulador.",
            _ => "Do jeito que o programa espera, com aspas se preciso.",
        };
        let folder_hint = match &program_folder {
            Some(folder) => format!("Vazio, começa em {}.", folder.display()),
            None => "Vazio, começa na pasta do programa.".to_owned(),
        };
        let as_admin = self.as_admin;
        Some(
            block("Inicialização")
                .child(
                    labelled("Argumentos")
                        .child(Input::new(&self.arguments).cleanable(true))
                        .child(note(arguments_hint)),
                )
                .child(
                    labelled("Iniciar em")
                        .child(
                            h_flex()
                                .gap_2()
                                .child(Input::new(&self.folder).cleanable(true).flex_1())
                                .child(
                                    Button::new("choose-folder")
                                        .label("Escolher pasta…")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.choose(true, Self::set_folder, window, cx);
                                        })),
                                ),
                        )
                        .child(note(folder_hint)),
                )
                .child(switch_row(
                    "Executar como administrador",
                    "O Windows pede permissão toda vez que o jogo abre.",
                    Switch::new("as-admin")
                        .checked(as_admin)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.as_admin = *checked;
                            cx.notify();
                        })),
                )),
        )
    }

    fn playing(&self, cx: &mut Context<Self>) -> Div {
        block("Ao jogar").child(switch_row(
            "Minimizar o Uroboros",
            "A janela sai da frente quando o jogo abre e volta quando ele fecha. O tempo jogado \
             continua sendo medido.",
            Switch::new("minimize")
                .checked(self.minimize)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    this.minimize = *checked;
                    cx.notify();
                })),
        ))
    }

    /// The icon of the shortcut on the desktop, and the button that puts it there.
    fn shortcut(&self, cx: &mut Context<Self>) -> Div {
        let (preview, about) = match &self.icon {
            None => (
                None,
                "Automático: o primeiro ícone do SteamGridDB ou, sem nenhum, a capa.".to_owned(),
            ),
            Some(IconSource::Url(url)) => (
                images::load(url, ImageSize::Thumb, cx).map(img),
                "Escolhido no SteamGridDB.".to_owned(),
            ),
            Some(IconSource::File(path)) => (
                (!launcher::is_icon(path)).then(|| img(path.clone())),
                format!("Do arquivo {}.", file_name(path)),
            ),
        };
        let preview = div()
            .flex_none()
            .size(PREVIEW)
            .p_1p5()
            .rounded(theme::RADIUS_LG)
            .bg(color(theme::RAISED))
            .flex()
            .items_center()
            .justify_center()
            .child(match preview {
                Some(image) => image
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
                None => Icon::new(IconName::Image)
                    .size_6()
                    .text_color(color(theme::MUTED))
                    .into_any_element(),
            });
        let game_id = self.game_id;
        let game = self.game.clone();
        let view = cx.entity().downgrade();
        let can_play = AppState::get(cx).can_play(game_id);
        block("Atalho na área de trabalho")
            .child(note(
                "Abre o jogo pelo Uroboros, que mede o tempo jogado. Fica com o ícone escolhido aqui.",
            ))
            .child(
                h_flex()
                    .gap_4()
                    .child(preview)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(div().text_sm().text_color(color(theme::TEXT)).child(about))
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        Button::new("icon-search")
                                            .small()
                                            .icon(IconName::Search)
                                            .label("Buscar no SteamGridDB")
                                            .on_click(move |_, window, cx| {
                                                let view = view.clone();
                                                ArtworkPicker::open_icons(
                                                    game.clone(),
                                                    move |url, _, cx| {
                                                        view.update(cx, |this, cx| {
                                                            this.icon = Some(IconSource::Url(url));
                                                            cx.notify();
                                                        })
                                                        .ok();
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            }),
                                    )
                                    .child(
                                        Button::new("icon-file")
                                            .small()
                                            .icon(IconName::Image)
                                            .label("Escolher arquivo…")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.choose(false, Self::set_icon_file, window, cx);
                                            })),
                                    )
                                    .when(self.icon.is_some(), |this| {
                                        this.child(
                                            Button::new("icon-auto")
                                                .small()
                                                .ghost()
                                                .label("Automático")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.icon = None;
                                                    cx.notify();
                                                })),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        Button::new("put-on-desktop")
                            .icon(IconName::MonitorDown)
                            .label("Criar atalho")
                            .disabled(!can_play && self.mode == Mode::Steam)
                            .tooltip("Salva como abrir e põe o atalho na área de trabalho")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.keep(window, cx) {
                                    put_on_desktop(game_id, window, cx);
                                }
                            })),
                    ),
            )
    }
}

impl Render for LaunchDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let blocks = [
            Some(
                block("Como o jogo abre")
                    .child(self.modes(cx))
                    .children(self.file(cx)),
            ),
            self.startup(cx),
            Some(self.playing(cx)),
            Some(self.shortcut(cx)),
        ];
        // A line between each two.
        let mut parts = Vec::new();
        for block in blocks.into_iter().flatten() {
            if !parts.is_empty() {
                parts.push(div().h(theme::HAIRLINE).bg(color(theme::BORDER)));
            }
            parts.push(block);
        }
        v_flex().pt_2().gap_5().children(parts)
    }
}

/// A part of the dialog.
fn block(title: &'static str) -> Div {
    v_flex().gap_3().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(theme::STRONG))
            .child(title),
    )
}

fn labelled(label: &'static str) -> Div {
    v_flex()
        .gap_1p5()
        .child(div().text_sm().text_color(color(theme::MUTED)).child(label))
}

fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(color(theme::MUTED))
        .child(text.into())
}

fn switch_row(title: &'static str, about: &'static str, control: Switch) -> Div {
    h_flex()
        .justify_between()
        .gap_6()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().text_color(color(theme::TEXT)).child(title))
                .child(note(about)),
        )
        .child(div().flex_none().child(control))
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extensions
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}
