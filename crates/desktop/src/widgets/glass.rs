//! The glass every component is made of: panes and buttons what is behind shows through, lighter at
//! the top where the light falls. What floats over a page, such as a menu or a dialog, is
//! [`frosted`]: GPUI does not blur what is behind an element, so text would show through text.

use std::cell::Cell;

use gpui_kit::component::{
    Selectable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
};
use gpui_kit::{prelude::*, *};

use crate::theme::{self, Tone, color};

/// How much of the strongest text colour glass takes, at its top, at its bottom and on its edge; under
/// the pointer, where it is lit; and pressed.
const TOP: f32 = 0.075;
const BOTTOM: f32 = 0.03;
const EDGE: f32 = 0.09;
const LIT_TOP: f32 = 0.15;
const LIT_BOTTOM: f32 = 0.08;
const LIT_EDGE: f32 = 0.24;
const PRESSED: f32 = 0.18;
/// Of a small mark, and of a line under the pointer: too thin for an edge and a gradient.
const SHEEN: f32 = 0.08;

pub(super) fn light(amount: f32) -> Hsla {
    color(theme::STRONG).opacity(amount)
}

pub(super) fn fill(top: f32, bottom: f32) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(light(top), 0.),
        linear_color_stop(light(bottom), 1.),
    )
}

/// The fill of a small mark, such as a tag, and of a line under the pointer.
pub fn sheen() -> Hsla {
    light(SHEEN)
}

/// Of what is there but not filled, such as a star of a rating, on whichever surface it is.
pub fn hollow() -> Hsla {
    light(0.2)
}

/// What has a [`sheen`] under the pointer, while pressed.
pub fn pressed() -> Hsla {
    light(PRESSED)
}

/// The fill of the one chosen among others like it.
pub fn chosen() -> Background {
    fill(LIT_TOP, LIT_BOTTOM)
}

/// Glass of `tone`, `amount` of it at the top.
pub fn tinted(tone: Tone, amount: f32) -> Background {
    let tint = color(tone);
    linear_gradient(
        180.,
        linear_color_stop(tint.opacity(amount), 0.),
        linear_color_stop(tint.opacity(amount * 0.6), 1.),
    )
}

/// Glass of the colour of the theme, of what leads or is on.
pub fn accent() -> Background {
    tinted(theme::PRIMARY, theme::glow())
}

/// The edge of [`accent`].
pub fn accent_edge() -> Hsla {
    color(theme::ACCENT).opacity(theme::edge())
}

/// The line around the picture that is chosen or under the pointer, which has to show over any art.
pub fn accent_outline() -> Hsla {
    color(theme::ACCENT).opacity(0.45)
}

/// A mark in the colour of the theme, as [`sheen`] is of one without.
pub fn accent_sheen() -> Hsla {
    color(theme::PRIMARY).opacity(theme::glow() * 0.4)
}

/// The light that rises from the line under the tab in use.
pub fn accent_glow() -> Background {
    let tint = color(theme::PRIMARY);
    linear_gradient(
        180.,
        linear_color_stop(tint.opacity(0.), 0.3),
        linear_color_stop(tint.opacity(theme::glow() * 0.25), 1.),
    )
}

/// Makes `this` a pane of glass.
pub fn glass<T: Styled>(this: T) -> T {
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

/// Makes `this`, which floats over a page, a pane of glass that hides what is behind it.
pub fn frosted<T: Styled>(this: T) -> T {
    let over = |amount| color(theme::SURFACE).blend(light(amount));
    this.border_1()
        .border_color(light(LIT_EDGE * 0.7))
        .bg(linear_gradient(
            180.,
            linear_color_stop(over(TOP), 0.),
            linear_color_stop(over(0.), 1.),
        ))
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

/// The buttons of the app: every one is [`Glassy::glassy`], but the one action a page or a dialog leads
/// with, which is [`Glassy::accented`].
pub trait Glassy {
    fn glassy(self) -> Self;
    /// [`Glassy::glassy`], lit while its menu is open.
    fn glassy_open(self, is_open: bool) -> Self;
    /// Glass of the colour of the theme. Never on one that is `glassy` already.
    fn accented(self) -> Self;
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

    fn accented(self) -> Self {
        // Its fills are in the tokens of the theme, where the kit takes gradients.
        self.primary().border_1().border_color(accent_edge())
    }
}
