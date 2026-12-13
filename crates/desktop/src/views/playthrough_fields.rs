//! The fields that describe a finished playthrough, shared by the dialogs that record one.

use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    theme::{self, color},
    widgets::{field, star},
};

const STAR_SIZE: Pixels = px(42.);

/// Five stars, where each half is one point of ten.
pub struct RatingPicker {
    pub rating: Option<u8>,
    /// The rating under the pointer, shown before it is chosen.
    hovered: Option<u8>,
}

impl RatingPicker {
    pub fn new(rating: Option<u8>) -> Self {
        Self {
            rating,
            hovered: None,
        }
    }
}

impl Render for RatingPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.hovered.or(self.rating);
        let half = |rating: u8, is_left: bool| {
            div()
                .id(("rate", rating as usize))
                .absolute()
                .top_0()
                .h_full()
                .w(STAR_SIZE * 0.5)
                .map(|this| {
                    if is_left {
                        this.left_0()
                    } else {
                        this.right_0()
                    }
                })
                .cursor_pointer()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.hovered = Some(rating);
                    } else if this.hovered == Some(rating) {
                        this.hovered = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.rating = Some(rating);
                    cx.notify();
                }))
        };
        let picker = h_flex().gap_1p5().children((0..5_u8).map(|index| {
            star(index, shown.unwrap_or(0), STAR_SIZE)
                .child(half(index * 2 + 1, true))
                .child(half(index * 2 + 2, false))
        }));
        let label = match shown {
            Some(rating) => h_flex()
                .items_baseline()
                .gap_1()
                .child(
                    div()
                        .text_size(px(30.))
                        .line_height(px(36.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(theme::STRONG))
                        .child(rating.to_string()),
                )
                .child(div().text_color(color(theme::MUTED)).child("de 10")),
            None => div().text_color(color(theme::MUTED)).child("Dê uma nota"),
        };
        h_flex()
            .h(STAR_SIZE)
            .gap_5()
            .child(picker)
            .child(label)
            .children(self.rating.map(|_| {
                Button::new("clear-rating")
                    .ghost()
                    .compact()
                    .icon(IconName::X)
                    .tooltip("Tirar a nota")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.rating = None;
                        this.hovered = None;
                        cx.notify();
                    }))
            }))
    }
}

pub fn playthrough_dates(started_on: &Entity<InputState>, finished_on: &Entity<InputState>) -> Div {
    let field_to_fill = finished_on.clone();
    h_flex()
        .items_end()
        .gap_3()
        .child(field("Início", Input::new(started_on)).flex_1())
        .child(field("Término", Input::new(finished_on)).flex_1())
        .child(
            Button::new("today")
                .label("Hoje")
                .tooltip("Terminei hoje")
                .on_click(move |_, window, cx| {
                    let today = format::date(Local::now().date_naive());
                    field_to_fill.update(cx, |input, cx| input.set_value(today, window, cx));
                }),
        )
}
