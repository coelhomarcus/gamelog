//! Colours and typography.
//!
//! The palette is three colours: light gray text, "Purple Freedom" and "Beyond Black". Every
//! surface is the black lifted towards the purple, so nothing looks plain gray next to it.

use std::borrow::Cow;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Pixels, Styled, px, rgb, rgba};
use uroboros_shared::GameStatus;

pub const BACKGROUND: u32 = 0x060305;
/// The bar at the left, barely apart from the page.
pub const SIDEBAR: u32 = 0x0b070b;
pub const SURFACE: u32 = 0x110b11;
pub const RAISED: u32 = 0x1c141c;
pub const BORDER: u32 = 0x2a1f2b;
pub const TEXT: u32 = 0xd2d2d2;
/// Titles and numbers that lead a screen.
pub const STRONG: u32 = 0xf5f1f5;
pub const MUTED: u32 = 0x958b96;
pub const PRIMARY: u32 = 0xa051a2;
const PRIMARY_HOVER: u32 = 0xb163b3;
const PRIMARY_ACTIVE: u32 = 0x8b438d;
/// The purple, light enough for small text, icons and stars on black.
pub const ACCENT: u32 = 0xcb82cd;
/// Lit end of the gradient that stands in for missing art.
pub const NO_ART: u32 = 0x3a1f3d;
pub const EMPTY_STAR: u32 = 0x3a2c3c;
pub const DANGER: u32 = 0xe0695c;
pub const SUCCESS: u32 = 0x63cf95;
/// The ends of the gradient of "Jogar", the green players know from the stores, and of its hover.
pub const PLAY_START: u32 = 0x4cc730;
pub const PLAY_END: u32 = 0x1fa85b;
pub const PLAY_START_HOVER: u32 = 0x5cd63f;
pub const PLAY_END_HOVER: u32 = 0x28b968;
// PlayStation trophy grades, in the metals players know them by.
pub const BRONZE: u32 = 0xc4834f;
pub const SILVER: u32 = 0xb9c0c9;
pub const GOLD: u32 = 0xe2b33c;
pub const PLATINUM: u32 = 0x9fc3e6;

// Corners, from small marks to floating cards. Spacing comes from the steps of GPUI itself
// (`gap_2`, `p_3`…), so only what those do not cover is here.
pub const RADIUS_XS: Pixels = px(4.);
/// Chips, skeletons and small covers.
pub const RADIUS_SM: Pixels = px(6.);
/// Covers, buttons and inputs.
pub const RADIUS: Pixels = px(8.);
/// Panels inside a dialog.
pub const RADIUS_LG: Pixels = px(12.);
/// Cards and toasts.
pub const RADIUS_XL: Pixels = px(14.);

/// Height of buttons, inputs and segmented choices.
pub const CONTROL_HEIGHT: Pixels = px(32.);
pub const CONTROL_HEIGHT_SM: Pixels = px(26.);
/// Width of a divider line.
pub const HAIRLINE: Pixels = px(1.);

/// Widths of the dialogs: a short list to choose from, a form, and a grid of results or images.
/// Galleries take what the window gives them instead.
pub const DIALOG_SM: Pixels = px(600.);
pub const DIALOG_MD: Pixels = px(760.);
pub const DIALOG_LG: Pixels = px(860.);
/// What a dialog takes around its content: padding and border.
pub const DIALOG_FRAME: Pixels = px(34.);
/// What a dialog with a title takes from the height of the window: its margins, padding and title.
pub const DIALOG_CHROME: Pixels = px(100.);
/// What a row of buttons at its foot adds to that.
pub const DIALOG_FOOTER: Pixels = px(48.);

/// A step of the type scale. The small steps are GPUI's own (`text_xs` to `text_lg`); these are
/// the ones above and below them.
#[derive(Debug, Clone, Copy)]
pub struct TextStep {
    pub size: Pixels,
    pub line: Pixels,
}

/// The title of a game and the big numbers of the statistics.
pub const DISPLAY: TextStep = TextStep {
    size: px(38.),
    line: px(44.),
};
/// The title over a banner.
pub const TITLE: TextStep = TextStep {
    size: px(34.),
    line: px(40.),
};
/// Big figures inside a form or an empty screen.
pub const HEADING: TextStep = TextStep {
    size: px(30.),
    line: px(36.),
};
/// The title of a dialog.
pub const SUBHEADING: TextStep = TextStep {
    size: px(20.),
    line: px(28.),
};
/// The title of a section of a page.
pub const SECTION: TextStep = TextStep {
    size: px(18.),
    line: px(24.),
};
/// Labels under icons, where nothing else fits.
pub const MICRO: TextStep = TextStep {
    size: px(10.),
    line: px(12.),
};

pub trait TypeScale: Styled + Sized {
    fn text_step(self, step: TextStep) -> Self {
        self.text_size(step.size).line_height(step.line)
    }
}

impl<T: Styled> TypeScale for T {}

const FONT: &str = "Figtree";
const FONT_FILES: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/Figtree-Regular.ttf"),
    include_bytes!("../assets/fonts/Figtree-Medium.ttf"),
    include_bytes!("../assets/fonts/Figtree-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Figtree-Bold.ttf"),
];

pub fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub fn status_color(status: GameStatus) -> Hsla {
    color(match status {
        GameStatus::Playing => SUCCESS,
        GameStatus::Backlog => 0x74a9ea,
        GameStatus::Wishlist => 0xe9b65c,
        GameStatus::Paused => 0xa39aa5,
        GameStatus::Dropped => DANGER,
    })
}

pub fn init(cx: &mut App) {
    // Without the font the app still works, in the one of the system.
    let files = FONT_FILES.into_iter().map(Cow::Borrowed).collect();
    let has_font = cx.text_system().add_fonts(files).is_ok();

    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        if has_font {
            theme.font_family = FONT.into();
        }
        theme.font_size = px(14.);
        theme.radius = RADIUS;
        theme.radius_lg = RADIUS_XL;

        let colors = &mut theme.colors;
        colors.background = color(BACKGROUND);
        colors.foreground = color(TEXT);
        colors.muted = color(SURFACE);
        colors.muted_foreground = color(MUTED);
        colors.border = color(BORDER);
        colors.input = color(BORDER);
        colors.ring = color(PRIMARY);
        colors.caret = color(ACCENT);
        colors.selection = rgba(0xa051a266).into();
        colors.popover = color(SURFACE);
        colors.popover_foreground = color(TEXT);
        colors.title_bar = color(BACKGROUND);
        colors.title_bar_border = color(BORDER);
        colors.accent = color(RAISED);
        colors.accent_foreground = color(STRONG);
        colors.overlay = rgba(0x030103d9).into();
        colors.progress_bar = color(PRIMARY);
        colors.skeleton = color(RAISED);

        colors.primary = color(PRIMARY);
        colors.primary_hover = color(PRIMARY_HOVER);
        colors.primary_active = color(PRIMARY_ACTIVE);
        colors.primary_foreground = color(0xffffff);
        colors.button_primary = color(PRIMARY);
        colors.button_primary_hover = color(PRIMARY_HOVER);
        colors.button_primary_active = color(PRIMARY_ACTIVE);
        colors.button_primary_foreground = color(0xffffff);

        colors.secondary = color(RAISED);
        colors.secondary_hover = color(0x281d29);
        colors.secondary_active = color(0x342636);
        colors.secondary_foreground = color(TEXT);
        colors.button = color(RAISED);
        colors.button_hover = color(0x281d29);
        colors.button_active = color(0x342636);
        colors.button_foreground = color(TEXT);
        colors.danger = color(DANGER);
        colors.danger_active = color(0xc4554a);
        // The default is a red, which made the X of the window vanish into its red hover.
        colors.danger_foreground = color(0xffffff);
    });
}
