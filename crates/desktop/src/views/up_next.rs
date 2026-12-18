//! The games the user means to start next, in the order they chose: a game goes in and out from its
//! menu, and the profile shows the queue as a row of covers to drag into another order.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::GameInput;

use crate::{
    edit::Edit,
    menu::MenuItem,
    state::{AppState, submit},
    theme::{self, TypeScale as _, color},
    toast,
    widgets::{self, Button, Glassy as _, accent_outline, frosted, panel, section_title},
};

/// Of a cover in the row.
const COVER: Pixels = px(104.);
const GAP: Pixels = px(12.);
/// Of the arrows and the × over a cover.
const CONTROL: f32 = 22.;
/// Of the row of covers, as tall as one of them.
const ROW: Pixels = px(104. * 4. / 3.);
/// Of the whole panel, for the block that holds its place while the profile loads: its padding and
/// edge, its title, the gap under it and the row.
pub const SECTION_HEIGHT: Pixels = px(20. * 2. + 2. + 28. + 12. + 104. * 4. / 3.);

pub fn is_queued(game: i64, cx: &App) -> bool {
    AppState::get(cx).library.up_next.contains(&game)
}

/// Puts a game at the end of the queue, or takes it out.
pub fn menu_item(game: i64, cx: &App) -> MenuItem {
    if is_queued(game, cx) {
        MenuItem::new("Tirar dos próximos", IconName::ListX).on_click(move |window, cx| {
            let mut order = AppState::get(cx).library.up_next.clone();
            order.retain(|other| *other != game);
            set(order, Some("Tirado dos próximos a jogar"), window, cx);
        })
    } else {
        MenuItem::new("Jogar em seguida", IconName::ListPlus).on_click(move |window, cx| {
            let mut order = AppState::get(cx).library.up_next.clone();
            order.push(game);
            set(order, Some("Nos próximos a jogar"), window, cx);
        })
    }
}

/// Shows `order` at once, and keeps it. If the catalogue refuses it, the queue goes back to what it
/// was.
fn set(order: Vec<i64>, message: Option<&'static str>, window: &mut Window, cx: &mut App) {
    let before = AppState::get(cx).library.up_next.clone();
    if before == order {
        return;
    }
    let shown = order.clone();
    AppState::global(cx).update(cx, |state, cx| state.apply(vec![Edit::UpNext(shown)], cx));
    submit(
        window,
        cx,
        move |api| async move { api.set_up_next(order).await },
        move |result, window, cx| {
            let order = match result {
                Ok(saved) => {
                    if let Some(message) = message {
                        toast::success(message, window, cx);
                    }
                    saved
                }
                Err(_) => before,
            };
            AppState::global(cx).update(cx, |state, cx| state.apply(vec![Edit::UpNext(order)], cx));
        },
    );
}

/// `game` taken out of `order` and put where `target` was: after it when it came from before it,
/// before it otherwise, so that it always ends up in the place it was dropped on.
fn moved(order: &[i64], game: i64, target: i64) -> Vec<i64> {
    let mut order = order.to_vec();
    let (Some(from), Some(to)) = (
        order.iter().position(|other| *other == game),
        order.iter().position(|other| *other == target),
    ) else {
        return order;
    };
    let game = order.remove(from);
    order.insert(to.min(order.len()), game);
    order
}

/// A cover being dragged to another place of the queue.
#[derive(Clone)]
struct Dragged {
    game: i64,
    data: GameInput,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .opacity(0.85)
            .shadow(theme::menu_shadow())
            .rounded(theme::RADIUS)
            .child(widgets::cover(&self.data, COVER, cx))
    }
}

/// The queue, for the profile: a row of covers, the next first, that scrolls when it is longer
/// than the page is wide.
pub fn section(cx: &mut App) -> Div {
    let state = AppState::get(cx);
    let order = state.library.up_next.clone();
    let games: Vec<(usize, i64, GameInput)> = (order.iter().enumerate())
        .filter_map(|(place, &id)| Some((place, id, state.game(id)?.data.clone())))
        .collect();
    let last = games.len().saturating_sub(1);
    let covers: Vec<AnyElement> = games
        .into_iter()
        .map(|(place, id, data)| queued(place, last, id, data, &order, cx).into_any_element())
        .collect();
    let height = ROW;
    let body = if covers.is_empty() {
        v_flex()
            .h(height)
            .justify_center()
            .items_center()
            .gap_2()
            .child(
                Icon::new(IconName::ListOrdered)
                    .size(px(30.))
                    .text_color(color(theme::ACCENT)),
            )
            .child(widgets::block_title("Nada na fila"))
            .child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child("Um jogo entra pela engrenagem da página dele, em “Jogar em seguida”."),
            )
            .into_any_element()
    } else {
        div()
            .id("up-next-row")
            .overflow_x_scroll()
            .child(h_flex().h(height).gap(GAP).children(covers))
            .into_any_element()
    };
    panel()
        .flex_none()
        .gap_3()
        .child(
            h_flex()
                .gap_2()
                .h(theme::CONTROL_HEIGHT)
                .child(
                    Icon::new(IconName::ListOrdered)
                        .size(px(17.))
                        .text_color(color(theme::ACCENT)),
                )
                .child(section_title("Próximos a jogar"))
                .child(
                    div()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(order.len().to_string()),
                )
                .child(div().flex_1())
                .when(order.len() > 1, |this| {
                    this.child(
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child("Arraste para mudar a ordem"),
                    )
                }),
        )
        .child(body)
}

/// One cover of the queue, with its place over it and, under the pointer, the way to move it or
/// take it out.
fn queued(
    place: usize,
    last: usize,
    id: i64,
    data: GameInput,
    order: &[i64],
    cx: &mut App,
) -> impl IntoElement {
    let group = SharedString::from(format!("up-next-{id}"));
    let step = |to: Option<usize>, icon: IconName, label: &'static str| {
        let order = order.to_vec();
        widgets::icon_only(Button::new(label).glassy(), icon, CONTROL)
            .tooltip(label)
            .on_click(move |_, window, cx| {
                let Some(to) = to else {
                    let order = order.iter().copied().filter(|other| *other != id).collect();
                    set(order, Some("Tirado dos próximos a jogar"), window, cx);
                    return;
                };
                set(moved(&order, id, order[to]), None, window, cx);
            })
    };
    let controls = h_flex()
        .absolute()
        .bottom_1p5()
        .left_0()
        .right_0()
        .justify_center()
        .gap_1()
        .opacity(0.)
        .group_hover(group.clone(), |style| style.opacity(1.))
        .when(place > 0, |this| {
            this.child(step(Some(place - 1), IconName::ChevronLeft, "Antes"))
        })
        .child(step(None, IconName::X, "Tirar da fila"))
        .when(place < last, |this| {
            this.child(step(Some(place + 1), IconName::ChevronRight, "Depois"))
        });
    let number = frosted(
        h_flex()
            .absolute()
            .top_1p5()
            .left_1p5()
            .min_w(px(22.))
            .h(px(22.))
            .px_1p5()
            .justify_center()
            .rounded_full(),
    )
    .text_step(theme::LABEL)
    .font_weight(FontWeight::BOLD)
    .text_color(color(theme::STRONG))
    .child((place + 1).to_string());
    let target = order.to_vec();
    let dragged = Dragged {
        game: id,
        data: data.clone(),
    };
    div()
        .id(("up-next", id as u64))
        .group(group)
        .relative()
        .flex_none()
        .w(COVER)
        .rounded(theme::RADIUS)
        .border_2()
        .border_color(transparent_black())
        .cursor_pointer()
        .child(widgets::cover(&data, COVER - px(4.), cx))
        .child(number)
        .child(controls)
        .on_click(move |_, _, cx| AppState::open_game(id, cx))
        .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
        .drag_over::<Dragged>(|style, _, _, _| style.border_color(accent_outline()))
        .on_drop(move |dragged: &Dragged, window, cx| {
            set(moved(&target, dragged.game, id), None, window, cx);
        })
}

#[cfg(test)]
mod tests {
    use super::moved;

    #[test]
    fn a_dropped_game_takes_the_place_it_was_dropped_on() {
        let order = [1, 2, 3, 4];
        assert_eq!(moved(&order, 1, 3), [2, 3, 1, 4]);
        assert_eq!(moved(&order, 4, 2), [1, 4, 2, 3]);
        assert_eq!(moved(&order, 2, 2), order);
        // Neither in the queue any more: nothing moves.
        assert_eq!(moved(&order, 9, 2), order);
        assert_eq!(moved(&order, 2, 9), order);
    }
}
