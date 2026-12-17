//! Dialog to add a game to the catalogue: found in a search, which fills everything in, or typed by
//! hand. What it then asks depends on where the game goes: the diary, "Zerados" or the wishes. A
//! game of this computer has a dialog of its own, [`super::add_pc_game`].

use crate::widgets::Button;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{WindowExt as _, h_flex, input::InputState, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameInput, GameStatus, SearchResult};

use crate::{
    systems,
    theme::{self, TypeScale as _, color},
    views::{
        finished_form::FinishedForm,
        game_form::{GameForm, Purpose, text_input},
        search_panel::{SearchPanel, open_known},
    },
    widgets::{Glassy as _, dialog_body_height, dialog_title, open_form_dialog},
};

pub struct AddGame {
    purpose: Purpose,
    query: Entity<InputState>,
    search: Entity<SearchPanel>,
    /// What the game starts as, unless the user changes it. A finished one has none.
    status: Option<GameStatus>,
    /// Takes the place of the search once there is a game to fill in.
    form: Option<Entity<GameForm>>,
}

impl AddGame {
    /// To the shelf of `status`: one of the diary, or the wishes.
    pub fn open(status: GameStatus, window: &mut Window, cx: &mut App) {
        Self::show(Purpose::of(status), Some(status), "", window, cx);
    }

    /// A finished game the catalogue does not have yet, by the name the user already typed.
    pub fn open_finished(name: &str, window: &mut Window, cx: &mut App) {
        Self::show(Purpose::Finished, None, name, window, cx);
    }

    fn show(
        purpose: Purpose,
        status: Option<GameStatus>,
        name: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let query = text_input(name, "Nome do jogo", window, cx);
        let focus = query.clone();
        let view = cx.new(|cx| {
            let this = cx.entity().downgrade();
            let search = cx.new(|cx| {
                let panel = SearchPanel::new(
                    query.clone(),
                    "Escolher",
                    move |result, window, cx| {
                        let game = found_game(result, status);
                        this.update(cx, |this: &mut Self, cx| this.fill_in(game, window, cx))
                            .ok();
                    },
                    cx,
                );
                match purpose {
                    Purpose::Finished => panel.asking("Que jogo você zerou?").when_known(
                        "Registrar neste",
                        |id, window, cx| {
                            window.close_dialog(cx);
                            FinishedForm::open_new(id, window, cx);
                        },
                    ),
                    Purpose::Wish => panel
                        .asking("Que jogo você quer ter?")
                        .when_known("Já está no catálogo", open_known),
                    Purpose::Diary | Purpose::Edit => panel
                        .asking("Que jogo entra no Backlog?")
                        .when_known("Já está no catálogo", open_known),
                }
            });
            Self {
                purpose,
                query,
                search,
                status,
                form: None,
            }
        });
        let edited = view.clone();
        // What is typed in the search is not worth a question.
        let is_dirty = move |cx: &App| {
            (edited.read(cx).form.as_ref()).is_some_and(|form| form.read(cx).is_dirty(cx))
        };
        open_form_dialog(window, cx, is_dirty, move |dialog, _, cx| {
            let on_enter = view.clone();
            dialog
                .title(match &view.read(cx).form {
                    Some(form) => GameForm::title(form, cx),
                    None => dialog_title(purpose.action(), None),
                })
                .w(theme::DIALOG_MD)
                .centered()
                .footer(Self::footer(&view, cx))
                .on_ok(move |_, window, cx| {
                    // During the search, the field itself answers to Enter.
                    if let Some(form) = on_enter.read(cx).form.clone() {
                        form.update(cx, |form, cx| form.save(window, cx));
                    }
                    false
                })
                .child(view.clone())
        });
        // The dialog takes the focus when it opens.
        window.defer(cx, move |window, cx| {
            focus.update(cx, |input, cx| input.focus(window, cx));
        });
    }

    /// The buttons, for the foot of the dialog that shows `view`: those of the form once there is
    /// one, and during the search the way to type the game in.
    fn footer(view: &Entity<Self>, cx: &App) -> AnyElement {
        if let Some(form) = &view.read(cx).form {
            return GameForm::footer(form, cx).into_any_element();
        }
        let view = view.clone();
        type_it_footer("Preencher à mão", move |window, cx| {
            view.update(cx, |this, cx| {
                let game = typed_game(&this.query.read(cx).value(), this.status);
                this.fill_in(game, window, cx);
            });
        })
        .into_any_element()
    }

    fn fill_in(&mut self, game: GameInput, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let on_back = Rc::new(move |cx: &mut App| {
            this.update(cx, |this, cx| {
                this.form = None;
                cx.notify();
            })
            .ok();
        });
        let purpose = self.purpose;
        self.form =
            Some(cx.new(|cx| GameForm::new(purpose, None, game, Some(on_back), window, cx)));
        cx.notify();
    }
}

/// Under a search: the way on for a game nobody has heard of.
pub fn type_it_footer(
    label: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    h_flex()
        .w_full()
        .justify_between()
        .child(
            div()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child("Não achou o jogo?"),
        )
        .child(
            Button::new("type-it")
                .glassy()
                .icon(IconName::Pencil)
                .label(label)
                .on_click(move |_, window, cx| on_click(window, cx)),
        )
}

/// A new game with everything the provider knows about it.
pub fn found_game(result: &SearchResult, status: impl Into<Option<GameStatus>>) -> GameInput {
    let mut game = GameInput {
        title: result.title.clone(),
        status: status.into(),
        // Where there is more than one system, only the user knows which one is theirs.
        platform: match result.platforms.as_slice() {
            [only] => systems::find(only).map(|system| system.code.to_owned()),
            _ => None,
        },
        ..Default::default()
    };
    result.apply_to(&mut game);
    game
}

/// A new game of which only the title is known, if that.
pub fn typed_game(title: &str, status: impl Into<Option<GameStatus>>) -> GameInput {
    GameInput {
        title: title.trim().to_owned(),
        status: status.into(),
        ..Default::default()
    }
}

impl Render for AddGame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, t) = crate::motion::changed(
            "form-step",
            self.form.is_some(),
            crate::motion::NORMAL,
            window,
            cx,
        );
        if let Some(form) = &self.form {
            return div()
                .relative()
                .left(crate::motion::distance(cx, 8.) * (1. - t))
                .opacity(t)
                .child(form.clone())
                .into_any_element();
        }
        v_flex()
            .h(dialog_body_height(px(540.), true, window))
            .child(div().flex_1().min_h_0().child(self.search.clone()))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use uroboros_shared::{GameStatus, Provider, SearchResult};

    use super::found_game;

    #[test]
    fn fills_in_the_system_only_when_there_is_one() {
        let on = |platforms: &[&str]| {
            let result = SearchResult {
                provider: Provider::Igdb,
                external_id: "7".into(),
                title: "Ys".into(),
                alternative_titles: vec![],
                summary: None,
                cover_url: None,
                cover_explicit: false,
                hero_url: None,
                release_date: None,
                developer: None,
                genres: vec![],
                platforms: platforms.iter().map(|name| name.to_string()).collect(),
            };
            found_game(&result, GameStatus::Backlog)
        };
        assert_eq!(on(&["Wii"]).platform.as_deref(), Some("WII"));
        assert_eq!(on(&["Wii"]).igdb_id, Some(7));
        assert_eq!(on(&["PS4", "PC"]).platform, None);
        assert_eq!(on(&["Dreamcast"]).platform, None);
    }
}
