//! The description, the notes and the screenshots of the game.

use gpui_kit::component::{
    Sizable as _, Theme,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use super::SIDE_WIDTH;
use crate::{
    api::Subject,
    state::Presentation,
    views::{
        gallery::{self, open_viewer},
        tiles::PAGE_PADDING,
        translation,
    },
    widgets::{placeholder, section_title},
};

/// Lines of a long text shown before "Ler mais".
const TEXT_LINES: usize = 6;
/// Of the size of the text, as the body of a text section is set.
const LINE_HEIGHT: f32 = 1.6;

/// The summary, which may be read in Portuguese when it is in English.
pub(super) fn about_section(
    key: &str,
    summary: Option<&String>,
    column_width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let readable = translation::readable(&format!("game-{key}"), summary?, window, cx);
    text_section(
        key,
        "Sobre",
        Some(&readable.text),
        Around {
            aside: readable.switch,
            note: readable.note,
        },
        column_width,
        window,
        cx,
    )
}

/// What a text section shows besides its text.
#[derive(Default)]
pub(super) struct Around {
    /// Beside the title.
    pub(super) aside: Option<AnyElement>,
    /// Under the text.
    pub(super) note: Option<AnyElement>,
}

pub(super) fn text_section(
    key: &str,
    title: &'static str,
    text: Option<&String>,
    around: Around,
    column_width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let text = text.filter(|text| !text.trim().is_empty())?.clone();
    let long = line_count(&text, column_width, window, cx) > TEXT_LINES;
    // GPUI clamps each paragraph on its own, so a text of short paragraphs would never be cut:
    // the height is what cuts it.
    let clamped = Theme::global(cx).font_size * LINE_HEIGHT * TEXT_LINES as f32;
    // Lives while the page is shown, so a text opens collapsed each time the game is opened.
    let open = window.use_keyed_state(
        SharedString::from(format!("text-{key}-{title}")),
        cx,
        |_, _| false,
    );
    let is_open = *open.read(cx);
    Some(
        v_flex()
            .gap_2()
            .w(column_width)
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(section_title(title))
                    .children(around.aside),
            )
            .child(
                div()
                    .line_height(relative(LINE_HEIGHT))
                    .when(long && !is_open, |this| {
                        this.max_h(clamped).overflow_hidden()
                    })
                    .child(text),
            )
            .children(around.note)
            .when(long, |this| {
                this.child(
                    div().child(
                        Button::new(SharedString::from(format!("read-more-{title}")))
                            .ghost()
                            .small()
                            .label(if is_open { "Ler menos" } else { "Ler mais" })
                            .on_click(move |_, _, cx| {
                                open.update(cx, |open, cx| {
                                    *open = !*open;
                                    cx.notify();
                                });
                            }),
                    ),
                )
            }),
    )
}

/// How many lines a text takes at a width, wrapped as it will be painted in the body font. A
/// guess from the number of characters offered "Ler mais" on texts that were already whole.
fn line_count(text: &str, width: Pixels, window: &Window, cx: &App) -> usize {
    let theme = Theme::global(cx);
    let run = TextRun {
        len: text.len(),
        font: font(theme.font_family.clone()),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window.text_system().shape_text(
        SharedString::from(text.to_owned()),
        theme.font_size,
        &[run],
        Some(width),
        None,
    );
    match shaped {
        Ok(lines) => lines
            .iter()
            .map(|line| line.wrap_boundaries().len() + 1)
            .sum(),
        // Without a layout, offering to open the text costs less than hiding part of it.
        Err(_) => usize::MAX,
    }
}

/// Width of the column with the description, notes and achievements. The page lays its columns
/// out from its own width, so this follows from it.
pub(super) fn text_column_width(page_width: Pixels, is_wide: bool) -> Pixels {
    let facts = if is_wide { px(210. + 40.) } else { px(0.) };
    // Page padding, cover column and its gap, and the facts column.
    page_width - PAGE_PADDING * 2. - SIDE_WIDTH - px(32.) - facts
}

/// The first screenshots, each opening the viewer. Nothing when no store has any: there is nothing
/// the user could do about it here.
pub(super) fn screenshots(
    subject: Subject,
    entry: Presentation,
    text_width: Pixels,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    const COLUMNS: usize = 3;
    const ROWS: usize = 2;
    const SPACE: Pixels = px(10.);
    let first = COLUMNS * ROWS;
    let width = ((text_width - SPACE * (COLUMNS - 1) as f32) / COLUMNS as f32).floor();
    let height = (width * 9. / 16.).floor();
    let grid = || h_flex().flex_wrap().gap(SPACE);
    let (count, body) = match entry {
        Presentation::Failed(_) => return None,
        Presentation::Pending => (
            0,
            grid().children((0..COLUMNS).map(|_| placeholder().w(width).h(height))),
        ),
        Presentation::Ready(showcase) => {
            let (shots, _) = gallery::shown(&showcase.screenshots, cx);
            if shots.is_empty() {
                return None;
            }
            let thumbs: Vec<_> = shots
                .iter()
                .take(first)
                .enumerate()
                .map(|(index, shot)| {
                    let subject = subject.clone();
                    gallery::thumb(("screenshot", index), shot, width, height, cx)
                        .hover(|this| this.opacity(0.85))
                        .on_click(move |_, window, cx| {
                            open_viewer("Screenshots", subject.clone(), index, window, cx);
                        })
                })
                .collect();
            (shots.len(), grid().children(thumbs))
        }
    };
    Some(
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(section_title("Screenshots"))
                    .when(count > first, |this| {
                        this.child(
                            Button::new("all-screenshots")
                                .ghost()
                                .small()
                                .label(format!("Ver todas ({count})"))
                                .on_click(move |_, window, cx| {
                                    open_viewer("Screenshots", subject.clone(), 0, window, cx);
                                }),
                        )
                    }),
            )
            .child(body),
    )
}
