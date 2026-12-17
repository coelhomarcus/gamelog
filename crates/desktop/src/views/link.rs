//! Dialogs that say which game, and which time it was finished, an account game stands for.
//! Names differ between sources, so the user can always settle it by hand.

use crate::widgets::Button;
use std::{cmp::Reverse, collections::HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, WindowExt as _,
    dialog::DialogClose,
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AccountList, FinishedEntry, Game, GameInput, LinkPlatformGame, PlatformGame,
};

use crate::{
    format,
    state::{AppState, change},
    theme::{self, TypeScale as _, color},
    views::{finished_form::FinishedForm, game_form::text_input, platforms::account_details},
    widgets::{
        Glassy as _, Shape, accent_edge, accent_sheen, artwork, block_title, cover, dialog_title,
        glass, platform_logo, sheen, stars, system_tag,
    },
};

pub(super) const MAX_RESULTS: usize = 30;
const LIST_HEIGHT: Pixels = px(340.);

fn save_link(link: LinkPlatformGame, window: &mut Window, cx: &mut App) {
    let message = if link.game_id.is_some() {
        "Vínculo salvo"
    } else {
        "Vínculo desfeito"
    };
    window.close_dialog(cx);
    change(window, cx, message, move |api| async move {
        api.link_platform_game(link).await
    });
}

/// How many words the names have in common. Puts the likely answers first.
pub(super) fn similarity(names: &[&str], other: &str) -> usize {
    let words = |text: &str| -> HashSet<String> {
        format::fold(text)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let other = words(other);
    names
        .iter()
        .map(|name| words(name).intersection(&other).count())
        .max()
        .unwrap_or(0)
}

pub(super) fn on_typing<V: 'static>(
    input: &Entity<InputState>,
    cx: &mut Context<V>,
) -> Subscription {
    cx.subscribe(input, |_, _, event, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
}

pub(super) fn result_list(rows: Vec<AnyElement>, is_cut: bool) -> impl IntoElement {
    let is_empty = rows.is_empty();
    let hint = |text: &'static str| {
        div()
            .p_3()
            .text_step(theme::CAPTION)
            .text_color(color(theme::MUTED))
            .child(text)
    };
    v_flex()
        .h(LIST_HEIGHT)
        .overflow_y_scrollbar()
        .pr(theme::SCROLL_GUTTER)
        .children(rows)
        .when(is_empty, |this| {
            this.child(hint("Nada encontrado com esse nome."))
        })
        .when(is_cut, |this| {
            this.child(hint("Digite parte do nome para ver outros."))
        })
}

pub(super) fn result_row(id: impl Into<ElementId>) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .px_3()
        .py_2()
        .gap_4()
        .rounded(theme::RADIUS)
        .cursor_pointer()
        .hover(|this| this.bg(sheen()))
}

/// A title over a muted line.
pub(super) fn names(title: impl IntoElement, details: impl Into<SharedString>) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(title),
        )
        .child(
            div()
                .truncate()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child(details.into()),
        )
}

fn account_image(item: &PlatformGame, cx: &mut App) -> Div {
    let shape = Shape::of(item.platform);
    artwork(
        &item.name,
        item.cover(),
        item.cover_explicit(),
        shape,
        shape.row_width(),
        cx,
    )
}

pub(super) fn times_finished(count: usize) -> String {
    match count {
        0 => "Ainda não zerado".into(),
        1 => "Zerado 1 vez".into(),
        count => format!("Zerado {count} vezes"),
    }
}

/// Links one account game to the catalogue.
pub struct LinkDialog {
    item: PlatformGame,
    game_id: Option<i64>,
    finished_id: Option<i64>,
    search: Entity<InputState>,
    _search_changed: Subscription,
}

impl LinkDialog {
    pub fn open(item: PlatformGame, window: &mut Window, cx: &mut App) {
        let view = cx.new(|cx| {
            let search = text_input("", "Buscar no catálogo", window, cx);
            let mut view = Self {
                game_id: None,
                finished_id: None,
                _search_changed: on_typing(&search, cx),
                search,
                item,
            };
            if let Some(id) = view.item.game_id {
                view.choose(id, cx);
                view.finished_id = view.item.finished_id.or(view.finished_id);
            }
            view
        });
        crate::widgets::open_dialog(window, cx, move |dialog, _, cx| {
            dialog
                .title(dialog_title("Vincular ao catálogo", None))
                .w(theme::DIALOG_SM)
                .centered()
                .footer(view.read(cx).footer())
                .child(view.clone())
        });
    }

    fn choose(&mut self, game_id: i64, cx: &App) {
        self.game_id = Some(game_id);
        // Only a suggestion, the user still sees it before saving.
        let mut entries = AppState::get(cx).finished_of(game_id);
        self.finished_id = match (self.item.list, entries.next(), entries.next()) {
            (AccountList::Finished, Some(only), None) => Some(only.id),
            _ => None,
        };
    }

    fn game_search(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let query = self.search.read(cx).value();
        let names: Vec<&str> = std::iter::once(&self.item.name)
            .chain(&self.item.alternative_titles)
            .map(String::as_str)
            .collect();
        let mut found: Vec<&Game> = state
            .library
            .games
            .iter()
            .filter(|game| format::matches(&game.data.title, &query))
            .collect();
        found.sort_by_key(|game| Reverse(similarity(&names, &game.data.title)));
        let is_cut = found.len() > MAX_RESULTS;
        let found: Vec<(i64, GameInput, usize)> = found
            .into_iter()
            .take(MAX_RESULTS)
            .map(|game| {
                let times = state.finished_of(game.id).count();
                (game.id, game.data.clone(), times)
            })
            .collect();
        let rows = found
            .into_iter()
            .map(|(id, game, times)| {
                let details = std::iter::once(times_finished(times))
                    .chain(game.platform.clone())
                    .collect::<Vec<_>>()
                    .join(" · ");
                result_row(("game", id as u64))
                    .child(cover(&game, px(32.), cx))
                    .child(self::names(
                        crate::widgets::highlight(game.title.clone(), &query),
                        details,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose(id, cx);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_3()
            .child(block_title("Que jogo é esse no catálogo?"))
            .child(
                Input::new(&self.search)
                    .prefix(Icon::new(IconName::Search).size_4())
                    .cleanable(true),
            )
            .child(result_list(rows, is_cut))
    }

    fn playthroughs(&self, game_id: i64, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let game = state.game(game_id).map(|game| game.data.clone());
        let entries: Vec<FinishedEntry> = state.finished_of(game_id).cloned().collect();
        let times = entries.len();

        let option = |id: ElementId, finished_id: Option<i64>, content: Div| {
            let selected = self.finished_id == finished_id;
            result_row(id)
                .border_1()
                .border_color(if selected {
                    accent_edge()
                } else {
                    color(theme::BORDER)
                })
                .when(selected, |this| this.bg(accent_sheen()))
                .child(
                    Icon::new(if selected {
                        IconName::CircleDot
                    } else {
                        IconName::Circle
                    })
                    .size_4()
                    .text_color(color(if selected {
                        theme::ACCENT
                    } else {
                        theme::MUTED
                    })),
                )
                .child(content)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.finished_id = finished_id;
                    cx.notify();
                }))
        };
        let options: Vec<_> = entries
            .into_iter()
            .map(|entry| {
                let on = entry
                    .data
                    .finished_on
                    .map_or_else(|| "Sem data".to_owned(), format::date);
                let content = h_flex()
                    .flex_1()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .child(on),
                    )
                    .children(entry.data.platform.map(system_tag))
                    .child(div().flex_1())
                    .children(entry.data.rating.map(|rating| stars(rating, px(14.))));
                option(("entry", entry.id as u64).into(), Some(entry.id), content)
            })
            .collect();
        let none = option(
            "no-entry".into(),
            None,
            div().flex_1().child("Nenhum desses, só o jogo"),
        );

        let mut source = self.item.clone();
        source.game_id = Some(game_id);
        v_flex()
            .gap_4()
            .children(game.map(|game| {
                h_flex()
                    .gap_4()
                    .child(cover(&game, px(48.), cx))
                    .child(names_of(&game, times_finished(times)))
                    .child(
                        Button::new("change-game")
                            .glassy()
                            .label("Trocar")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.game_id = None;
                                this.finished_id = None;
                                cx.notify();
                            })),
                    )
            }))
            .when(times > 0, |this| {
                this.child(
                    v_flex()
                        .gap_2()
                        .child(block_title("Qual dos seus registros é esse?"))
                        .children(options)
                        .child(none),
                )
            })
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child(if times == 0 {
                                "Esse jogo ainda não está nos zerados."
                            } else {
                                "Foi outra vez que você zerou?"
                            }),
                    )
                    .child(
                        Button::new("finish-again")
                            .glassy()
                            .icon(IconName::Trophy)
                            .label(if times == 0 {
                                "Registrar zerado"
                            } else {
                                "Registrar outra vez"
                            })
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                FinishedForm::open_from_account(&source, window, cx);
                            }),
                    ),
            )
    }
}

/// [`names`] for a game of the catalogue.
fn names_of(game: &GameInput, details: String) -> Div {
    names(game.title.clone(), details)
}

impl LinkDialog {
    /// The buttons, for the foot of the dialog: they stay in sight however long the list is.
    fn footer(&self) -> Div {
        let item = &self.item;
        let link = |game_id, finished_id| LinkPlatformGame {
            platform: item.platform,
            external_id: item.external_id.clone(),
            game_id,
            finished_id,
        };
        let undo = item.game_id.map(|_| link(None, None));
        let save = self
            .game_id
            .map(|game_id| link(Some(game_id), self.finished_id));
        h_flex()
            .w_full()
            .gap_2()
            .children(undo.map(|link| {
                Button::new("unlink")
                    .glassy()
                    .icon(IconName::Unlink)
                    .label("Desvincular")
                    .on_click(move |_, window, cx| save_link(link.clone(), window, cx))
            }))
            .child(div().flex_1())
            .child(DialogClose::new().trigger(|button| button.glassy().label("Cancelar")))
            .children(save.map(|link| {
                Button::new("save")
                    .accented()
                    .label("Salvar vínculo")
                    .on_click(move |_, window, cx| save_link(link.clone(), window, cx))
            }))
    }
}

impl Render for LinkDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let item = &self.item;
        let details = std::iter::once(format::platform(item.platform).to_owned())
            .chain(account_details(item))
            .collect::<Vec<_>>()
            .join(" · ");
        let header = glass(h_flex())
            .p_3()
            .gap_4()
            .rounded(theme::RADIUS_LG)
            .child(account_image(item, cx))
            .child(names(item.name.clone(), details));
        let body = match self.game_id {
            Some(id) => self.playthroughs(id, cx).into_any_element(),
            None => self.game_search(cx).into_any_element(),
        };
        v_flex().pt_2().gap_5().child(header).child(body)
    }
}

/// The other way around: finds the account game that a game of the catalogue, or one time it
/// was finished, stands for.
pub struct AccountPicker {
    game_id: i64,
    finished_id: Option<i64>,
    title: String,
    search: Entity<InputState>,
    _search_changed: Subscription,
}

impl AccountPicker {
    pub fn open(game_id: i64, finished_id: Option<i64>, window: &mut Window, cx: &mut App) {
        let Some(title) = AppState::get(cx)
            .game(game_id)
            .map(|game| game.data.title.clone())
        else {
            return;
        };
        let view = cx.new(|cx| {
            let search = text_input("", "Buscar nas suas contas", window, cx);
            Self {
                game_id,
                finished_id,
                title,
                _search_changed: on_typing(&search, cx),
                search,
            }
        });
        crate::widgets::open_dialog(window, cx, move |dialog, _, _| {
            dialog
                .title(dialog_title("Vincular a um jogo das contas", None))
                .w(theme::DIALOG_SM)
                .centered()
                .child(view.clone())
        });
    }
}

impl Render for AccountPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value();
        let score = |item: &PlatformGame| {
            std::iter::once(&item.name)
                .chain(&item.alternative_titles)
                .map(|name| similarity(&[&self.title], name))
                .max()
        };
        let mut found: Vec<&PlatformGame> = AppState::get(cx)
            .library
            .platform_games
            .iter()
            .filter(|item| match item.game_id {
                None => true,
                // Already this game, but not yet this playthrough.
                Some(id) => {
                    id == self.game_id
                        && self.finished_id.is_some()
                        && item.finished_id != self.finished_id
                }
            })
            .filter(|item| {
                std::iter::once(&item.name)
                    .chain(&item.alternative_titles)
                    .any(|name| format::matches(name, &query))
            })
            .collect();
        found.sort_by_key(|item| (Reverse(item.game_id.is_some()), Reverse(score(item))));
        let is_cut = found.len() > MAX_RESULTS;
        let found: Vec<PlatformGame> = found.into_iter().take(MAX_RESULTS).cloned().collect();
        let rows = found
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let link = LinkPlatformGame {
                    platform: item.platform,
                    external_id: item.external_id.clone(),
                    game_id: Some(self.game_id),
                    finished_id: self.finished_id,
                };
                result_row(("account-game", index))
                    .child(
                        div()
                            .w(Shape::Square.row_width())
                            .child(account_image(&item, cx)),
                    )
                    .child(names(
                        crate::widgets::highlight(item.name.clone(), &query),
                        account_details(&item).join(" · "),
                    ))
                    .child(platform_logo(
                        ("account-platform", index),
                        item.platform,
                        px(18.),
                    ))
                    .on_click(move |_, window, cx| save_link(link.clone(), window, cx))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .pt_2()
            .gap_3()
            .child(block_title(format!("Qual é {} nas contas?", self.title)))
            .child(
                Input::new(&self.search)
                    .prefix(Icon::new(IconName::Search).size_4())
                    .cleanable(true),
            )
            .child(result_list(rows, is_cut))
    }
}
