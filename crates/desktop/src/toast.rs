//! Toasts, drawn by the app. gpui-component puts its close button at a fixed spot in the corner
//! of its toasts, so on a one-line toast the X sat above the text instead of beside it. This layer
//! lines up the icon, the text and the X on one centre line.

use std::{rc::Rc, time::Duration};

use gpui_kit::assets::IconName;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    theme::{self, TypeScale as _, color},
    widgets::{ICON_BUTTON, Soft as _, icon_only},
};

/// How long a toast stays when the pointer is not on it.
const SHOWN_FOR: Duration = Duration::from_secs(5);
/// A question waits longer: the user may be busy starting the game it is about.
const OFFER_SHOWN_FOR: Duration = Duration::from_secs(15);
const WIDTH: Pixels = px(380.);
/// Below the title bar, as gpui-component placed its toasts.
const TOP: Pixels = px(50.);
const MARGIN: Pixels = px(16.);
const MAX_TOASTS: usize = 5;
/// Above every dialog: gpui-component defers its dialogs at 10 and up.
const LAYER_PRIORITY: usize = 1000;

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Success,
    Warning,
    Error,
    /// Something the app could do, which waits for the user to say yes.
    Offer,
    /// An offer with something to lose.
    Risk,
}

/// A button in a toast, such as "Desfazer". Clicking it also dismisses the toast.
type Action = (SharedString, Rc<dyn Fn(&mut Window, &mut App)>);

struct Toast {
    id: u64,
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

/// Asks before doing something the user may not want, such as changing a game they started.
pub fn offer(
    message: impl Into<SharedString>,
    label: impl Into<SharedString>,
    accept: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let action: Action = (label.into(), Rc::new(accept));
    show(Kind::Offer, message.into(), Some(action), window, cx);
}

/// [`offer`] of something that may cost the user what they have not saved.
pub fn offer_at_risk(
    message: impl Into<SharedString>,
    label: impl Into<SharedString>,
    accept: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let action: Action = (label.into(), Rc::new(accept));
    show(Kind::Risk, message.into(), Some(action), window, cx);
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
            kind,
            message,
            action,
        });
        if self.items.len() > MAX_TOASTS {
            self.items.remove(0);
        }
        cx.notify();
        let shown_for = match kind {
            Kind::Offer | Kind::Risk => OFFER_SHOWN_FOR,
            _ => SHOWN_FOR,
        };
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(shown_for).await;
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

    fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.items.retain(|toast| toast.id != id);
        if self.hovered == Some(id) {
            self.hovered = None;
        }
        cx.notify();
    }

    fn toast(&self, toast: &Toast, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = toast.id;
        let group = SharedString::from(format!("toast-{id}"));
        let (icon, tint) = match toast.kind {
            Kind::Success => (IconName::CircleCheck, theme::SUCCESS),
            Kind::Warning | Kind::Risk => (IconName::TriangleAlert, theme::GOLD),
            Kind::Error => (IconName::CircleX, theme::DANGER),
            Kind::Offer => (IconName::Play, theme::ACCENT),
        };
        h_flex()
            .id(("toast", id))
            .group(group.clone())
            .occlude()
            .w_full()
            .items_center()
            .gap_3()
            .py_3()
            .pl_4()
            .pr_2p5()
            .bg(color(theme::SURFACE))
            .border_1()
            .border_color(color(theme::BORDER))
            .rounded(theme::RADIUS_XL)
            .shadow_lg()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hovered = Some(id);
                } else if this.hovered == Some(id) {
                    this.hovered = None;
                }
                cx.notify();
            }))
            .child(
                Icon::new(icon)
                    .size(px(16.))
                    .flex_none()
                    .text_color(color(tint)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::TEXT))
                    .child(toast.message.clone()),
            )
            .children(toast.action.clone().map(|(label, run)| {
                Button::new(("toast-action", id))
                    .soft()
                    .small()
                    .flex_none()
                    .label(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.dismiss(id, cx);
                        run(window, cx);
                    }))
            }))
            .child(
                div()
                    .flex_none()
                    .invisible()
                    .group_hover(group, |this| this.visible())
                    .child(
                        icon_only(
                            Button::new(("toast-close", id)).secondary().small(),
                            IconName::Close,
                            ICON_BUTTON,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.dismiss(id, cx))),
                    ),
            )
    }
}

impl RootPlugin for Toasts {
    fn has_open_layers(&self, _: &App) -> bool {
        !self.items.is_empty()
    }
}

impl Render for Toasts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toasts: Vec<_> = self
            .items
            .iter()
            .map(|toast| self.toast(toast, cx))
            .collect();
        div().size_full().children((!toasts.is_empty()).then(|| {
            deferred(
                v_flex()
                    .absolute()
                    .top(TOP)
                    .right(MARGIN)
                    .w(WIDTH)
                    .gap_2()
                    .children(toasts),
            )
            .with_priority(LAYER_PRIORITY)
        }))
    }
}
