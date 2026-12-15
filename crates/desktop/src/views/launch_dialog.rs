//! "Inicialização": how this computer starts a game, in tabs: what opens it, the options of its
//! emulator, its arguments and folder, and the shortcut that starts it from the desktop. All of it
//! stays on this computer.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, WindowExt as _,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    switch::Switch,
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameInput, Platform};

use crate::{
    config::{Emulator, IconSource, Launch},
    emulators::{self, SUPPORTED, Supported},
    format,
    images::{self, ImageSize},
    launcher,
    state::{AppState, notify_error, put_on_desktop},
    systems,
    theme::{self, TypeScale as _, color},
    toast,
    views::{
        artwork_picker::ArtworkPicker,
        emulators::{choose as choose_emulator_program, emulator_options},
        game_page::file_name,
    },
    widgets::{Soft as _, dialog_title, form_footer, open_form_dialog, platform_icon},
};

/// Pictures that can become the icon of a shortcut, and files that already are one.
const ICON_FILES: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "ico", "exe"];
const PREVIEW: Pixels = px(64.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Emulator,
    Advanced,
    Shortcut,
}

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
    page: Page,
    path: Entity<InputState>,
    /// The program of an emulator for this game alone, and what it is given.
    emulator: Option<PathBuf>,
    emulator_arguments: Entity<InputState>,
    /// What the emulator of the system is given for this game alone, chosen in its options.
    shared_arguments: Option<String>,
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
                    .title(dialog_title("Inicialização", Some(title.clone())))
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
        let arguments = text(launch.arguments.clone(), "Opcional", window, cx);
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
        let subscriptions = vec![
            cx.subscribe(&path, redraw),
            cx.subscribe(&folder, redraw),
            cx.subscribe(&arguments, redraw),
            cx.subscribe(&emulator_arguments, redraw),
        ];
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
            page: Page::General,
            path,
            emulator: launch.emulator.as_ref().map(|own| own.program.clone()),
            emulator_arguments,
            shared_arguments: launch.emulator_arguments.clone(),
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
            emulator_arguments: (self.shared_arguments.clone())
                .filter(|_| self.mode == Mode::File && self.emulator.is_none()),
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
            toast::success(
                format!("Inicialização de {} salva", self.game.title),
                window,
                cx,
            );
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
                                    .text_step(theme::CAPTION)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(theme::STRONG))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_step(theme::LABEL)
                                    .text_color(color(theme::MUTED))
                                    .child(about),
                            ),
                    )
            }))
    }

    /// The file to open: a program, or the game an emulator opens.
    fn file(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (label, hint) = match self.mode {
            Mode::Steam => return None,
            Mode::Program => (
                "Programa ou atalho",
                Some("O Uroboros abre esse programa e mede o tempo enquanto ele roda."),
            ),
            Mode::File => ("Arquivo do jogo", None),
        };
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
                .children(hint.map(note)),
        )
    }

    /// The supported emulators side by side, the one that opens the game chosen.
    fn emulators(&self, cx: &mut Context<Self>) -> Div {
        let chosen = (self.emulator_program(cx).as_deref()).and_then(emulators::supported);
        let state = AppState::get(cx);
        let system = self.game.platform.clone().unwrap_or_default();
        let cards = SUPPORTED.iter().enumerate().map(|(at, emulator)| {
            let is_chosen = chosen.is_some_and(|chosen| chosen.name == emulator.name);
            let systems: Vec<&str> = (emulator.systems.iter())
                .map(|code| systems::find(code).map_or(*code, |system| system.name))
                .collect();
            let about = match program_of(emulator, &system, state) {
                Some(_) => systems.join(", "),
                None => "Falta escolher o programa".to_owned(),
            };
            h_flex()
                .id(("emulator", at))
                .flex_1()
                .min_w(px(200.))
                .gap_3()
                .p_3()
                .rounded(theme::RADIUS_LG)
                .border_1()
                .border_color(color(if is_chosen {
                    theme::PRIMARY
                } else {
                    theme::BORDER
                }))
                .when(is_chosen, |this| {
                    this.bg(color(theme::PRIMARY).opacity(0.1))
                })
                .cursor_pointer()
                .hover(|this| this.border_color(color(theme::PRIMARY)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.use_emulator(emulator, window, cx);
                }))
                .child(emulator.logo.tile(px(32.)))
                .child(
                    v_flex()
                        .min_w_0()
                        .child(
                            div()
                                .text_step(theme::CAPTION)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(emulator.name),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_step(theme::LABEL)
                                .text_color(color(theme::MUTED))
                                .child(about),
                        ),
                )
        });
        let problem = match chosen {
            Some(_) => None,
            None if self.emulator_program(cx).is_some() => Some(
                "Este jogo abre num programa que o Uroboros não suporta. Escolha um emulador acima.",
            ),
            None => Some("Escolha o emulador que abre este jogo."),
        };
        labelled("Emulador")
            .child(h_flex().flex_wrap().gap_3().children(cards))
            .children(problem.map(warning))
    }

    /// Makes `emulator` open this game: that of its system when it is the one, else the program it
    /// has on this computer. One not set up yet asks for its program first.
    fn use_emulator(
        &mut self,
        emulator: &'static Supported,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let system = self.game.platform.clone().unwrap_or_default();
        let state = AppState::get(cx);
        let is_systems = (state.emulator_for(&system))
            .is_some_and(|set| emulators::name_of(&set.program) == Some(emulator.name));
        if is_systems {
            self.emulator = None;
        } else if let Some(program) = program_of(emulator, &system, state) {
            let arguments = emulators::arguments_for(&program, &system)
                .unwrap_or_else(|| emulator.arguments.to_owned());
            self.emulator = Some(program);
            self.emulator_arguments
                .update(cx, |input, cx| input.set_value(arguments, window, cx));
        } else {
            let system = emulator.opens(&system).then_some(system);
            choose_emulator_program(emulator, system, window, cx);
        }
        cx.notify();
    }

    /// The program that opens the file: this game's own emulator, or that of its system.
    fn emulator_program(&self, cx: &App) -> Option<PathBuf> {
        if let Some(own) = &self.emulator {
            return Some(own.clone());
        }
        let system = self.game.platform.as_deref()?;
        Some(AppState::get(cx).emulator_for(system)?.program.clone())
    }

    /// The tab of the emulator: its options for this game.
    fn emulator_page(&self, cx: &mut Context<Self>) -> Div {
        if self.emulator_program(cx).is_none() {
            return v_flex().child(note(
                "Escolha o emulador em Geral para ver as opções dele aqui.",
            ));
        }
        self.options(cx).unwrap_or_else(|| {
            v_flex().child(note(
                "O Uroboros não conhece as opções deste programa. Os argumentos dele ficam em \
                 Avançado.",
            ))
        })
    }
    /// What the user may choose about how the emulator starts this game, when its options are
    /// known. With the emulator of the system, choosing makes them this game's own.
    fn options(&self, cx: &mut Context<Self>) -> Option<Div> {
        let view = cx.entity().downgrade();
        let (program, arguments, is_own) = match &self.emulator {
            Some(own) => (
                own.clone(),
                self.emulator_arguments.read(cx).value().to_string(),
                true,
            ),
            None => {
                let system = self.game.platform.as_deref()?;
                let shared = AppState::get(cx).emulator_for(system)?;
                let arguments =
                    (self.shared_arguments.clone()).unwrap_or_else(|| shared.arguments.clone());
                (shared.program.clone(), arguments, false)
            }
        };
        let options = emulator_options(
            "game",
            &program,
            &arguments,
            move |arguments, window, cx| {
                view.update(cx, |this, cx| {
                    match is_own {
                        true => this.emulator_arguments.update(cx, |input, cx| {
                            input.set_value(arguments, window, cx);
                        }),
                        false => this.shared_arguments = Some(arguments),
                    }
                    cx.notify();
                })
                .ok();
            },
        )?;
        let has_shared = !is_own && self.shared_arguments.is_some();
        let unknown = unknown_options(&program, &arguments);
        Some(
            v_flex()
                .gap_3()
                .pt_2()
                .when(!is_own, |this| {
                    this.child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().child(note(match has_shared {
                                true => "Só deste jogo. Os outros seguem as do emulador.",
                                false => {
                                    "As mesmas de todos os jogos, em Configurações > Emuladores. \
                                     Mudar aqui vale só para este."
                                }
                            })))
                            .when(has_shared, |this| {
                                this.child(
                                    Button::new("shared-options")
                                        .soft()
                                        .label("Usar as do emulador")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.shared_arguments = None;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                })
                .child(options)
                .children(unknown),
        )
    }

    /// What few games need: what the program is given, where it starts, its rights and the window
    /// of Uroboros while it runs.
    fn advanced(&self, cx: &mut Context<Self>) -> Div {
        let path = Self::typed_path(&self.path, cx);
        let is_shortcut = path.as_deref().is_some_and(launcher::is_shortcut);
        let page = v_flex().gap_5();
        let page = match self.mode {
            Mode::Steam => page,
            Mode::Program if is_shortcut => page.child(note(
                "Um atalho já guarda os argumentos, a pasta e se abre como administrador: mude-os \
                 nas propriedades dele.",
            )),
            Mode::Program => {
                let folder_hint = match path.as_deref().and_then(Path::parent) {
                    Some(folder) => format!(
                        "Vazia, é {}, como a maioria dos jogos espera.",
                        folder.display()
                    ),
                    None => {
                        "Vazia, é a pasta do programa, como a maioria dos jogos espera.".to_owned()
                    }
                };
                let as_admin = self.as_admin;
                page.child(
                    labelled("Argumentos")
                        .child(Input::new(&self.arguments).cleanable(true))
                        .child(note(
                            "Do jeito que o programa espera, com aspas se preciso.",
                        )),
                )
                .child(
                    labelled("Pasta de trabalho")
                        .child(
                            h_flex()
                                .gap_2()
                                .child(Input::new(&self.folder).cleanable(true).flex_1())
                                .child(Button::new("choose-folder").label("Escolher…").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.choose(true, Self::set_folder, window, cx);
                                    }),
                                )),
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
                ))
            }
            Mode::File => {
                let program = self.emulator_program(cx);
                let typed = self.arguments.read(cx).value().to_string();
                let unknown =
                    (program.as_deref()).and_then(|program| unknown_options(program, &typed));
                let own = (program.as_deref())
                    .filter(|_| self.emulator.is_some())
                    .map(|program| {
                        let arguments = self.emulator_arguments.read(cx).value().to_string();
                        labelled("Argumentos do emulador")
                        .child(Input::new(&self.emulator_arguments).cleanable(true))
                        .child(note(
                            "Os que as opções escrevem. {rom} marca onde vai o arquivo do jogo.",
                        ))
                        .children(unknown_options(program, &arguments))
                    });
                page.child(
                    labelled("Argumentos extras")
                        .child(Input::new(&self.arguments).cleanable(true))
                        .child(note(
                            "Só para este jogo, além das opções do emulador. Quase nunca é preciso.",
                        ))
                        .children(unknown),
                )
                .children(own)
            }
        };
        page.child(switch_row(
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
                            .child(div().text_step(theme::CAPTION).text_color(color(theme::TEXT)).child(about))
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        Button::new("icon-search")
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
                                            .icon(IconName::Image)
                                            .label("Escolher arquivo…")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.choose(false, Self::set_icon_file, window, cx);
                                            })),
                                    )
                                    .when(self.icon.is_some(), |this| {
                                        this.child(
                                            Button::new("icon-auto")
                                                .soft()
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

impl LaunchDialog {
    /// The tabs this game has: the emulator's only for a file, the folder's only for a program.
    fn pages(&self, cx: &App) -> Vec<(Page, SharedString)> {
        let emulator = (self.mode == Mode::File).then(|| {
            let name = (self.emulator_program(cx).as_deref()).and_then(emulators::name_of);
            let label = name.map_or("Opções".to_owned(), |name| format!("Opções do {name}"));
            (Page::Emulator, SharedString::from(label))
        });
        let advanced = Some((Page::Advanced, "Avançado".into()));
        [Some((Page::General, "Geral".into()))]
            .into_iter()
            .chain([emulator, advanced, Some((Page::Shortcut, "Atalho".into()))])
            .flatten()
            .collect()
    }

    fn general(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_5()
            .child(block("Como o jogo abre").child(self.modes(cx)))
            .when(self.mode == Mode::File, |this| {
                this.child(self.emulators(cx))
            })
            .children(self.file(cx))
    }
}

impl Render for LaunchDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pages = self.pages(cx);
        // A tab that left, as when the game stops opening in an emulator, gives way to the first.
        let selected = (pages.iter())
            .position(|(page, _)| *page == self.page)
            .unwrap_or(0);
        let page = pages.get(selected).map_or(Page::General, |(page, _)| *page);
        let order: Vec<Page> = pages.iter().map(|(page, _)| *page).collect();
        let tabs = TabBar::new("launch-pages")
            .underline()
            .selected_index(selected)
            .children(pages.into_iter().map(|(_, label)| Tab::new().label(label)))
            .on_click(cx.listener(move |this, index: &usize, _, cx| {
                if let Some(page) = order.get(*index) {
                    this.page = *page;
                    cx.notify();
                }
            }));
        let content = match page {
            Page::General => self.general(cx),
            Page::Emulator => self.emulator_page(cx),
            Page::Advanced => self.advanced(cx),
            Page::Shortcut => self.shortcut(cx),
        };
        v_flex()
            .pt_1()
            .gap_5()
            .child(tabs)
            // Every tab as tall as the tallest is short, so the dialog does not jump between them.
            .child(content.min_h(px(360.)))
    }
}

/// A part of the dialog.
fn block(title: &'static str) -> Div {
    v_flex().gap_3().child(
        div()
            .text_step(theme::CAPTION)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(theme::STRONG))
            .child(title),
    )
}

fn labelled(label: &'static str) -> Div {
    v_flex().gap_1p5().child(
        div()
            .text_step(theme::CAPTION)
            .text_color(color(theme::MUTED))
            .child(label),
    )
}

fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_step(theme::LABEL)
        .text_color(color(theme::MUTED))
        .child(text.into())
}

/// Where `emulator` is on this computer: the program of `system` when it is this emulator, else any
/// program set up as it.
fn program_of(emulator: &Supported, system: &str, state: &AppState) -> Option<PathBuf> {
    let is_it = |program: &Path| emulators::name_of(program) == Some(emulator.name);
    let of_system = state.emulator_for(system).map(|set| &set.program);
    (of_system.filter(|program| is_it(program)))
        .or_else(|| {
            (state.config.emulators.values())
                .map(|set| &set.program)
                .find(|program| is_it(program))
        })
        .cloned()
}

fn warning(text: &'static str) -> Div {
    h_flex()
        .gap_1p5()
        .text_step(theme::LABEL)
        .text_color(color(theme::GOLD))
        .child(Icon::new(IconName::TriangleAlert).size_3p5().flex_none())
        .child(text)
}

fn switch_row(title: &'static str, about: &'static str, control: Switch) -> Div {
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
                        .child(title),
                )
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

/// A warning for the options of `arguments` that `program` would stop at, if any.
fn unknown_options(program: &Path, arguments: &str) -> Option<Div> {
    let unknown = emulators::unknown_options(program, arguments);
    if unknown.is_empty() {
        return None;
    }
    let name = emulators::name_of(program).unwrap_or("emulador");
    let take_out = match unknown.len() {
        1 => "Tire-a",
        _ => "Tire-as",
    };
    Some(
        h_flex()
            .gap_1p5()
            .items_start()
            .text_step(theme::LABEL)
            .text_color(color(theme::GOLD))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size_3p5()
                    .flex_none()
                    .mt_0p5(),
            )
            .child(div().flex_1().min_w_0().child(format!(
                "O {name} não conhece {}: ele mostra um erro e não abre o jogo. {take_out} daqui.",
                unknown.join(", ")
            ))),
    )
}
