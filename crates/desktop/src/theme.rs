//! Colours and typography.
//!
//! The palette is three colours: light gray text, "Purple Freedom" and "Beyond Black". Every
//! surface is the black lifted towards the purple, so nothing looks plain gray next to it.

use std::borrow::Cow;

use gamelog_shared::GameStatus;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, px, rgb, rgba};

pub const BACKGROUND: u32 = 0x060305;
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
// PlayStation trophy grades, in the metals players know them by.
pub const BRONZE: u32 = 0xc4834f;
pub const SILVER: u32 = 0xb9c0c9;
pub const GOLD: u32 = 0xe2b33c;
pub const PLATINUM: u32 = 0x9fc3e6;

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
        theme.radius = px(8.);
        theme.radius_lg = px(14.);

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
