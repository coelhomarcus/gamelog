//! Buttons of icons, those of the title bar, and the button a page leads with.

use crate::widgets::Button;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, Size};
use gpui_kit::{prelude::*, *};

use crate::{theme, widgets::Glassy as _};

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
    let (turn, x) = match icon {
        IconName::ArrowLeft | IconName::ChevronLeft => (0., -1.5),
        IconName::ArrowRight | IconName::ChevronRight => (0., 1.5),
        IconName::X | IconName::Plus => (0.025, 0.),
        _ => (0., 0.),
    };
    sized_icon_button(button, side).glyph(Icon::new(icon).size(px(side - 8.)), turn, x)
}

/// The ↻ of something that can be read again. It turns, and takes no clicks, while `pending`.
pub fn refresh_button(button: Button, pending: bool, side: f32) -> Button {
    sized_icon_button(button.glassy().disabled(pending), side).child(crate::motion::draw(
        move |w, cx| {
            let angle = turn(pending, w, cx);
            Icon::new(IconName::RefreshCw)
                .size(px(side - 8.))
                .transform(Transformation::rotate(percentage(angle)))
        },
    ))
}

#[derive(Default)]
struct Rotation {
    started: Option<std::time::Instant>,
    finish: Option<(std::time::Instant, f32)>,
}

fn turn(pending: bool, w: &mut Window, cx: &mut App) -> f32 {
    if cx.reduce_motion() {
        return 0.;
    }
    let state = w.use_keyed_state("rotation", cx, |_, _| Rotation::default());
    let now = std::time::Instant::now();
    let phase =
        |start| (now.duration_since(start).as_secs_f32() / REFRESH_TURN.as_secs_f32()).fract();
    state.update(cx, |rotation, _| {
        if pending {
            rotation.finish = None;
            w.request_animation_frame();
            return phase(*rotation.started.get_or_insert(now));
        }
        if let Some(start) = rotation.started.take() {
            rotation.finish = Some((now, phase(start)));
        }
        if let Some((start, angle)) = rotation.finish {
            let elapsed = now.duration_since(start);
            if elapsed < crate::motion::MEDIUM {
                w.request_animation_frame();
                return angle
                    + (1. - angle)
                        * crate::motion::ease(
                            elapsed.as_secs_f32() / crate::motion::MEDIUM.as_secs_f32(),
                        );
            }
            rotation.finish = None;
        }
        0.
    })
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
    let turn = if icon == bar_icons::SETTINGS {
        0.08
    } else if icon == bar_icons::ADD {
        0.035
    } else {
        0.
    };
    bar_button_with(id).glyph(Icon::empty().data(icon).size(BAR_ICON), turn, 0.)
}

/// The button of the title bar that reads the catalogue again. Its square cannot turn as the ↻ of
/// [`refresh_button`] does, so it breathes while `pending`.
pub fn bar_reload_button(pending: bool) -> Button {
    bar_button_with("reload").child(crate::motion::draw(move |w, cx| {
        let phase = turn(pending, w, cx);
        div()
            .opacity(1. - 0.6 * (phase * std::f32::consts::PI).sin())
            .child(Icon::empty().data(bar_icons::RELOAD).size(BAR_ICON))
    }))
}

fn bar_button_with(id: impl Into<ElementId>) -> Button {
    Button::new(id)
        .glassy()
        .size(px(ICON_BUTTON))
        .rounded(theme::RADIUS_SM)
        .p_0()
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
