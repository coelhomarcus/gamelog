//! Toasts, drawn by the app. gpui-component puts its close button at a fixed spot in the corner
//! of its toasts, so on a one-line toast the X sat above the text instead of beside it. This layer
//! lines up the icon, the text and the X on one centre line.

use crate::widgets::Button;
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::assets::IconName;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Success,
    Trophy,
    Warning,
    Error,
}

/// A button in a toast, such as "Desfazer". Clicking it also dismisses the toast.
type Action = (SharedString, Rc<dyn Fn(&mut Window, &mut App)>);

struct Toast {
    id: u64,
    appeared: Instant,
    remaining: Duration,
    resumed: Option<Instant>,
    timeout: Option<Task<()>>,
    repeats: usize,
    height: Rc<std::cell::Cell<Pixels>>,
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

pub fn finished(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    show(Kind::Trophy, message.into(), None, window, cx);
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
        if action.is_none()
            && let Some(item) = self.items.iter_mut().find(|t| {
                t.closing.is_none() && t.action.is_none() && t.kind == kind && t.message == message
            })
        {
            item.repeats += 1;
            item.remaining = SHOWN_FOR;
            let id = item.id;
            if self.hovered != Some(id) {
                self.resume(id, cx);
            }
            cx.notify();
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Toast {
            id,
            appeared: Instant::now(),
            closing: None,
            remaining: SHOWN_FOR,
            resumed: None,
            timeout: None,
            repeats: 1,
            height: Rc::default(),
            kind,
            message,
            action,
        });
        let mut live = self.items.iter().filter(|t| t.closing.is_none());
        if live.clone().count() > MAX_TOASTS
            && let Some(first) = live.next()
        {
            self.dismiss(first.id, cx);
        }
        self.resume(id, cx);
        cx.notify();
    }

    fn resume(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(t) = self
            .items
            .iter_mut()
            .find(|item| item.id == id && item.closing.is_none())
        else {
            return;
        };
        let delay = t.remaining;
        t.resumed = Some(Instant::now());
        t.timeout = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| this.dismiss(id, cx)).ok();
        }));
    }

    fn hover(&mut self, next: Option<u64>, cx: &mut Context<Self>) {
        if self.hovered == next {
            return;
        }
        if let Some(previous) = self.hovered.take() {
            self.resume(previous, cx);
        }
        if let Some(id) = next
            && let Some(t) = self
                .items
                .iter_mut()
                .find(|t| t.id == id && t.closing.is_none())
        {
            self.hovered = Some(id);
            t.timeout = None;
            if let Some(time) = t.resumed.take() {
                t.remaining = t.remaining.saturating_sub(time.elapsed());
            }
        }
        cx.notify();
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
        toast.timeout = None;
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
            Kind::Trophy => (IconName::Trophy, theme::GOLD),
            Kind::Warning => (IconName::TriangleAlert, theme::GOLD),
            Kind::Error => (IconName::CircleX, theme::DANGER),
        };
        frosted(h_flex())
            .id(("toast", id))
            .flex_none()
            .occlude()
            .relative()
            .left(crate::motion::distance(cx, 12.) * (1. - visibility))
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
                if *hovered {
                    this.hover(Some(id), cx);
                } else if this.hovered == Some(id) {
                    this.hover(None, cx);
                }
            }))
            .when(!cx.reduce_motion(), |this| {
                let remaining = toast.remaining.saturating_sub(
                    toast
                        .resumed
                        .map_or(Duration::ZERO, |start| start.elapsed()),
                );
                this.child(
                    div()
                        .absolute()
                        .left_1()
                        .bottom_0()
                        .h(px(2.))
                        .rounded_full()
                        .bg(color(tint).opacity(0.55))
                        .w(relative(
                            0.94 * remaining.as_secs_f32() / SHOWN_FOR.as_secs_f32(),
                        )),
                )
            })
            .child(crate::motion::draw(move |w, cx| {
                let t = crate::motion::enter("feedback", crate::motion::EMPHASIS, w, cx);
                let pulse = (t * std::f32::consts::PI).sin();
                let amount = if matches!(icon, IconName::Trophy) {
                    5.
                } else {
                    2.
                };
                let lift = crate::motion::distance(cx, pulse * amount);
                div()
                    .relative()
                    .size(px(15.))
                    .flex_none()
                    .top(-lift)
                    .when(
                        matches!(icon, IconName::Trophy) && !cx.reduce_motion(),
                        |el| el.children(sparks(w, cx)),
                    )
                    .child(Icon::new(icon).size(px(15.) + lift).text_color(color(tint)))
            }))
            .child(
                div()
                    .min_w_0()
                    .when(self.hovered != Some(id), |text| text.line_clamp(3))
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::TEXT))
                    .child(toast.message.clone()),
            )
            .when(toast.repeats > 1, |this| {
                this.child(crate::motion::counter(format!("×{}", toast.repeats)))
            })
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
        let exit = crate::motion::duration(cx, EXIT);
        let enter = crate::motion::duration(cx, ENTER);
        let now = Instant::now();
        self.items
            .retain(|toast| toast.closing.is_none_or(|start| now - start < exit));
        let toasts: Vec<_> = self
            .items
            .iter()
            .map(|toast| {
                let start = toast.closing.unwrap_or(toast.appeared);
                let duration = if toast.closing.is_some() { exit } else { enter };
                let opacity = if duration.is_zero() {
                    1.
                } else {
                    let standard = if toast.closing.is_some() { EXIT } else { ENTER };
                    visibility(
                        standard.mul_f32(
                            ((now - start).as_secs_f32() / duration.as_secs_f32()).min(1.),
                        ),
                        toast.closing.is_some(),
                    )
                };
                if opacity < 1. || toast.closing.is_some() || (!reduced && toast.resumed.is_some())
                {
                    window.request_animation_frame();
                }
                let height = toast.height.clone();
                let measured = height.get();
                let height_now = if measured == px(0.) {
                    0.
                } else {
                    window.with_id(("stack", toast.id), |w| {
                        crate::motion::value(
                            "height",
                            measured.into(),
                            crate::motion::NORMAL,
                            w,
                            cx,
                        )
                    })
                };
                let progress = if reduced { 1. } else { opacity };
                div()
                    .flex_none()
                    .relative()
                    .mb(px(6.) * progress)
                    .when(measured > px(0.), |el| {
                        el.h(px(height_now.max(1.)) * progress)
                    })
                    .on_children_prepainted(move |items, w, _| {
                        if let Some(child) = items.first()
                            && height.replace(child.size.height) != child.size.height
                        {
                            w.request_animation_frame();
                        }
                    })
                    .child(self.toast(toast, opacity, cx))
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
                    .children(toasts),
            )
            .with_priority(LAYER_PRIORITY)
        }))
    }
}

fn sparks(w: &mut Window, cx: &mut App) -> Option<Div> {
    let start = w.use_keyed_state("sparks", cx, |_, _| Instant::now());
    let elapsed = start.read(cx).elapsed();
    let length = crate::motion::duration(cx, Duration::from_millis(720));
    if elapsed >= length {
        return None;
    }
    w.request_animation_frame();
    let t = elapsed.as_secs_f32() / length.as_secs_f32();
    Some(div().absolute().inset_0().children((0..13).map(|i| {
        let angle = i as f32 * 2.4;
        let radius = (14. + (i % 4) as f32 * 4.) * (1. - (1. - t).powi(2));
        let size = if i % 3 == 0 { 3.5 } else { 2.2 };
        div()
            .absolute()
            .size(px(size))
            .rounded_full()
            .left(px(6. + angle.cos() * radius))
            .top(px(6. + angle.sin() * radius - 21. * t + 28. * t * t))
            .bg(color(theme::GOLD).opacity((1. - t * t) * 0.97))
    })))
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
