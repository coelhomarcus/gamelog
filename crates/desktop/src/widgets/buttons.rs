//! Buttons of icons, those of the title bar, and the button a page leads with.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, Size,
    button::{Button, ButtonVariant, ButtonVariants as _},
};
use gpui_kit::{prelude::*, *};

use crate::{
    theme::{self},
    widgets::Glassy as _,
};

/// An action that is not the main one of where it is, by its text: tinted with the colour of the
/// theme, so it reads as something to click. A button with an icon only is `secondary()` instead,
/// on a raised square. No button is left bare, only those of the title bar, which sit with the buttons
/// of the window, and those of the bar at the foot.
pub trait Soft {
    fn soft(self) -> Self;
}

impl Soft for Button {
    // The colours are those of the plain button in `theme::apply`, which has a border of its own.
    fn soft(self) -> Self {
        self.with_variant(ButtonVariant::Default).border_0()
    }
}

/// Side of the small icon-only buttons, the height of a small button.
pub const ICON_BUTTON: f32 = 21.;

/// Side of the extra-small icon-only buttons.
pub const ICON_BUTTON_XS: f32 = 19.;

/// One turn of the icon of [`refresh_button`].
pub const REFRESH_TURN: Duration = Duration::from_millis(800);

/// Makes `button` a square holding only `icon`. gpui-component sizes these in rems, and at our
/// 14px rem the icon lands on a fraction of a pixel and is drawn off centre. Here the sizes are
/// whole and leave a whole margin on every side, and the icon is odd-sized so the 1px strokes of
/// "+" and "x" fall on one pixel column instead of blurring over two.
pub fn icon_only(button: Button, icon: IconName, side: f32) -> Button {
    sized_icon_button(button, side).child(Icon::new(icon).size(px(side - 8.)))
}

/// The ↻ of something that can be read again. It turns, and takes no clicks, while `pending`.
pub fn refresh_button(button: Button, pending: bool, side: f32) -> Button {
    let button = button.secondary();
    if !pending {
        return icon_only(button, IconName::RefreshCw, side);
    }
    let icon = Icon::new(IconName::RefreshCw)
        .size(px(side - 8.))
        .with_animation(
            "turning",
            Animation::new(REFRESH_TURN).repeat(),
            |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
        );
    sized_icon_button(button.disabled(true), side).child(icon)
}

/// The symbols of the title bar, drawn for it on a grid of the size they are shown at,
/// [`BAR_ICON`]. The button around them is the square of glass they sit in.
pub mod bar_icons {
    pub const ADD: &[u8] = include_bytes!("../../assets/title_bar/add.svg");
    pub const RELOAD: &[u8] = include_bytes!("../../assets/title_bar/reload.svg");
    pub const FRIENDS: &[u8] = include_bytes!("../../assets/title_bar/friends.svg");
    pub const ACCOUNTS: &[u8] = include_bytes!("../../assets/title_bar/accounts.svg");
    pub const SETTINGS: &[u8] = include_bytes!("../../assets/title_bar/settings.svg");
}

/// Side of the icons of [`bar_icons`]. They are heavier than those of the kit, so they are a little
/// larger than in [`icon_only`] for the button to hold the same.
const BAR_ICON: Pixels = px(15.);

/// A button of the title bar with one of [`bar_icons`].
pub fn bar_button(id: impl Into<ElementId>, icon: &'static [u8]) -> Button {
    bar_button_with(id, Icon::empty().data(icon).size(BAR_ICON))
}

/// The button of the title bar that reads the catalogue again. Its square cannot turn as the ↻ of
/// [`refresh_button`] does, so it breathes while `pending`.
pub fn bar_reload_button(pending: bool) -> Button {
    if !pending {
        return bar_button("reload", bar_icons::RELOAD);
    }
    let icon = div()
        .child(Icon::empty().data(bar_icons::RELOAD).size(BAR_ICON))
        .with_animation(
            "breathing",
            Animation::new(REFRESH_TURN).repeat(),
            |this, delta| this.opacity(1. - 0.6 * (delta * std::f32::consts::PI).sin()),
        );
    bar_button_with("reload", icon)
}

fn bar_button_with(id: impl Into<ElementId>, icon: impl IntoElement) -> Button {
    Button::new(id)
        .glassy()
        .size(px(ICON_BUTTON))
        .rounded(theme::RADIUS_SM)
        .p_0()
        .child(icon)
}

fn sized_icon_button(button: Button, side: f32) -> Button {
    button.size(px(side)).p_0()
}

/// A button as the action a page leads with.
pub fn action_button(button: Button) -> Button {
    // The kit sizes the label from this, at seven eighths of it.
    button
        .with_size(Size::Size(ACTION_TEXT / 0.875))
        .h(theme::ACTION_HEIGHT)
        .px_5()
}

/// Of the label of the action a page leads with.
const ACTION_TEXT: Pixels = px(16.);
