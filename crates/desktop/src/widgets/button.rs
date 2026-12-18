//! A kit button with app-wide motion, preserving its hit target and keyboard semantics.
use super::{Glassy, glass};
use crate::motion;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable, Icon, Selectable, Sizable, Size,
    button::{Button as Native, ButtonRounded, ButtonVariant, ButtonVariants},
};
use gpui_kit::{prelude::*, *};

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    inner: Native,
    glass: bool,
    tint: Option<Hsla>,
    disabled: bool,
    busy: bool,
    caret: bool,
    glyph: Option<(Icon, f32, f32)>,
}
impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            inner: Native::new(id.clone()),
            id,
            glass: false,
            tint: None,
            disabled: false,
            busy: false,
            caret: false,
            glyph: None,
        }
    }
    /// Keep the glass gradient and its feedback when the fill carries meaning.
    pub fn tinted_glass(mut self, tint: Hsla) -> Self {
        self.tint = Some(tint);
        self.glassy()
    }
    pub fn label(mut self, v: impl Into<SharedString>) -> Self {
        self.inner = self.inner.label(v);
        self
    }
    pub fn tooltip(self, v: impl Into<SharedString>) -> Self {
        crate::hint::Hint::hint(self, v)
    }
    pub fn compact(mut self) -> Self {
        self.inner = self.inner.compact();
        self
    }
    pub fn icon(mut self, v: impl Into<Icon>) -> Self {
        self.inner = self.inner.icon(v.into());
        self
    }
    pub(super) fn glyph(mut self, icon: Icon, turn: f32, offset: f32) -> Self {
        self.glyph = Some((icon, turn, offset));
        self
    }
    pub fn rounded(mut self, v: impl Into<ButtonRounded>) -> Self {
        self.inner = self.inner.rounded(v);
        self
    }
    pub fn loading(mut self, v: bool) -> Self {
        self.busy = v;
        self.inner = self.inner.loading(v);
        self
    }
    pub fn dropdown_caret(mut self, v: bool) -> Self {
        self.caret = v;
        self
    }
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.inner = self.inner.on_click(handler);
        self
    }
}
impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}
impl ParentElement for Button {
    fn extend(&mut self, items: impl IntoIterator<Item = AnyElement>) {
        self.inner.extend(items)
    }
}
impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner.interactivity()
    }
}
impl StatefulInteractiveElement for Button {}
impl crate::hint::Hint for Button {}
impl Disableable for Button {
    fn disabled(mut self, v: bool) -> Self {
        self.disabled = v;
        self.inner = self.inner.disabled(v);
        self
    }
}
impl Selectable for Button {
    fn selected(mut self, v: bool) -> Self {
        self.inner = self.inner.selected(v);
        self
    }
    fn is_selected(&self) -> bool {
        self.inner.is_selected()
    }
}
impl Sizable for Button {
    fn with_size(mut self, v: impl Into<Size>) -> Self {
        self.inner = self.inner.with_size(v);
        self
    }
}
impl ButtonVariants for Button {
    fn with_variant(mut self, v: ButtonVariant) -> Self {
        self.inner = self.inner.with_variant(v);
        self
    }
}
impl Glassy for Button {
    fn glassy(mut self) -> Self {
        self.inner = self.inner.glassy();
        self.glass = true;
        self
    }
    fn glassy_open(mut self, open: bool) -> Self {
        self.inner = self.inner.glassy_open(open);
        self.glass = true;
        self
    }
    fn accented(mut self) -> Self {
        self.inner = self.inner.accented();
        self
    }
}

impl RenderOnce for Button {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        w.with_id(self.id, |w| {
            let (pointer, hover, press) = motion::pointer(w, cx);
            let open = motion::value(
                "selected",
                u8::from(self.inner.is_selected()) as f32,
                motion::NORMAL,
                w,
                cx,
            );
            let dim = motion::value(
                "disabled",
                u8::from(self.disabled || self.busy) as f32,
                motion::FAST,
                w,
                cx,
            );
            let light = hover.max(open) * (1. - dim);
            let over = pointer.clone();
            let down = pointer.clone();
            let mut button = self
                .inner
                .relative()
                .top(motion::distance(cx, press))
                .opacity(1. - 0.18 * dim)
                .on_hover(move |v, w, cx| {
                    over.update(cx, |p, _| {
                        p.over = *v;
                        p.down &= *v
                    });
                    w.refresh()
                })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    down.update(cx, |p, _| p.down = true);
                    w.refresh()
                })
                .on_mouse_up(MouseButton::Left, move |_, w, cx| {
                    pointer.update(cx, |p, _| p.down = false);
                    w.refresh()
                });
            if let Some(tint) = self.tint {
                let (old, t) = motion::changed("glass-tint", tint, motion::MEDIUM, w, cx);
                let tint = old.map_or(tint, |from| from.blend(tint.opacity(t)));
                button = button
                    .text_color(crate::theme::color(crate::theme::STRONG))
                    .border_color(tint.opacity(0.62 + light * 0.25))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(tint.opacity(0.46 + light * 0.12 - press * 0.1), 0.),
                        linear_color_stop(tint.opacity(0.22 + light * 0.10 - press * 0.04), 1.),
                    ));
            } else if self.glass {
                button = button
                    .border_color(glass::light(0.09 + 0.15 * light))
                    .bg(glass::fill(
                        0.075 + light * 0.075 + press * 0.04,
                        0.03 + 0.05 * light + press * 0.06,
                    ));
            }
            if let Some((icon, turn, x)) = self.glyph {
                let rotation = if cx.reduce_motion() {
                    0.
                } else {
                    turn * (light - press)
                };
                button = button.child(
                    div()
                        .relative()
                        .left(motion::distance(cx, x * light))
                        .child(icon.transform(Transformation::rotate(percentage(rotation)))),
                );
            }
            if self.caret {
                let angle = if cx.reduce_motion() { 0. } else { open * 0.5 };
                button = button.child(
                    Icon::new(IconName::ChevronDown)
                        .size(px(12.))
                        .transform(Transformation::rotate(percentage(angle))),
                );
            }
            button
        })
    }
}
