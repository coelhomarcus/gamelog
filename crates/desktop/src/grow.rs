//! A block that eases to the height of its content when the content changes, instead of jumping to
//! it: a placeholder that gives way to a longer or shorter text, a card that gains lines. What is
//! under it moves with it.
//!
//! The block holds the height it last measured, so on the frame the content changes nothing moves:
//! the new content is measured there, and the next frames go from the height shown to the new one.

use std::time::{Duration, Instant};

use gpui_kit::component::v_flex;
use gpui_kit::{
    App, Div, ElementId, IntoElement, ParentElement as _, Pixels, Size, Styled as _, Window, div,
    prelude::FluentBuilder as _,
};
#[cfg(test)]
use gpui_kit::{px, size};

const DURATION: Duration = Duration::from_millis(220);

#[derive(Default)]
struct Height {
    /// Of the content, as it was last laid out.
    content: Option<Pixels>,
    /// A change of width is the window being resized, which the block follows at once.
    width: Option<Pixels>,
    motion: Option<Motion>,
}

#[derive(Clone, Copy)]
struct Motion {
    from: Pixels,
    to: Pixels,
    start: Instant,
}

impl Motion {
    fn at(&self, now: Instant) -> Option<Pixels> {
        let done = now.saturating_duration_since(self.start).as_secs_f32() / DURATION.as_secs_f32();
        (done < 1.).then(|| {
            // Quick at first and settling at the end, as something that was let go.
            let eased = 1. - (1. - done).powi(3);
            self.from + (self.to - self.from) * eased
        })
    }
}

impl Height {
    fn shown(&self, now: Instant) -> Option<Pixels> {
        (self.motion)
            .and_then(|motion| motion.at(now))
            .or(self.content)
    }

    /// Whether the block has to be drawn again.
    fn measured(&mut self, size: Size<Pixels>, now: Instant, still: bool) -> bool {
        if self.content == Some(size.height) {
            return false;
        }
        let shown = self.shown(now);
        let resized = self.width.replace(size.width) != Some(size.width);
        self.content = Some(size.height);
        self.motion = match shown {
            Some(from) if !resized && !still => Some(Motion {
                from,
                to: size.height,
                start: now,
            }),
            _ => None,
        };
        true
    }
}

/// `content` in a block of the width it is given, whose height follows the content's.
pub fn grow(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let state = window.use_keyed_state(id, cx, |_, _| Height::default());
    let now = Instant::now();
    let height = state.read(cx);
    if height.motion.is_some_and(|motion| motion.at(now).is_some()) {
        window.request_animation_frame();
    }
    let shown = height.shown(now);
    let still = cx.reduce_motion();
    v_flex()
        .overflow_hidden()
        .when_some(shown, |this, height| this.h(height))
        .on_children_prepainted(move |bounds, window, cx| {
            let Some(content) = bounds.first() else {
                return;
            };
            let changed = state.update(cx, |height, _| {
                height.measured(content.size, Instant::now(), still)
            });
            if changed {
                // A notice given while the window draws is dropped, which left the block at its
                // old height until something else drew the window again. So it waits for the frame.
                let state = state.clone();
                window.on_next_frame(move |_, cx| state.update(cx, |_, cx| cx.notify()));
            }
        })
        // Its own height, whatever the block is showing.
        .child(div().flex_none().w_full().child(content))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size_of(height: f32) -> Size<Pixels> {
        size(px(300.), px(height))
    }

    #[test]
    fn the_first_content_shows_at_once() {
        let mut height = Height::default();
        let now = Instant::now();
        assert!(height.measured(size_of(80.), now, false));
        assert!(height.motion.is_none());
        assert_eq!(height.shown(now), Some(px(80.)));
    }

    #[test]
    fn a_new_height_is_reached_over_time() {
        let mut height = Height::default();
        let now = Instant::now();
        height.measured(size_of(80.), now, false);
        assert!(height.measured(size_of(200.), now, false));
        assert_eq!(height.shown(now), Some(px(80.)));
        let halfway = height.shown(now + DURATION / 2).unwrap_or_default();
        assert!(px(80.) < halfway && halfway < px(200.));
        assert_eq!(height.shown(now + DURATION), Some(px(200.)));
    }

    #[test]
    fn a_change_midway_starts_where_it_is() {
        let mut height = Height::default();
        let now = Instant::now();
        height.measured(size_of(80.), now, false);
        height.measured(size_of(200.), now, false);
        let later = now + DURATION / 2;
        let midway = height.shown(later);
        height.measured(size_of(40.), later, false);
        assert_eq!(height.shown(later), midway);
    }

    #[test]
    fn a_resize_or_reduced_motion_jumps() {
        let mut height = Height::default();
        let now = Instant::now();
        height.measured(size_of(80.), now, false);
        height.measured(size(px(500.), px(120.)), now, false);
        assert!(height.motion.is_none());
        height.measured(size(px(500.), px(160.)), now, true);
        assert!(height.motion.is_none());
        assert_eq!(height.shown(now), Some(px(160.)));
    }

    #[test]
    fn the_same_height_draws_nothing_again() {
        let mut height = Height::default();
        let now = Instant::now();
        height.measured(size_of(80.), now, false);
        assert!(!height.measured(size_of(80.), now, false));
    }
}
