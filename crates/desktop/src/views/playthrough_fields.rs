//! The fields that describe a finished playthrough, shared by the dialogs that record one.

use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    theme::{self, TypeScale as _, color},
    views::date_field::DateField,
    widgets::{Soft as _, field, star},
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
                        .text_step(theme::HEADING)
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(theme::STRONG))
                        .child(rating.to_string()),
                )
                .child(div().text_color(color(theme::MUTED)).child("de 10")),
            None => div().text_color(color(theme::MUTED)).child("Dê uma nota"),
        };
        h_flex()
            .px_4()
            .py_3()
            .gap_3()
            .rounded(theme::RADIUS_LG)
            .bg(color(theme::RAISED))
            .child(picker)
            .child(div().flex_1())
            .child(label)
            .children(self.rating.map(|_| {
                Button::new("clear-rating")
                    .secondary()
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

pub fn playthrough_dates(started_on: &Entity<DateField>, finished_on: &Entity<DateField>) -> Div {
    let finish = field("Término", finished_on.clone());
    h_flex()
        .items_end()
        .gap_3()
        .child(field("Início", started_on.clone()).flex_1())
        .child(with_today(finish, "Terminei hoje", finished_on).flex_1())
}

/// The `field` of `date` with the button that fills it in with today.
pub fn with_today(field: Div, hint: &'static str, date: &Entity<DateField>) -> Div {
    let date = date.clone();
    h_flex()
        .min_w_0()
        .items_end()
        .gap_2()
        .child(field.flex_1().min_w_0())
        .child(
            Button::new("today")
                .soft()
                .label("Hoje")
                .tooltip(hint)
                .on_click(move |_, window, cx| {
                    let today = Local::now().date_naive();
                    date.update(cx, |date, cx| date.set(today, window, cx));
                }),
        )
}
