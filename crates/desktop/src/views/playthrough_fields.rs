//! The fields that describe a finished playthrough, shared by the dialogs that record one.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::{prelude::*, *};
use std::time::{Duration, Instant};

use crate::{
    menu::{Measured, measure},
    motion,
    theme::{self, TypeScale as _, color},
    views::date_field::DateField,
    widgets::{Button, Glassy as _, field, glass, star, star_fill},
};

const STAR_SIZE: Pixels = px(42.);
const STAR_GAP: Pixels = px(6.);

/// Split each gap at its midpoint. The two halves of every star meet at
/// its visual centre, and every point on the track has a rating.
fn rating_at(x: Pixels) -> u8 {
    let slot = (x + STAR_GAP * 0.5) / (STAR_SIZE + STAR_GAP);
    (slot * 2.).floor().clamp(0., 9.) as u8 + 1
}

/// Five stars, where each half is one point of ten.
pub struct RatingPicker {
    pub rating: Option<u8>,
    /// The rating under the pointer, shown before it is chosen.
    hovered: Option<u8>,
    shine: Option<Instant>,
}

impl RatingPicker {
    pub fn new(rating: Option<u8>) -> Self {
        Self {
            rating,
            hovered: None,
            shine: None,
        }
    }

    fn preview(&mut self, next: Option<u8>, cx: &mut Context<Self>) {
        if self.hovered != next {
            self.hovered = next;
            cx.notify();
        }
    }
}

impl Render for RatingPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.hovered.or(self.rating);
        let (_, t) = motion::changed("rating", self.rating, motion::MEDIUM, window, cx);
        let lift = motion::distance(cx, -3. * (t * std::f32::consts::PI).sin());
        let shine = self.shine.and_then(|start| {
            let duration = motion::duration(cx, Duration::from_millis(620));
            let elapsed = start.elapsed();
            if elapsed >= duration || shown != Some(10) || cx.reduce_motion() {
                return None;
            }
            window.request_animation_frame();
            Some(
                (STAR_SIZE + STAR_GAP) * 5.5 * (elapsed.as_secs_f32() / duration.as_secs_f32())
                    - px(22.),
            )
        });
        let stars = (0..5_u8)
            .map(|index| {
                let fill = star_fill(index, shown.unwrap_or_default());
                let fill = if cx.reduce_motion() {
                    fill
                } else {
                    motion::value((index as usize, "fill"), fill, motion::PRESS, window, cx)
                };
                // Only the painted star moves. The pointer stays on a stationary track.
                let selected = self
                    .rating
                    .is_some_and(|v| v.saturating_sub(1) / 2 == index);
                div()
                    .size(STAR_SIZE)
                    .flex_none()
                    .relative()
                    .child(star(fill, STAR_SIZE).when(selected, |star| star.top(lift)))
                    .children(shine.and_then(|x| {
                        let start = x - (STAR_SIZE + STAR_GAP) * f32::from(index);
                        let left = start.max(px(0.));
                        let right = (start + px(22.)).min(STAR_SIZE);
                        (left < right).then(|| {
                            div()
                                .absolute()
                                .left(left)
                                .top(if selected { lift } else { px(0.) })
                                .w(right - left)
                                .h(STAR_SIZE)
                                .overflow_hidden()
                                .child(
                                    div().absolute().left(-left).size(STAR_SIZE).child(
                                        Icon::new(IconName::StarFill).size(STAR_SIZE).text_color(
                                            color(theme::GOLD)
                                                .blend(color(theme::STRONG).opacity(0.56)),
                                        ),
                                    ),
                                )
                        })
                    }))
            })
            .collect::<Vec<_>>();
        let bounds = Measured::default();
        let over = bounds.clone();
        let moving = bounds.clone();
        let picker = h_flex()
            .id("rating-track")
            .relative()
            .flex_none()
            .gap(STAR_GAP)
            .cursor_pointer()
            .children(stars)
            .child(measure(bounds.clone()))
            .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                let preview =
                    hovered.then(|| rating_at(window.mouse_position().x - over.get().origin.x));
                this.preview(preview, cx);
            }))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                this.preview(
                    Some(rating_at(event.position.x - moving.get().origin.x)),
                    cx,
                );
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                let value = rating_at(event.position().x - bounds.get().origin.x);
                this.rating = Some(value);
                this.shine = (value == 10).then(Instant::now);
                this.hovered = None;
                cx.notify();
            }));
        let label = match shown {
            Some(rating) => h_flex()
                .items_baseline()
                .gap_1()
                .child(
                    div()
                        .text_step(theme::HEADING)
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(theme::STRONG))
                        .child(rating.to_string()),
                )
                .child(div().text_color(color(theme::MUTED)).child("de 10")),
            None => div().text_color(color(theme::MUTED)).child("Dê uma nota"),
        };
        glass(h_flex())
            .px_4()
            .py_3()
            .gap_3()
            .rounded(theme::RADIUS_LG)
            .child(picker)
            .child(div().flex_1())
            .child(label)
            .children(self.rating.map(|_| {
                Button::new("clear-rating")
                    .glassy()
                    .compact()
                    .icon(IconName::X)
                    .tooltip("Tirar a nota")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.rating = None;
                        this.shine = None;
                        this.hovered = None;
                        cx.notify();
                    }))
            }))
    }
}

pub fn playthrough_dates(started_on: &Entity<DateField>, finished_on: &Entity<DateField>) -> Div {
    h_flex()
        .items_end()
        .gap_3()
        .child(field("Início", started_on.clone()).flex_1().min_w_0())
        .child(field("Término", finished_on.clone()).flex_1().min_w_0())
}

#[cfg(test)]
mod tests {
    use super::{STAR_GAP, STAR_SIZE, px, rating_at};

    #[test]
    fn picker_preserves_half_points() {
        for rating in 0..=10 {
            let total: f32 = (0..5).map(|index| super::star_fill(index, rating)).sum();
            assert_eq!(total * 2., f32::from(rating));
        }
    }

    #[test]
    fn moving_between_stars_never_resets_the_rating() {
        let pitch = STAR_SIZE + STAR_GAP;
        for index in 0..5_u8 {
            let centre = pitch * f32::from(index) + STAR_SIZE * 0.5;
            assert_eq!(rating_at(centre - px(0.1)), index * 2 + 1);
            assert_eq!(rating_at(centre), index * 2 + 2);
            if index < 4 {
                let middle = centre + pitch * 0.5;
                assert_eq!(rating_at(middle - px(0.1)), index * 2 + 2);
                assert_eq!(rating_at(middle), index * 2 + 3);
            }
        }
        assert_eq!(rating_at(px(-1.)), 1);
        assert_eq!(rating_at(pitch * 5.), 10);
    }
}
