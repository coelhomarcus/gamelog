//! The glass of the page of a game: panes and buttons the colours of its art show through, lighter
//! at the top where the light falls, as the band of its actions under the banner.

use std::cell::Cell;

use gpui_kit::component::{
    Selectable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::theme::{self, color};

/// How much of the strongest text colour glass takes, at its top, at its bottom and on its edge; under
/// the pointer, where it is lit; and pressed.
const TOP: f32 = 0.075;
const BOTTOM: f32 = 0.03;
const EDGE: f32 = 0.09;
const LIT_TOP: f32 = 0.15;
const LIT_BOTTOM: f32 = 0.08;
const LIT_EDGE: f32 = 0.24;
const PRESSED: f32 = 0.18;

fn light(amount: f32) -> Hsla {
    color(theme::STRONG).opacity(amount)
}

fn fill(top: f32, bottom: f32) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(light(top), 0.),
        linear_color_stop(light(bottom), 1.),
    )
}

/// Makes `this` a pane of glass.
pub fn glass(this: Div) -> Div {
    this.border_1()
        .border_color(light(EDGE))
        .bg(fill(TOP, BOTTOM))
}

/// A pane of [`glass`] under the pointer: more light comes through it, and its edge shines.
pub fn lit(style: StyleRefinement) -> StyleRefinement {
    style
        .border_color(light(LIT_EDGE))
        .bg(fill(LIT_TOP, LIT_BOTTOM))
}

/// A [`super::panel`] of [`glass`].
pub fn glass_panel() -> Div {
    glass(v_flex().p_5().gap_4().rounded(theme::RADIUS_XL))
}

thread_local! {
    /// The colours of a button of glass in the theme in use. The kit makes them only from an `App`,
    /// which most of a page, and the button of a menu, is drawn without.
    static BUTTON: Cell<Option<ButtonCustomVariant>> = const { Cell::new(None) };
}

/// Reads the colours of a button of glass from the theme just applied.
pub fn prepare(cx: &App) {
    // The kit draws the edge of the button in `color` under the pointer, and its fill at rest from
    // it too, which `glassy` covers with the fill of glass. The fill under the pointer is one
    // colour: the kit takes no gradient there.
    let colors = ButtonCustomVariant::new(cx)
        .color(light(LIT_EDGE))
        .foreground(color(theme::TEXT))
        .hover_foreground(color(theme::STRONG))
        .hover(light((LIT_TOP + LIT_BOTTOM) / 2.))
        .active(light(PRESSED));
    BUTTON.set(Some(colors));
}

/// The buttons of the page of a game, in place of `soft()` and `secondary()`. The action the page
/// leads with stays `primary()`.
pub trait Glassy {
    fn glassy(self) -> Self;
    /// [`Glassy::glassy`], lit while its menu is open.
    fn glassy_open(self, is_open: bool) -> Self;
}

impl Glassy for Button {
    fn glassy(self) -> Self {
        let button = match BUTTON.get() {
            Some(colors) => self.custom(colors),
            None => self.ghost(),
        };
        button
            .border_1()
            .border_color(light(EDGE))
            .bg(fill(TOP, BOTTOM))
    }

    fn glassy_open(self, is_open: bool) -> Self {
        // The kit draws a selected button in the colours it has at rest, which are the glass.
        self.glassy().selected(is_open).when(is_open, |this| {
            this.border_color(light(LIT_EDGE))
                .bg(fill(LIT_TOP, LIT_BOTTOM))
        })
    }
}
