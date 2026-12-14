//! Dialog to add a game: found in a search, which fills everything in, or typed by hand. To the
//! diary, with a status, or to the library, as a game of this computer that the user then says how
//! to open.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{button::Button, h_flex, input::InputState, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameInput, GameStatus, SearchResult};

use crate::{
    nav::{Owned, Route},
    state::AppState,
    systems,
    theme::{self, color},
    views::{
        game_form::{GameForm, OnSaved, text_input},
        launch_dialog::LaunchDialog,
        search_panel::SearchPanel,
    },
    widgets::{dialog_body_height, open_form_dialog},
};

pub struct AddGame {
    query: Entity<InputState>,
    search: Entity<SearchPanel>,
    /// What the game starts as, unless the user changes it. A game of the library has none.
    status: Option<GameStatus>,
    on_saved: Option<OnSaved>,
    /// Takes the place of the search once there is a game to fill in.
    form: Option<Entity<GameForm>>,
}

impl AddGame {
    /// To the diary, on the shelf of `status`.
    pub fn open(status: GameStatus, window: &mut Window, cx: &mut App) {
        let title = match status {
            GameStatus::Wishlist => "Adicionar aos desejados",
            _ => "Adicionar ao Diário",
        };
        Self::show(title, Some(status), None, window, cx);
    }

    /// To the library: a game of this computer, then how it opens. It joins the catalogue with no
    /// status, so the diary has it only under "Sem situação".
    pub fn open_for_pc(window: &mut Window, cx: &mut App) {
        let on_saved: OnSaved = Rc::new(|id, window, cx| {
            AppState::navigate(Route::Owned(Owned::Game(id)), cx);
            LaunchDialog::open(id, window, cx);
        });
        Self::show("Adicionar jogo ao PC", None, Some(on_saved), window, cx);
    }

    fn show(
        title: &'static str,
        status: Option<GameStatus>,
        on_saved: Option<OnSaved>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let query = text_input("", "Nome do jogo", window, cx);
        let focus = query.clone();
        let view = cx.new(|cx| {
            let this = cx.entity().downgrade();
            let search = cx.new(|cx| {
                SearchPanel::new(
                    query.clone(),
                    "Escolher",
                    true,
                    move |result, window, cx| {
                        let game = starting_as(found_game(result, GameStatus::Backlog), status);
                        this.update(cx, |this: &mut Self, cx| this.fill_in(game, window, cx))
                            .ok();
                    },
                    cx,
                )
                .with_input()
            });
            Self {
                query,
                search,
                status,
                on_saved,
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
                    Some(form) => GameForm::title(title, form, cx),
                    None => title.into_any_element(),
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
        h_flex()
            .w_full()
            .justify_between()
            .child(
                div()
                    .text_sm()
                    .text_color(color(theme::MUTED))
                    .child("Não achou o jogo?"),
            )
            .child(
                Button::new("type-it")
                    .icon(IconName::Pencil)
                    .label("Adicionar manualmente")
                    .on_click(move |_, window, cx| {
                        view.update(cx, |this, cx| {
                            let title = this.query.read(cx).value();
                            let game =
                                starting_as(typed_game(&title, GameStatus::Backlog), this.status);
                            this.fill_in(game, window, cx);
                        });
                    }),
            )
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
        let on_saved = self.on_saved.clone();
        self.form =
            Some(cx.new(|cx| {
                GameForm::new(None, game, Some(on_back), window, cx).when_saved(on_saved)
            }));
        cx.notify();
    }
}

/// The game with the status it starts as, or none.
fn starting_as(game: GameInput, status: Option<GameStatus>) -> GameInput {
    GameInput { status, ..game }
}

/// A new game with everything the provider knows about it.
pub fn found_game(result: &SearchResult, status: GameStatus) -> GameInput {
    let mut game = GameInput {
        title: result.title.clone(),
        status: Some(status),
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
pub fn typed_game(title: &str, status: GameStatus) -> GameInput {
    GameInput {
        title: title.trim().to_owned(),
        status: Some(status),
        ..Default::default()
    }
}

impl Render for AddGame {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if let Some(form) = &self.form {
            return form.clone().into_any_element();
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
