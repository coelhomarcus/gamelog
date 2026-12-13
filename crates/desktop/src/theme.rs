//! Colours and typography. Amber is reserved for finished games and the main action.

use gamelog_shared::GameStatus;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, px, rgb, rgba};

pub const BACKGROUND: u32 = 0x0e1417;
pub const SIDEBAR: u32 = 0x0a0f11;
pub const SURFACE: u32 = 0x161e22;
pub const RAISED: u32 = 0x1f292e;
pub const BORDER: u32 = 0x263237;
pub const TEXT: u32 = 0xe8eeec;
pub const MUTED: u32 = 0x93a4a7;
pub const AMBER: u32 = 0xf0b04a;
pub const AMBER_HOVER: u32 = 0xf7c26b;
pub const AMBER_ACTIVE: u32 = 0xd99a35;
pub const ON_AMBER: u32 = 0x241703;
pub const DANGER: u32 = 0xe0695c;

pub fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub fn status_color(status: GameStatus) -> Hsla {
    color(match status {
        GameStatus::Playing => 0x55c7b0,
        GameStatus::Backlog => 0x7fabe0,
        GameStatus::Wishlist => 0xdb93bd,
        GameStatus::Paused => 0xa9b3a0,
        GameStatus::Dropped => 0xc77a70,
    })
}

pub fn init(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = "Segoe UI Variable Text".into();
        theme.font_size = px(14.);
        theme.radius = px(6.);
        theme.radius_lg = px(10.);

        let colors = &mut theme.colors;
        colors.background = color(BACKGROUND);
        colors.foreground = color(TEXT);
        colors.muted = color(SURFACE);
        colors.muted_foreground = color(MUTED);
        colors.border = color(BORDER);
        colors.input = color(BORDER);
        colors.ring = color(AMBER);
        colors.caret = color(AMBER);
        colors.selection = rgba(0xf0b04a44).into();
        colors.popover = color(SURFACE);
        colors.popover_foreground = color(TEXT);
        colors.title_bar = color(SIDEBAR);
        colors.title_bar_border = color(SIDEBAR);
        colors.accent = color(RAISED);
        colors.accent_foreground = color(TEXT);
        colors.overlay = rgba(0x05080acc).into();
        colors.progress_bar = color(AMBER);

        colors.primary = color(AMBER);
        colors.primary_hover = color(AMBER_HOVER);
        colors.primary_active = color(AMBER_ACTIVE);
        colors.primary_foreground = color(ON_AMBER);
        colors.button_primary = color(AMBER);
        colors.button_primary_hover = color(AMBER_HOVER);
        colors.button_primary_active = color(AMBER_ACTIVE);
        colors.button_primary_foreground = color(ON_AMBER);

        colors.secondary = color(RAISED);
        colors.secondary_hover = color(0x2a363c);
        colors.secondary_active = color(0x32414a);
        colors.secondary_foreground = color(TEXT);
        colors.button = color(RAISED);
        colors.button_hover = color(0x2a363c);
        colors.button_active = color(0x32414a);
        colors.button_foreground = color(TEXT);
        colors.danger = color(DANGER);
    });
}
