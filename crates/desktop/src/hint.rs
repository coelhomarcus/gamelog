//! What an element says under the pointer. The buttons of the kit show theirs centred over them; on
//! anything else GPUI opens it at the pointer, to its right, wherever that is. These are drawn as the
//! kit draws its own, and centred as they are.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{prelude::*, *};

use crate::menu::{Measured, measure};

/// From the edges of the window.
const MARGIN: Pixels = px(4.);
/// A longer text, such as an error, goes to another line.
const MAX_WIDTH: Pixels = px(360.);

pub trait Hint: StatefulInteractiveElement + ParentElement + Sized {
    fn hint(self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.hint_with(move || div().max_w(MAX_WIDTH).child(text.clone()))
    }

    /// For one that needs more than a line of text.
    fn hint_with<E: IntoElement>(self, content: impl Fn() -> E + Clone + 'static) -> Self {
        let bounds = Measured::default();
        self.child(measure(bounds.clone()))
            .tooltip(move |window, cx| {
                let content = content.clone();
                let tooltip = Tooltip::element(move |_, _| content()).build(window, cx);
                cx.new(|_| Placed {
                    over: bounds.clone(),
                    tooltip,
                })
                .into()
            })
    }
}

impl Hint for Stateful<Div> {}

/// The tooltip over the middle of its element, or below it when there is no room above.
struct Placed {
    over: Measured,
    tooltip: AnyView,
}

impl Render for Placed {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::motion::enter("tooltip", crate::motion::FAST, window, cx);
        anchored()
            .attach(self.over.get(), Anchor::TopCenter)
            .anchor(Anchor::BottomCenter)
            .snap_to_window_with_margin(MARGIN)
            .child(
                div()
                    .relative()
                    .opacity(t)
                    .top(crate::motion::distance(cx, 3.) * (1. - t))
                    .child(self.tooltip.clone()),
            )
    }
}
