//! Toasts, drawn by the app. gpui-component puts its close button at a fixed spot in the corner
//! of its toasts, so on a one-line toast the X sat above the text instead of beside it. This layer
//! lines up the icon, the text and the X on one centre line.

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::assets::IconName;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::{Icon, Sizable as _, button::Button, h_flex, v_flex};
use gpui_kit::{prelude::*, *};

use crate::{
    theme::{self, TypeScale as _, color},
    widgets::{Glassy as _, ICON_BUTTON, frosted, icon_only},
};

/// How long a toast stays when the pointer is not on it.
const SHOWN_FOR: Duration = Duration::from_secs(5);
const WIDTH: Pixels = px(292.);
const ENTER: Duration = Duration::from_millis(170);
const EXIT: Duration = Duration::from_millis(130);
/// Below the title bar, as gpui-component placed its toasts.
const TOP: Pixels = px(50.);
const MARGIN: Pixels = px(16.);
const MAX_TOASTS: usize = 3;
/// Above every dialog: gpui-component defers its dialogs at 10 and up.
const LAYER_PRIORITY: usize = 1000;

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Success,
    Warning,
    Error,
}

/// A button in a toast, such as "Desfazer". Clicking it also dismisses the toast.
type Action = (SharedString, Rc<dyn Fn(&mut Window, &mut App)>);

struct Toast {
    id: u64,
    appeared: Instant,
    closing: Option<Instant>,
    kind: Kind,
    message: SharedString,
    action: Option<Action>,
}

pub struct Toasts {
    next_id: u64,
    items: Vec<Toast>,
    /// A toast stays while the pointer is on it, so it can be read to the end.
    hovered: Option<u64>,
}

pub fn init(cx: &mut App) {
    Root::register_plugin::<Toasts>(cx, |_, _| Toasts {
        next_id: 0,
        items: Vec::new(),
        hovered: None,
    });
}

pub fn success(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    show(Kind::Success, message.into(), None, window, cx);
}

/// A success that can be taken back, as long as the toast is there.
pub fn success_with_undo(
    message: impl Into<SharedString>,
    undo: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let action: Action = ("Desfazer".into(), Rc::new(undo));
    show(Kind::Success, message.into(), Some(action), window, cx);
}

pub fn warning(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    show(Kind::Warning, message.into(), None, window, cx);
}

pub fn error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    show(Kind::Error, message.into(), None, window, cx);
}

fn show(
    kind: Kind,
    message: SharedString,
    action: Option<Action>,
    window: &mut Window,
    cx: &mut App,
) {
    let toasts = window
        .root::<Root>()
        .flatten()
        .and_then(|root| root.read(cx).plugin::<Toasts>());
    if let Some(toasts) = toasts {
        toasts.update(cx, |toasts, cx| toasts.push(kind, message, action, cx));
    }
}

impl Toasts {
    fn push(
        &mut self,
        kind: Kind,
        message: SharedString,
        action: Option<Action>,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Toast {
            id,
            appeared: Instant::now(),
            closing: None,
            kind,
            message,
            action,
        });
        if self.items.len() > MAX_TOASTS {
            let oldest = self.items.remove(0);
            if self.hovered == Some(oldest.id) {
                self.hovered = None;
            }
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SHOWN_FOR).await;
                let waiting = this.update(cx, |toasts, cx| {
                    if toasts.hovered == Some(id) {
                        return true;
                    }
                    toasts.dismiss(id, cx);
                    false
                });
                if !matches!(waiting, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// An action can only run once, even if clicked again during the fade.
    fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        let Some(toast) = self
            .items
            .iter_mut()
            .find(|toast| toast.id == id && toast.closing.is_none())
        else {
            return false;
        };
        toast.closing = Some(Instant::now());
        if self.hovered == Some(id) {
            self.hovered = None;
        }
        cx.notify();
        true
    }

    fn toast(
        &self,
        toast: &Toast,
        visibility: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = toast.id;
        let (icon, tint) = match toast.kind {
            Kind::Success => (IconName::CircleCheck, theme::SUCCESS),
            Kind::Warning => (IconName::TriangleAlert, theme::GOLD),
            Kind::Error => (IconName::CircleX, theme::DANGER),
        };
        frosted(h_flex())
            .id(("toast", id))
            .occlude()
            .relative()
            .left(px(12.) * (1. - visibility))
            .opacity(visibility)
            .max_w(WIDTH)
            .items_center()
            .gap_2()
            .py_1p5()
            .pl_2p5()
            .pr_1p5()
            .rounded(theme::RADIUS)
            .shadow_md()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered
                    && this
                        .items
                        .iter()
                        .any(|item| item.id == id && item.closing.is_none())
                {
                    this.hovered = Some(id);
                } else if this.hovered == Some(id) {
                    this.hovered = None;
                }
                cx.notify();
            }))
            .child(
                Icon::new(icon)
                    .size(px(15.))
                    .flex_none()
                    .text_color(color(tint)),
            )
            .child(
                div()
                    .min_w_0()
                    .when(self.hovered != Some(id), |text| text.line_clamp(3))
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::TEXT))
                    .child(toast.message.clone()),
            )
            .children(toast.action.clone().map(|(label, run)| {
                Button::new(("toast-action", id))
                    .glassy()
                    .small()
                    .flex_none()
                    .label(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.dismiss(id, cx) {
                            run(window, cx);
                        }
                    }))
            }))
            .child(
                icon_only(
                    Button::new(("toast-close", id)).glassy().small(),
                    IconName::Close,
                    ICON_BUTTON,
                )
                .flex_none()
                .tooltip("Fechar aviso")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.dismiss(id, cx);
                })),
            )
    }
}

impl RootPlugin for Toasts {
    fn has_open_layers(&self, _: &App) -> bool {
        !self.items.is_empty()
    }
}

fn visibility(elapsed: Duration, closing: bool) -> f32 {
    let duration = if closing { EXIT } else { ENTER };
    let part = (elapsed.as_secs_f32() / duration.as_secs_f32()).min(1.);
    if closing {
        1. - part.powi(2)
    } else {
        1. - (1. - part).powi(3)
    }
}

impl Render for Toasts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reduced = cx.reduce_motion();
        let now = Instant::now();
        self.items.retain(|toast| {
            toast
                .closing
                .is_none_or(|start| !reduced && now - start < EXIT)
        });
        let toasts: Vec<_> = self
            .items
            .iter()
            .map(|toast| {
                let start = toast.closing.unwrap_or(toast.appeared);
                let opacity = if reduced {
                    1.
                } else {
                    visibility(now - start, toast.closing.is_some())
                };
                if opacity < 1. || toast.closing.is_some() {
                    window.request_animation_frame();
                }
                self.toast(toast, opacity, cx)
            })
            .collect();
        div().size_full().children((!toasts.is_empty()).then(|| {
            deferred(
                v_flex()
                    .absolute()
                    .top(TOP)
                    .right(MARGIN)
                    .w(WIDTH)
                    .items_end()
                    .gap_1p5()
                    .children(toasts),
            )
            .with_priority(LAYER_PRIORITY)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, ENTER, EXIT, visibility};

    #[test]
    fn toast_fades_in_and_out_once() {
        assert_eq!(visibility(Duration::ZERO, false), 0.);
        assert_eq!(visibility(ENTER * 2, false), 1.);
        assert_eq!(visibility(Duration::ZERO, true), 1.);
        assert_eq!(visibility(EXIT * 2, true), 0.);
        assert!(visibility(ENTER / 2, false) > visibility(ENTER / 4, false));
        assert!(visibility(EXIT / 2, true) < visibility(EXIT / 4, true));
    }
}
