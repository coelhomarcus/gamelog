//! Colours and typography.
//!
//! A theme is a [`Palette`]. The screens name a colour by what it is for, and [`color`] reads it from
//! the theme in use, so that changing the theme repaints everything without touching a screen.

use std::{
    borrow::Cow,
    sync::atomic::{AtomicUsize, Ordering},
};

use gpui_kit::base::{ScrollbarStyles, Theme as BaseTheme};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, BoxShadow, Hsla, Pixels, Styled, hsla, px, rgb};
use uroboros_shared::GameStatus;

use crate::config::Scheme;

/// The colours a theme decides. The others mean the same in all of them.
struct Palette {
    background: u32,
    /// The bar at the left, barely apart from the page.
    sidebar: u32,
    surface: u32,
    raised: u32,
    /// A raised surface under the pointer, and pressed.
    raised_hover: u32,
    raised_active: u32,
    border: u32,
    text: u32,
    strong: u32,
    muted: u32,
    primary: u32,
    primary_hover: u32,
    primary_active: u32,
    on_primary: u32,
    accent: u32,
    selected: u32,
    no_art: u32,
    empty_star: u32,
    danger: u32,
    danger_active: u32,
    success: u32,
    /// Behind a dialog, over the page.
    overlay: u32,
}

/// Graphite with cool gray panels. White is the only accent, so the art of the games is what has
/// colour.
const CARBON: Palette = Palette {
    background: 0x101014,
    sidebar: 0x141418,
    surface: 0x18181c,
    raised: 0x222228,
    raised_hover: 0x2c2c32,
    raised_active: 0x36363d,
    border: 0x2c2c32,
    text: 0xd9d9dd,
    strong: 0xffffff,
    muted: 0x9a9a9a,
    primary: 0xffffff,
    primary_hover: 0xe2e2e6,
    primary_active: 0xc8c8ce,
    on_primary: 0x101014,
    accent: 0xffffff,
    selected: 0x2c2c32,
    no_art: 0x36363d,
    empty_star: 0x3e3e46,
    danger: 0xe5484d,
    danger_active: 0xc93b40,
    success: 0x2fb36d,
    overlay: 0x08080a,
};

/// "Purple Freedom" on "Beyond Black": every surface is the black lifted towards the purple, so
/// nothing looks plain gray next to it.
const PURPLE: Palette = Palette {
    background: 0x060305,
    sidebar: 0x0b070b,
    surface: 0x110b11,
    raised: 0x1c141c,
    raised_hover: 0x281d29,
    raised_active: 0x342636,
    border: 0x2a1f2b,
    text: 0xd2d2d2,
    strong: 0xf5f1f5,
    muted: 0x958b96,
    primary: 0xa051a2,
    primary_hover: 0xb163b3,
    primary_active: 0x8b438d,
    on_primary: 0xffffff,
    accent: 0xcb82cd,
    selected: 0x351c35,
    no_art: 0x3a1f3d,
    empty_star: 0x3a2c3c,
    danger: 0xe0695c,
    danger_active: 0xc4554a,
    success: 0x63cf95,
    overlay: 0x030103,
};

fn palette_of(scheme: Scheme) -> &'static Palette {
    match scheme {
        Scheme::Carbon => &CARBON,
        Scheme::Purple => &PURPLE,
    }
}

/// The theme in use, by its place in [`Scheme::ALL`]. Global because a colour is asked for where
/// there is no context to read it from.
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn palette() -> &'static Palette {
    let current = Scheme::ALL.get(CURRENT.load(Ordering::Relaxed)).copied();
    palette_of(current.unwrap_or_default())
}

/// A colour by what it is for, whichever theme is in use.
#[derive(Clone, Copy)]
pub struct Tone(fn(&Palette) -> u32);

pub const BACKGROUND: Tone = Tone(|p| p.background);
pub const SIDEBAR: Tone = Tone(|p| p.sidebar);
pub const SURFACE: Tone = Tone(|p| p.surface);
pub const RAISED: Tone = Tone(|p| p.raised);
/// A raised surface under the pointer.
pub const RAISED_HOVER: Tone = Tone(|p| p.raised_hover);
pub const BORDER: Tone = Tone(|p| p.border);
pub const TEXT: Tone = Tone(|p| p.text);
/// Titles and numbers that lead a screen.
pub const STRONG: Tone = Tone(|p| p.strong);
pub const MUTED: Tone = Tone(|p| p.muted);
pub const PRIMARY: Tone = Tone(|p| p.primary);
/// Text and icons over [`PRIMARY`].
pub const ON_PRIMARY: Tone = Tone(|p| p.on_primary);
/// The primary colour, light enough for small text, icons and stars on the background.
pub const ACCENT: Tone = Tone(|p| p.accent);
/// Behind the line or the button that is on, among others like it.
pub const SELECTED: Tone = Tone(|p| p.selected);
/// Lit end of the gradient that stands in for missing art.
pub const NO_ART: Tone = Tone(|p| p.no_art);
pub const EMPTY_STAR: Tone = Tone(|p| p.empty_star);
pub const DANGER: Tone = Tone(|p| p.danger);
pub const SUCCESS: Tone = Tone(|p| p.success);
/// The ends of the gradient of "Jogar", the green players know from the stores, and of its hover.
pub const PLAY_START: Tone = Tone(|_| 0x4cc730);
pub const PLAY_END: Tone = Tone(|_| 0x1fa85b);
pub const PLAY_START_HOVER: Tone = Tone(|_| 0x5cd63f);
pub const PLAY_END_HOVER: Tone = Tone(|_| 0x28b968);
/// The same button while the game opens, runs or closes, and the one that installs it: the blue
/// Steam gives them.
pub const PLAYING_START: Tone = Tone(|_| 0x2e9bf5);
pub const PLAYING_END: Tone = Tone(|_| 0x1c5fd1);
pub const PLAYING_START_HOVER: Tone = Tone(|_| 0x4aaeff);
pub const PLAYING_END_HOVER: Tone = Tone(|_| 0x2a70e8);
// PlayStation trophy grades, in the metals players know them by.
pub const BRONZE: Tone = Tone(|_| 0xc4834f);
pub const SILVER: Tone = Tone(|_| 0xb9c0c9);
pub const GOLD: Tone = Tone(|_| 0xe2b33c);
pub const PLATINUM: Tone = Tone(|_| 0x9fc3e6);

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

/// Height of every control: buttons, inputs, choices and paths. It is the height the kit gives its own
/// at our root size, so that ours line up with them.
pub const CONTROL_HEIGHT: Pixels = px(28.);
/// Of what is inside a control, such as one of several choices.
pub const CONTROL_HEIGHT_SM: Pixels = px(22.);
/// Height of the one action a page leads with, such as "Jogar" or "Instalar", as tall as Steam has it.
pub const ACTION_HEIGHT: Pixels = px(44.);
/// Height of a line of a menu, as Steam has them.
pub const MENU_ROW: Pixels = px(34.);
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
/// The strip at the right of whatever scrolls, where its bar shows. What scrolls keeps it free, so the
/// bar never lies over a line.
pub const SCROLL_GUTTER: Pixels = px(10.);
/// The bar itself: thin, and a little wider under the pointer.
const SCROLL_THUMB: Pixels = px(4.);
const SCROLL_THUMB_HOVER: Pixels = px(6.);

/// A step of the type scale. Every text takes one, by what it is to the text around it, so that
/// the same thing reads the same on every screen:
///
/// - [`DISPLAY`] and [`HEADING`]: the name of a page and its big figures.
/// - [`SUBHEADING`]: the title of a dialog. [`SECTION`]: the title of a section of a page.
/// - [`LEAD`]: the one figure of a card, such as a price.
/// - [`BODY`]: running text, the name of a line in a list, buttons and fields. The size of the root.
/// - [`CAPTION`]: what says more about a name: details, dates, a description, a note.
/// - [`LABEL`]: the smallest that is read: the label of a field or of a card, tags, counts.
/// - [`MICRO`]: under an icon only.
///
/// Titles and names are semibold; the name of a page and figures are bold. GPUI's own steps (`text_xs` and the rest) are
/// not used: they follow the root size into fractions of a pixel.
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
/// The figure a card is about.
pub const LEAD: TextStep = TextStep {
    size: px(16.),
    line: px(22.),
};
/// The lines of a menu, read at a glance.
pub const MENU: TextStep = TextStep {
    size: px(15.),
    line: px(20.),
};
/// Running text and names. The root size of the app, at the line GPUI gives it.
pub const BODY: TextStep = TextStep {
    size: px(14.),
    line: px(22.),
};
/// What says more about a name.
pub const CAPTION: TextStep = TextStep {
    size: px(13.),
    line: px(20.),
};
/// Labels, tags and counts.
pub const LABEL: TextStep = TextStep {
    size: px(12.),
    line: px(16.),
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

pub fn color(tone: Tone) -> Hsla {
    rgb(tone.0(palette())).into()
}

/// What a theme looks like, to choose it by: its page, its panels and its accent.
pub fn swatch(scheme: Scheme) -> [Hsla; 3] {
    let palette = palette_of(scheme);
    [palette.background, palette.raised, palette.primary].map(|hex| rgb(hex).into())
}

/// Lifts a menu off the page, dark enough to show on any theme: wide below, tight all round.
pub fn menu_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(10.), hsla(0., 0., 0., 0.55)).blur_radius(px(24.)),
        BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., 0.4)).blur_radius(px(6.)),
    ]
}

pub fn status_color(status: GameStatus) -> Hsla {
    color(match status {
        GameStatus::Playing => SUCCESS,
        GameStatus::Backlog => Tone(|_| 0x74a9ea),
        GameStatus::Wishlist => Tone(|_| 0xe9b65c),
        GameStatus::Paused => Tone(|_| 0xa39aa5),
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
    });
    apply(Scheme::default(), cx);
    // The kit rebuilds its scrollbars on every change of its theme, the system's own included.
    cx.observe_global::<Theme>(thin_scrollbars).detach();
}

/// Paints the app, and the components of the kit, in a theme.
pub fn apply(scheme: Scheme, cx: &mut App) {
    CURRENT.store(scheme as usize, Ordering::Relaxed);
    let palette = palette();
    let hex = |value: u32| -> Hsla { rgb(value).into() };
    Theme::update(cx, |theme| {
        let colors = &mut theme.colors;
        colors.background = hex(palette.background);
        colors.foreground = hex(palette.text);
        colors.muted = hex(palette.surface);
        colors.muted_foreground = hex(palette.muted);
        colors.border = hex(palette.border);
        colors.input = hex(palette.border);
        colors.ring = hex(palette.primary);
        colors.caret = hex(palette.accent);
        colors.selection = hex(palette.primary).opacity(0.4);
        colors.popover = hex(palette.surface);
        colors.popover_foreground = hex(palette.text);
        colors.title_bar = hex(palette.background);
        colors.title_bar_border = hex(palette.border);
        colors.accent = hex(palette.raised);
        colors.accent_foreground = hex(palette.strong);
        colors.overlay = hex(palette.overlay).opacity(0.85);
        colors.progress_bar = hex(palette.primary);
        colors.skeleton = hex(palette.raised);

        colors.primary = hex(palette.primary);
        colors.primary_hover = hex(palette.primary_hover);
        colors.primary_active = hex(palette.primary_active);
        colors.primary_foreground = hex(palette.on_primary);
        colors.button_primary = hex(palette.primary);
        colors.button_primary_hover = hex(palette.primary_hover);
        colors.button_primary_active = hex(palette.primary_active);
        colors.button_primary_foreground = hex(palette.on_primary);

        colors.secondary = hex(palette.raised);
        colors.secondary_hover = hex(palette.raised_hover);
        colors.secondary_active = hex(palette.raised_active);
        colors.secondary_foreground = hex(palette.text);
        // The look of `widgets::Soft`. It is here, and not on each button, so that the kit can fade a
        // disabled one.
        colors.button = hex(palette.primary).opacity(0.16);
        colors.button_hover = hex(palette.primary).opacity(0.24);
        colors.button_active = hex(palette.primary).opacity(0.3);
        colors.button_foreground = hex(palette.accent);
        colors.danger = hex(palette.danger);
        colors.danger_active = hex(palette.danger_active);
        // The default is a red, which made the X of the window vanish into its red hover.
        colors.danger_foreground = hex(0xffffff);
    });
    thin_scrollbars(cx);
    cx.refresh_windows();
}

/// Scrollbars in the colours of the theme, thinner than the kit's and on a clear track, to fit
/// [`SCROLL_GUTTER`]. When they show is still the kit's, which follows Windows.
fn thin_scrollbars(cx: &mut App) {
    if !cx.has_global::<BaseTheme>() {
        return;
    }
    let thumb = color(MUTED).opacity(0.45);
    let thumb_hover = color(MUTED).opacity(0.8);
    let clear = hsla(0., 0., 0., 0.);
    let base = BaseTheme::global_mut(cx);
    base.scrollbar = base.scrollbar.clone().with_styles(
        ScrollbarStyles::default()
            .track(|track| track.bg(clear).border_color(clear).width(SCROLL_GUTTER))
            .track_hover(|track| track.bg(clear).border_color(clear).width(SCROLL_GUTTER))
            .track_active(|track| track.bg(clear).border_color(clear).width(SCROLL_GUTTER))
            .thumb(|bar| {
                bar.bg(thumb)
                    .width(SCROLL_THUMB)
                    .inset(px(3.))
                    .radius(SCROLL_THUMB)
            })
            .thumb_hover(|bar| {
                (bar.bg(thumb_hover).width(SCROLL_THUMB_HOVER))
                    .inset(px(2.))
                    .radius(SCROLL_THUMB_HOVER)
            })
            .thumb_active(|bar| {
                (bar.bg(thumb_hover).width(SCROLL_THUMB_HOVER))
                    .inset(px(2.))
                    .radius(SCROLL_THUMB_HOVER)
            }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As WCAG defines it.
    fn contrast(one: u32, other: u32) -> f32 {
        let luminance = |hex: u32| {
            let [_, red, green, blue] = hex.to_be_bytes().map(|byte| {
                let value = f32::from(byte) / 255.;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * red + 0.7152 * green + 0.0722 * blue
        };
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn every_theme_can_be_read() {
        for scheme in Scheme::ALL {
            let p = palette_of(scheme);
            for (text, under) in [
                (p.text, p.raised),
                (p.strong, p.selected),
                (p.accent, p.selected),
                (p.muted, p.background),
                (p.muted, p.surface),
                (p.on_primary, p.primary),
            ] {
                let ratio = contrast(text, under);
                assert!(
                    ratio >= 4.5,
                    "{scheme:?}: {text:06x} on {under:06x} is {ratio}"
                );
            }
        }
    }
}
