//! The description, the notes and the screenshots of the game.

use crate::widgets::Button;
use gpui_kit::component::{Theme, h_flex, v_flex};
use gpui_kit::{prelude::*, *};

use crate::{
    api::Subject,
    state::Presentation,
    views::{
        gallery::{self, Source, open_viewer},
        translation,
    },
    widgets::{Glassy as _, placeholder, section_row, section_title},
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
            .gap_3()
            .w(column_width)
            .child(section_row(section_title(title), around.aside))
            .child(crate::grow::grow(
                SharedString::from(format!("height-{key}-{title}")),
                div()
                    .line_height(relative(LINE_HEIGHT))
                    .when(long && !is_open, |this| {
                        this.max_h(clamped).overflow_hidden()
                    })
                    .child(text),
                window,
                cx,
            ))
            .children(around.note)
            .when(long, |this| {
                this.child(
                    h_flex().child(
                        Button::new(SharedString::from(format!("read-more-{title}")))
                            .glassy()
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

/// "Imagens da Loja": the first screenshots of the stores, each opening the viewer. Nothing when no store has any: there is nothing
/// the user could do about it here.
pub(super) fn screenshots(
    subject: Subject,
    entry: Presentation,
    text_width: Pixels,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    // One row: they are to see the game at a glance, and the rest opens over the page.
    const COLUMNS: usize = 3;
    const SPACE: Pixels = px(10.);
    let first = COLUMNS;
    let width = ((text_width - SPACE * (COLUMNS - 1) as f32) / COLUMNS as f32).floor();
    let height = (width * 9. / 16.).floor();
    // The columns share the whole width, so the last one ends where the title line does.
    let grid = || div().grid().grid_cols(COLUMNS as u16).gap(SPACE);
    let (count, body) = match entry {
        Presentation::Failed(_) => return None,
        Presentation::Pending => (
            0,
            grid().children((0..COLUMNS).map(|_| placeholder().w_full().h(height))),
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
                        .w_full()
                        .hover(|this| this.opacity(0.85))
                        .on_click(move |_, window, cx| {
                            open_viewer(Source::Store(subject.clone()), index, window, cx);
                        })
                })
                .collect();
            (shots.len(), grid().children(thumbs))
        }
    };
    Some(
        v_flex()
            .gap_3()
            .child(section_row(
                section_title("Imagens da Loja"),
                (count > first).then(|| {
                    Button::new("all-screenshots")
                        .glassy()
                        .label(format!("Ver todas ({count})"))
                        .on_click(move |_, window, cx| {
                            open_viewer(Source::Store(subject.clone()), 0, window, cx);
                        })
                        .into_any_element()
                }),
            ))
            .child(body),
    )
}
