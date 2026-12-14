//! Dialog to add a game to this computer. It starts from what the library needs and the diary never
//! asks: the file that opens the game. The file names the game, the search fills in the rest, and a
//! game already in the catalogue only learns how to open here.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::GameInput;

use crate::{
    config::Launch,
    edit::Edit,
    launcher,
    nav::{Owned, Route},
    state::{AppState, notify_error, submit},
    systems,
    theme::{self, color},
    toast,
    views::{
        add_game::{found_game, type_it_footer, typed_game},
        emulators,
        game_form::{
            about, back_to_search, form_body, namesake, namesake_warning, text_input, was_found,
        },
        game_page::{file_name, program_name},
        search_panel::SearchPanel,
        system_select::{SystemSelect, chosen_system, system_field, system_select},
    },
    widgets::{dialog_body_height, dialog_title, field, form_footer, open_form_dialog},
};

const ACTION: &str = "Adicionar jogo ao PC";
/// The system of what a program opens, whatever else the game came out for.
const PC: &str = "PC";

pub struct AddPcGame {
    /// What opens the game: a program, a shortcut or the file an emulator reads.
    file: Option<PathBuf>,
    query: Entity<InputState>,
    search: Entity<SearchPanel>,
    /// Takes the place of the search once the game is known.
    chosen: Option<Chosen>,
    saving: bool,
    /// The emulators are set from here too.
    _state_changed: Subscription,
}

/// Which game the file opens.
struct Chosen {
    /// The one of the catalogue, when it is already there.
    id: Option<i64>,
    game: GameInput,
    /// Only for a game no search filled in.
    title: Option<Entity<InputState>>,
    system: Entity<SystemSelect>,
    _subscriptions: Vec<Subscription>,
}

impl AddPcGame {
    pub fn open(window: &mut Window, cx: &mut App) {
        let query = text_input("", "Nome do jogo", window, cx);
        let view = cx.new(|cx| {
            let found = cx.entity().downgrade();
            let known = found.clone();
            let search = cx.new(|cx| {
                SearchPanel::new(
                    query.clone(),
                    "É este",
                    move |result, window, cx| {
                        let game = found_game(result, None);
                        found
                            .update(cx, |this: &mut Self, cx| {
                                this.choose(None, game, window, cx)
                            })
                            .ok();
                    },
                    cx,
                )
                .with_input()
                .asking("Que jogo esse arquivo abre?")
                // The diary may have had it for years: here it only learns how to open.
                .when_known("É este, do catálogo", move |id, window, cx| {
                    known
                        .update(cx, |this: &mut Self, cx| this.choose_known(id, window, cx))
                        .ok();
                })
            });
            Self {
                file: None,
                query,
                search,
                chosen: None,
                saving: false,
                _state_changed: cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
            }
        });
        let edited = view.clone();
        // Choosing the file again takes a moment; what was filled in after it does not come back.
        let is_dirty = move |cx: &App| edited.read(cx).chosen.is_some();
        open_form_dialog(window, cx, is_dirty, move |dialog, _, cx| {
            let on_enter = view.clone();
            let dialog = dialog
                .title(view.read(cx).title())
                .w(theme::DIALOG_MD)
                .centered()
                .on_ok(move |_, window, cx| {
                    on_enter.update(cx, |this, cx| this.save(window, cx));
                    false
                })
                .child(view.clone());
            match Self::footer(&view, cx) {
                Some(footer) => dialog.footer(footer),
                None => dialog,
            }
        });
    }

    fn title(&self) -> AnyElement {
        let step = match (&self.file, &self.chosen) {
            (None, _) => "O que abre o jogo?".into(),
            (Some(_), None) => "Que jogo é esse?".into(),
            (Some(_), Some(chosen)) if chosen.title.is_some() => "Como ele se chama?".into(),
            (Some(_), Some(chosen)) => chosen.game.title.clone().into(),
        };
        dialog_title(ACTION, Some(step))
    }

    /// There is nothing to confirm until a file is chosen.
    fn footer(view: &Entity<Self>, cx: &App) -> Option<Div> {
        let this = view.read(cx);
        this.file.as_ref()?;
        let view = view.clone();
        if this.chosen.is_none() {
            return Some(type_it_footer("Usar só o nome", move |window, cx| {
                view.update(cx, |this, cx| {
                    let game = typed_game(&this.query.read(cx).value(), None);
                    this.choose(None, game, window, cx);
                });
            }));
        }
        let to_search = view.clone();
        let back = back_to_search(this.saving, move |cx| {
            to_search.update(cx, |this, cx| {
                this.chosen = None;
                cx.notify();
            });
        });
        Some(form_footer(
            Some(back),
            "Adicionar ao PC",
            this.saving,
            move |window, cx| view.update(cx, |this, cx| this.save(window, cx)),
        ))
    }

    fn ask_file(&self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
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
            this.update_in(cx, |this, window, cx| this.set_file(path, window, cx))
                .ok();
        })
        .detach();
    }

    fn set_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // Once the game is chosen, another file is another way to open that same game.
        if self.chosen.is_none() {
            let title = launcher::title_of(&path);
            self.query.update(cx, |query, cx| {
                query.set_value(title, window, cx);
                query.focus(window, cx);
            });
            self.search.update(cx, SearchPanel::run);
        }
        self.file = Some(path);
        cx.notify();
    }

    fn choose_known(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = AppState::get(cx).game(id) else {
            return;
        };
        let game = game.data.clone();
        self.choose(Some(id), game, window, cx);
    }

    fn choose(
        &mut self,
        id: Option<i64>,
        game: GameInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = (id.is_none() && !was_found(&game))
            .then(|| text_input(&game.title, "Nome do jogo", window, cx));
        // What the file is says more than what the game came out for.
        let system = (self.file.as_deref())
            .and_then(systems::of_file)
            .or(game.platform.as_deref())
            // No emulator opens a game of the PC: the store that was searched only sells for it.
            .filter(|system| *system != PC);
        let system = system_select(system, window, cx);
        // Which emulator opens the file follows the system, and the warning about a game with the
        // same title follows the typing.
        let mut subscriptions = vec![cx.observe(&system, |_, _, cx| cx.notify())];
        subscriptions.extend(title.as_ref().map(|title| {
            cx.subscribe(title, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        }));
        self.chosen = Some(Chosen {
            id,
            game,
            title,
            system,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    /// The game to keep and the file that opens it. Fails with what to tell the user.
    fn input(&self, cx: &App) -> Result<(Option<i64>, GameInput, PathBuf), String> {
        let (Some(file), Some(chosen)) = (&self.file, &self.chosen) else {
            return Err("Escolha o arquivo que abre o jogo.".into());
        };
        let mut game = chosen.game.clone();
        if let Some(title) = &chosen.title {
            game.title = title.read(cx).value().trim().to_owned();
        }
        if game.title.is_empty() {
            return Err("O jogo precisa de um nome.".into());
        }
        let system = chosen_system(&chosen.system, cx);
        if !launcher::is_program(file) {
            let Some(system) = &system else {
                return Err("Escolha a plataforma do jogo, para saber que emulador o abre.".into());
            };
            if AppState::get(cx).emulator_for(system).is_none() {
                return Err(format!("Escolha o emulador que abre os jogos de {system}."));
            }
        }
        let game = played_here(game, chosen.id.is_some(), file, system);
        Ok((chosen.id, game, file.clone()))
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Enter also confirms the search, where there is nothing to save yet.
        if self.saving || self.chosen.is_none() {
            return;
        }
        let (id, game, file) = match self.input(cx) {
            Ok(input) => input,
            Err(problem) => return notify_error(problem, window, cx),
        };
        // A game of the catalogue that stays as it was has nothing to be saved.
        let is_kept =
            (self.chosen.as_ref()).is_some_and(|chosen| id.is_some() && chosen.game == game);
        self.saving = true;
        cx.notify();

        let view = cx.entity().downgrade();
        let title = game.title.clone();
        submit(
            window,
            cx,
            move |api| async move {
                match id {
                    Some(id) if is_kept => Ok((id, None)),
                    Some(id) => Ok((id, Some(api.update_game(id, game).await?))),
                    None => {
                        let game = api.create_game(game).await?;
                        Ok((game.id, Some(game)))
                    }
                }
            },
            move |result, window, cx| {
                view.update(cx, |this, cx| {
                    this.saving = false;
                    cx.notify();
                })
                .ok();
                let Ok((id, game)) = result else { return };
                let kept = AppState::global(cx).update(cx, |state, cx| {
                    state.apply(game.map(Edit::Game).into_iter().collect(), cx);
                    // The arguments and the icon it may have had are still of the same game.
                    let launch = Launch {
                        path: Some(file),
                        ..state.config.launches.get(&id).cloned().unwrap_or_default()
                    };
                    state.set_launch(id, launch, cx)
                });
                window.close_dialog(cx);
                AppState::navigate(Route::Owned(Owned::Game(id)), cx);
                match kept {
                    Ok(()) => toast::success(format!("{title} está na Biblioteca"), window, cx),
                    Err(error) => {
                        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
                    }
                }
            },
        );
    }

    /// The two kinds of file, each with what it is for.
    fn kinds(&self, cx: &mut Context<Self>) -> Div {
        let kinds = [
            (
                IconName::AppWindow,
                "Programa ou atalho",
                "Um jogo instalado neste computador: o .exe dele ou um atalho.",
            ),
            (
                IconName::Gamepad2,
                "Jogo de emulador",
                "A ROM ou a ISO de um jogo de console, aberta pelo emulador da plataforma.",
            ),
        ];
        let cards = kinds.into_iter().map(|(icon, title, about)| {
            v_flex()
                .id(title)
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .px_6()
                .py_8()
                .rounded(theme::RADIUS_LG)
                .border_1()
                .border_color(color(theme::BORDER))
                .bg(color(theme::SURFACE))
                .cursor_pointer()
                .hover(|this| this.border_color(color(theme::PRIMARY)))
                .on_click(cx.listener(|this, _, window, cx| this.ask_file(window, cx)))
                .child(Icon::new(icon).size_8().text_color(color(theme::ACCENT)))
                .child(
                    div()
                        .pt_2()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(title),
                )
                .child(
                    div()
                        .text_sm()
                        .text_center()
                        .text_color(color(theme::MUTED))
                        .child(about),
                )
        });
        v_flex()
            .pt_2()
            .gap_4()
            .child(h_flex().items_stretch().gap_4().children(cards))
            .child(muted(
                "Jogos da Steam e da JAST Store não precisam disto: com a conta sincronizada, já \
                 estão na Biblioteca.",
            ))
    }

    /// The file chosen, always in sight, and the way to choose another.
    fn file_line(&self, file: &Path, cx: &mut Context<Self>) -> Div {
        let folder = (file.parent())
            .map(|folder| folder.display().to_string())
            .unwrap_or_default();
        h_flex()
            .flex_none()
            .gap_3()
            .p_3()
            .rounded(theme::RADIUS_LG)
            .bg(color(theme::RAISED))
            .child(
                Icon::new(match launcher::is_program(file) {
                    true => IconName::AppWindow,
                    false => IconName::Gamepad2,
                })
                .size_5()
                .flex_none()
                .text_color(color(theme::ACCENT)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .child(file_name(file)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(color(theme::MUTED))
                            .child(folder),
                    ),
            )
            .child(
                Button::new("change-file")
                    .small()
                    .label("Trocar…")
                    .on_click(cx.listener(|this, _, window, cx| this.ask_file(window, cx))),
            )
    }

    /// The system of a game for an emulator, and the emulator that opens it.
    fn emulator(&self, chosen: &Chosen, cx: &App) -> Div {
        let system = chosen_system(&chosen.system, cx);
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
                .when(emulator.is_some(), |this| this.ghost())
                .label(match emulator {
                    Some(_) => "Trocar emulador…",
                    None => "Escolher emulador…",
                })
                .on_click(move |_, window, cx| {
                    emulators::choose_program(system.clone(), window, cx);
                })
        });
        v_flex().gap_2().child(system_field(&chosen.system)).child(
            h_flex()
                .gap_2()
                .text_sm()
                .text_color(color(tint))
                .child(Icon::new(icon).size_4().flex_none())
                .child(div().flex_1().min_w_0().child(text))
                .children(choose),
        )
    }

    /// What will be kept: the game, its file and what opens it.
    fn confirm(&self, chosen: &Chosen, file: &Path, cx: &mut Context<Self>) -> Div {
        let same_title = match &chosen.title {
            Some(title) => namesake(&title.read(cx).value(), cx),
            None if chosen.id.is_none() => namesake(&chosen.game.title, cx),
            None => None,
        };
        let same_title = same_title.map(|id| {
            namesake_warning(
                Button::new("namesake")
                    .small()
                    .label("Usar o do catálogo")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_known(id, window, cx);
                    })),
            )
        });
        let replaced = (chosen.id)
            .and_then(|id| AppState::get(cx).launch_path(id))
            .filter(|path| path.as_path() != file)
            .map(|path| {
                muted(format!(
                    "Hoje ele abre por {}, e passa a abrir por este arquivo.",
                    file_name(path)
                ))
            });
        let is_program = launcher::is_program(file);
        let fields = v_flex()
            .flex_1()
            .min_w_0()
            .gap_4()
            .children((chosen.title.as_ref()).map(|title| field("Nome", Input::new(title))))
            .children(same_title)
            .children(about(&chosen.game))
            .child(
                field(
                    match is_program {
                        true => "Abre por",
                        false => "Arquivo do jogo",
                    },
                    self.file_line(file, cx),
                )
                .children(replaced),
            )
            .when(!is_program, |this| this.child(self.emulator(chosen, cx)))
            .child(muted(
                "Argumentos, administrador e o atalho da área de trabalho ficam em Como abrir, na \
                 página do jogo.",
            ));
        form_body(&chosen.game, fields, cx)
    }
}

impl Render for AddPcGame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(file) = self.file.clone() else {
            return self.kinds(cx);
        };
        if let Some(chosen) = &self.chosen {
            return self.confirm(chosen, &file, cx);
        }
        v_flex()
            .h(dialog_body_height(px(540.), true, window))
            .pt_2()
            .gap_2()
            .child(self.file_line(&file, cx))
            .child(div().flex_1().min_h_0().child(self.search.clone()))
    }
}

/// The game as this computer plays it. One the catalogue already had keeps the system it was played
/// on, unless the emulator needs another: the diary may know it from a console.
fn played_here(game: GameInput, is_known: bool, file: &Path, system: Option<String>) -> GameInput {
    let platform = match launcher::is_program(file) {
        true if is_known => game.platform.clone().or_else(|| Some(PC.to_owned())),
        true => Some(PC.to_owned()),
        false => system,
    };
    GameInput { platform, ..game }
}

fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(color(theme::MUTED))
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use uroboros_shared::GameInput;

    use super::played_here;

    #[test]
    fn a_program_is_played_on_the_pc_unless_the_diary_knows_better() {
        let on = |platform: Option<&str>| GameInput {
            platform: platform.map(str::to_owned),
            ..Default::default()
        };
        let program = Path::new(r"C:\Jogos\Ys\ys.exe");
        let rom = Path::new(r"D:\Roms\ys.iso");
        let system = |game, is_known, file, chosen: Option<&str>| {
            played_here(game, is_known, file, chosen.map(str::to_owned)).platform
        };
        let pc = Some("PC".to_owned());
        assert_eq!(system(on(Some("PS5")), false, program, Some("PS5")), pc);
        assert_eq!(system(on(None), true, program, None), pc);
        assert_eq!(
            system(on(Some("PS5")), true, program, None).as_deref(),
            Some("PS5")
        );
        assert_eq!(
            system(on(Some("PC")), true, rom, Some("PS2")).as_deref(),
            Some("PS2")
        );
    }
}
