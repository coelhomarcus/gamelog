//! The menus of the app: the gear of a page, a right click on a game, the order of a list. The kit
//! has menus of its own, but their lines are fixed at a size too small to read at a glance and their
//! shadow barely shows; these are as Steam draws its own, in the colours of the theme.
//!
//! A menu is built when it opens, from what the state is then, and only one is open at a time: what
//! is behind it takes no click until it closes.

use std::{cell::Cell, rc::Rc};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, h_flex,
    scroll::{Scrollbar, ScrollbarMode},
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    theme::{self, TypeScale as _, color},
    widgets::{accent_sheen, frosted, sheen},
};

/// Above the dialogs of the kit, which are deferred at 10 and up, and below the toasts.
const PRIORITY: usize = 500;
/// From the edges of the window.
const MARGIN: Pixels = px(8.);
/// Between a menu and the button that opened it.
const GAP: Pixels = px(4.);
const MIN_WIDTH: Pixels = px(180.);
const MAX_WIDTH: Pixels = px(420.);
/// Around the lines, inside the border.
const PADDING: Pixels = px(4.);

type Action = Rc<dyn Fn(&mut Window, &mut App)>;
type Build = Rc<dyn Fn(&mut Window, &mut App) -> Menu>;
/// Where an element keeps its bounds as it is drawn.
pub type Measured = Rc<Cell<Bounds<Pixels>>>;

/// What a menu offers, in order.
#[derive(Default)]
pub struct Menu {
    entries: Vec<Entry>,
    min_width: Option<Pixels>,
}

enum Entry {
    Item(MenuItem),
    Separator,
    /// The name of the group of lines that follow it, up to the next one.
    Header(SharedString),
    Submenu {
        icon: IconName,
        label: SharedString,
        menu: Menu,
    },
}

impl Menu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn min_w(mut self, width: Pixels) -> Self {
        self.min_width = Some(width);
        self
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(Entry::Item(item));
        self
    }

    /// A line between groups. One at an end, or beside another, is not drawn, so a group that turns
    /// out empty leaves no trace.
    pub fn separator(mut self) -> Self {
        self.entries.push(Entry::Separator);
        self
    }

    /// Names the lines that follow, up to the next header or line between groups. One that names
    /// nothing is not drawn.
    pub fn header(mut self, title: impl Into<SharedString>) -> Self {
        self.entries.push(Entry::Header(title.into()));
        self
    }

    pub fn submenu(mut self, icon: IconName, label: impl Into<SharedString>, menu: Menu) -> Self {
        if !menu.is_empty() {
            self.entries.push(Entry::Submenu {
                icon,
                label: label.into(),
                menu,
            });
        }
        self
    }

    pub fn is_empty(&self) -> bool {
        self.entries
            .iter()
            .all(|entry| matches!(entry, Entry::Separator | Entry::Header(_)))
    }

    /// The entries that are drawn, by their place in `entries`.
    fn shown(&self) -> Vec<usize> {
        let mut shown: Vec<usize> = Vec::new();
        let names_something = |index: usize| {
            (self.entries[index + 1..].iter())
                .take_while(|entry| !matches!(entry, Entry::Separator | Entry::Header(_)))
                .any(|entry| matches!(entry, Entry::Item(_) | Entry::Submenu { .. }))
        };
        for (index, entry) in self.entries.iter().enumerate() {
            if matches!(entry, Entry::Header(_)) && !names_something(index) {
                continue;
            }
            let follows_separator = shown
                .last()
                .is_none_or(|last| matches!(self.entries[*last], Entry::Separator));
            if matches!(entry, Entry::Separator) && follows_separator {
                continue;
            }
            shown.push(index);
        }
        if shown
            .last()
            .is_some_and(|last| matches!(self.entries[*last], Entry::Separator))
        {
            shown.pop();
        }
        shown
    }
}

impl FluentBuilder for Menu {}

/// A line that does something.
pub struct MenuItem {
    label: SharedString,
    icon: Box<Icon>,
    checked: bool,
    action: Option<Action>,
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>, icon: impl Into<Icon>) -> Self {
        Self {
            label: label.into(),
            icon: Box::new(icon.into()),
            checked: false,
            action: None,
        }
    }

    /// The option in use, among others of its kind.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Runs once the menu has closed, so that a dialog it opens takes the focus.
    pub fn on_click(mut self, action: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.action = Some(Rc::new(action));
        self
    }
}

/// Where the open menu is, and how the element that opened it knows.
#[derive(Default)]
struct Slot {
    open: Option<Open>,
    leaving: Option<Open>,
    cleanup: Option<Task<()>>,
    /// Of the element, as it was last drawn: a dropdown opens below it.
    bounds: Measured,
}

struct Open {
    view: Entity<MenuView>,
    place: Place,
}

#[derive(Clone, Copy)]
enum Place {
    /// Where the pointer was.
    At(Point<Pixels>),
    /// Below an element, with this corner of the menu on the same corner of it.
    Below(Bounds<Pixels>, Anchor),
}

fn open(slot: &Entity<Slot>, place: Place, build: &Build, window: &mut Window, cx: &mut App) {
    let mut menu = build(window, cx);
    if menu.is_empty() {
        return;
    }
    if let Place::Below(bounds, _) = place {
        // Never narrower than what opened it, so that both sides line up below a wide button.
        let width = menu.min_width.unwrap_or(MIN_WIDTH).max(bounds.size.width);
        menu.min_width = Some(width.min(MAX_WIDTH));
    }
    let previous = window.focused(cx).map(|handle| handle.downgrade());
    let close: Action = {
        let slot = slot.downgrade();
        Rc::new(move |window, cx| {
            if let Some(focus) = previous.as_ref().and_then(WeakFocusHandle::upgrade) {
                window.focus(&focus, cx);
            }
            slot.update(cx, |slot, cx| {
                let Some(open) = slot.open.take() else {
                    return;
                };
                let duration = crate::motion::duration(cx, crate::motion::FAST);
                if !duration.is_zero() {
                    // Keyboard activation may still hold a mutable borrow of this menu.
                    let view = open.view.clone();
                    cx.defer(move |cx| {
                        view.update(cx, |menu, cx| {
                            menu.closing = true;
                            menu.submenu = None;
                            cx.notify();
                        })
                    });
                    slot.leaving = Some(open);
                    slot.cleanup = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(duration).await;
                        this.update(cx, |slot, cx| {
                            slot.leaving = None;
                            cx.notify();
                        })
                        .ok();
                    }));
                }
                cx.notify();
            })
            .ok();
        })
    };
    let view = cx.new(|cx| MenuView::new(menu, close, None, cx));
    view.read(cx).focus.clone().focus(window, cx);
    slot.update(cx, |slot, cx| {
        slot.cleanup = None;
        slot.leaving = None;
        slot.open = Some(Open { view, place });
        cx.notify();
    });
}

/// The open menu, over a layer that takes every click outside it to close it.
fn popup(open: &Open, window: &Window, cx: &App) -> impl IntoElement + use<> {
    let viewport = window.viewport_size();
    let close = open.view.read(cx).close.clone();
    let outside = anchored().position(Point::default()).child(
        div()
            .id("menu-outside")
            .w(viewport.width)
            .h(viewport.height)
            .occlude()
            .on_mouse_down(MouseButton::Left, {
                let close = close.clone();
                move |_, window, cx| close(window, cx)
            })
            .on_mouse_down(MouseButton::Right, move |_, window, cx| close(window, cx)),
    );
    let placed = match open.place {
        Place::At(position) => anchored()
            .position(position)
            .snap_to_window_with_margin(MARGIN),
        Place::Below(bounds, anchor) => {
            let corner = match anchor {
                Anchor::TopRight | Anchor::BottomRight => Anchor::BottomRight,
                _ => Anchor::BottomLeft,
            };
            anchored()
                .attach(bounds, corner)
                .anchor(anchor)
                .offset(point(px(0.), GAP))
                .snap_to_window_with_margin(MARGIN)
        }
    };
    deferred(
        div()
            .children((!open.view.read(cx).closing).then_some(outside))
            .child(placed.child(open.view.clone())),
    )
    .with_priority(PRIORITY)
}

/// Gives an element a menu that a right click opens where the pointer is. `trigger` is told whether
/// the menu is open, to light the element as the pointer did: the menu is about it.
pub fn context_menu(
    id: impl Into<ElementId>,
    trigger: impl FnOnce(bool) -> Stateful<Div> + 'static,
    build: impl Fn(&mut Window, &mut App) -> Menu + 'static,
) -> AnyElement {
    ContextMenu {
        id: id.into(),
        trigger: Box::new(trigger),
        build: Rc::new(build),
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct ContextMenu {
    id: ElementId,
    trigger: Box<dyn FnOnce(bool) -> Stateful<Div>>,
    build: Build,
}

impl RenderOnce for ContextMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let slot = window.use_keyed_state(self.id, cx, |_, _| Slot::default());
        let is_open = slot.read(cx).open.is_some();
        let popup = slot
            .read(cx)
            .open
            .as_ref()
            .or(slot.read(cx).leaving.as_ref())
            .map(|open| popup(open, window, cx));
        let build = self.build;
        (self.trigger)(is_open)
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                open(&slot, Place::At(event.position), &build, window, cx);
            })
            .children(popup)
    }
}

/// An element that opens a menu below it with a click, such as a button. `trigger` is told whether
/// the menu is open.
#[derive(IntoElement)]
pub struct Dropdown {
    id: ElementId,
    anchor: Anchor,
    trigger: Box<dyn FnOnce(bool, Measured) -> AnyElement>,
    build: Build,
    style: StyleRefinement,
}

impl Dropdown {
    /// `trigger` is measured itself, so that the menu opens against it and not against whatever room
    /// its place in the layout gives it.
    pub fn new<E: IntoElement>(
        id: impl Into<ElementId>,
        trigger: impl FnOnce(bool) -> E + 'static,
        build: impl Fn(&mut Window, &mut App) -> Menu + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            anchor: Anchor::TopLeft,
            trigger: Box::new(move |is_open, bounds| {
                Measure {
                    child: trigger(is_open).into_any_element(),
                    bounds,
                }
                .into_any_element()
            }),
            build: Rc::new(build),
            style: StyleRefinement::default(),
        }
    }

    /// The corner of the menu put on the same corner of the element, below it.
    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }
}

impl Styled for Dropdown {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Dropdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let slot = window.use_keyed_state(self.id.clone(), cx, |_, _| Slot::default());
        let is_open = slot.read(cx).open.is_some();
        let popup = slot
            .read(cx)
            .open
            .as_ref()
            .or(slot.read(cx).leaving.as_ref())
            .map(|open| popup(open, window, cx));
        let bounds = slot.read(cx).bounds.clone();
        let (build, anchor) = (self.build, self.anchor);
        let mut element = div().id(self.id);
        element.style().refine(&self.style);
        element
            .child((self.trigger)(is_open, bounds.clone()))
            .on_click(move |_, window, cx| {
                let place = Place::Below(bounds.get(), anchor);
                open(&slot, place, &build, window, cx);
            })
            .children(popup)
    }
}

/// Keeps the bounds of the element it is put in, as they were last drawn. Pinned to its corner: left
/// where it falls, it starts after the padding of the element, and what opens against it is crooked.
pub fn measure(bounds: Measured) -> impl IntoElement {
    canvas(move |drawn, _, _| bounds.set(drawn), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// Keeps the bounds of an element of the kit, whose children go in a box inside its padding. It takes
/// no part in the layout: its place is the place of the element.
struct Measure {
    child: AnyElement,
    bounds: Measured,
}

impl Element for Measure {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.bounds.set(bounds);
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// A menu on screen. A submenu is another, opened beside the line that has it.
struct MenuView {
    closing: bool,
    delay: Option<Task<()>>,
    appeared: std::time::Instant,
    menu: Menu,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// The line under the pointer or chosen with the keys, by its place in the entries.
    hovered: Option<usize>,
    /// The line whose submenu is open.
    submenu: Option<usize>,
    /// The submenus opened so far, by line: each is made the first time.
    submenus: Vec<Option<Entity<MenuView>>>,
    /// Of the lines that open a submenu, which opens beside them.
    rows: Vec<Measured>,
    /// Closes every menu up to the first one.
    close: Action,
    parent: Option<WeakEntity<MenuView>>,
}

impl MenuView {
    fn new(
        menu: Menu,
        close: Action,
        parent: Option<WeakEntity<MenuView>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let lines = menu.entries.len();
        let scroll = ScrollHandle::new();
        if let Some(row) = menu
            .shown()
            .iter()
            .position(|index| matches!(&menu.entries[*index], Entry::Item(item) if item.checked))
        {
            scroll.scroll_to_item(row);
        }
        Self {
            menu,
            closing: false,
            delay: None,
            appeared: std::time::Instant::now(),
            focus: cx.focus_handle(),
            scroll,
            hovered: None,
            submenu: None,
            submenus: vec![None; lines],
            rows: (0..lines).map(|_| Rc::default()).collect(),
            close,
            parent,
        }
    }

    fn is_enabled(&self, index: usize) -> bool {
        match self.menu.entries.get(index) {
            Some(Entry::Item(_) | Entry::Submenu { .. }) => true,
            Some(Entry::Separator | Entry::Header(_)) | None => false,
        }
    }

    fn hover(&mut self, index: usize, cx: &mut Context<Self>) {
        self.delay = None;
        if self.closing {
            return;
        }
        if let Some(parent) = &self.parent {
            parent.update(cx, |menu, _| menu.delay = None).ok();
        }
        if self.submenu.is_some() && self.submenu != Some(index) {
            self.delay = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(crate::motion::FAST).await;
                this.update(cx, |menu, cx| {
                    menu.submenu = None;
                    menu.hover(index, cx);
                })
                .ok();
            }));
            return;
        }
        self.hovered = Some(index);
        if matches!(self.menu.entries.get(index), Some(Entry::Submenu { .. })) {
            self.open_submenu(index, cx);
        } else {
            self.submenu = None;
        }
        cx.notify();
    }

    fn open_submenu(&mut self, index: usize, cx: &mut Context<Self>) -> Option<Entity<MenuView>> {
        let view = match self.submenus.get(index) {
            Some(Some(view)) => view.clone(),
            Some(None) => {
                let Some(Entry::Submenu { menu, .. }) = self.menu.entries.get_mut(index) else {
                    return None;
                };
                let menu = std::mem::take(menu);
                let (close, parent) = (self.close.clone(), cx.entity().downgrade());
                let view = cx.new(|cx| MenuView::new(menu, close, Some(parent), cx));
                self.submenus[index] = Some(view.clone());
                view
            }
            None => return None,
        };
        if self.submenu != Some(index) {
            self.submenu = Some(index);
            view.update(cx, |view, _| {
                view.appeared = std::time::Instant::now();
                view.hovered = None;
                view.submenu = None;
            });
        }
        Some(view)
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing || !self.is_enabled(index) {
            return;
        }
        match self.menu.entries.get(index) {
            Some(Entry::Item(item)) => {
                let action = item.action.clone();
                (self.close)(window, cx);
                if let Some(action) = action {
                    action(window, cx);
                }
            }
            Some(Entry::Submenu { .. }) => self.enter_submenu(index, window, cx),
            Some(Entry::Separator | Entry::Header(_)) | None => {}
        }
    }

    fn enter_submenu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.hovered = Some(index);
        if let Some(view) = self.open_submenu(index, cx) {
            view.update(cx, |view, cx| {
                view.hovered = view.menu.shown().into_iter().find(|i| view.is_enabled(*i));
                view.scroll.scroll_to_item(0);
                view.focus.focus(window, cx);
                cx.notify();
            });
        }
        cx.notify();
    }

    /// The next line that can be chosen, up or down, round the ends.
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let mut lines: Vec<usize> = (self.menu.shown().into_iter())
            .filter(|index| self.is_enabled(*index))
            .collect();
        if !down {
            lines.reverse();
        }
        let next = match self
            .hovered
            .and_then(|hovered| lines.iter().position(|i| *i == hovered))
        {
            Some(at) => lines.get(at + 1).or(lines.first()),
            None => lines.first(),
        };
        if let Some(next) = next.copied() {
            if let Some(row) = self.menu.shown().iter().position(|index| *index == next) {
                self.scroll.scroll_to_item(row);
            }
            self.hovered = Some(next);
            self.submenu = None;
            cx.notify();
        }
    }

    /// Back to the menu this one opened from, or closed when it is the first.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.parent.as_ref().and_then(WeakEntity::upgrade) {
            Some(parent) => parent.update(cx, |parent, cx| {
                parent.submenu = None;
                parent.focus.focus(window, cx);
                cx.notify();
            }),
            None => (self.close)(window, cx),
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "down" => self.step(true, cx),
            "up" => self.step(false, cx),
            "enter" | "space" => {
                if let Some(hovered) = self.hovered {
                    self.activate(hovered, window, cx);
                }
            }
            "right" => {
                if let Some(hovered) = self.hovered
                    && matches!(self.menu.entries.get(hovered), Some(Entry::Submenu { .. }))
                {
                    self.enter_submenu(hovered, window, cx);
                }
            }
            "left" if self.parent.is_some() => self.back(window, cx),
            "escape" => self.back(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let entry = &self.menu.entries[index];
        let is_lit = self.hovered == Some(index);
        let (label, icon, checked) = match entry {
            Entry::Item(item) => (&item.label, item.icon.as_ref().clone(), item.checked),
            Entry::Submenu { icon, label, .. } => (label, Icon::new(*icon), false),
            Entry::Separator => {
                return div()
                    .flex_none()
                    .my(px(3.5))
                    .h(theme::HAIRLINE)
                    .bg(color(theme::BORDER))
                    .into_any_element();
            }
            Entry::Header(title) => {
                // Away from the group above, close to its own.
                let first = self.menu.shown().first() == Some(&index);
                return div()
                    .flex_none()
                    .when(!first, |this| this.mt_1p5())
                    .px_2p5()
                    .pt_1()
                    .pb_0p5()
                    .text_step(theme::LABEL)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(theme::MUTED))
                    .child(title.clone())
                    .into_any_element();
            }
        };
        let tint = if checked {
            theme::ACCENT
        } else if is_lit {
            theme::STRONG
        } else {
            theme::MUTED
        };
        let open = (self.submenu == Some(index))
            .then(|| self.submenus.get(index).cloned().flatten())
            .flatten();
        let submenu = match open {
            Some(view) => {
                let bounds = self.rows[index].get();
                Some(
                    deferred(
                        anchored()
                            .attach(bounds, Anchor::TopRight)
                            .offset(point(
                                PADDING + theme::HAIRLINE,
                                -(PADDING + theme::HAIRLINE),
                            ))
                            .child(view),
                    )
                    .with_priority(PRIORITY + 1),
                )
            }
            None => None,
        };
        let row = self.rows[index].clone();
        h_flex()
            .id(index)
            .flex_none()
            .h(theme::MENU_ROW)
            .px_2p5()
            .gap_2p5()
            .rounded(theme::RADIUS_SM)
            .text_color(color(if checked || is_lit {
                theme::STRONG
            } else {
                theme::TEXT
            }))
            .when(checked, |row| {
                row.bg(accent_sheen()).font_weight(FontWeight::MEDIUM)
            })
            .relative()
            .child(crate::motion::draw(move |w, cx| {
                let lit = crate::motion::value(
                    "highlight",
                    u8::from(is_lit) as f32,
                    crate::motion::PRESS,
                    w,
                    cx,
                );
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme::RADIUS_SM)
                    .bg(sheen())
                    .opacity(lit)
            }))
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hover(index, cx);
                } else if this.hovered == Some(index) && this.submenu != Some(index) {
                    this.hovered = None;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.activate(index, window, cx)))
            .child(icon.size(px(16.)).flex_none().text_color(color(tint)))
            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
            .when(checked, |row| {
                row.child(
                    Icon::new(IconName::Check)
                        .size_4()
                        .flex_none()
                        .text_color(color(theme::ACCENT)),
                )
            })
            .when(matches!(entry, Entry::Submenu { .. }), |this| {
                this.child(
                    Icon::new(IconName::ChevronRight)
                        .size_4()
                        .flex_none()
                        .text_color(color(theme::MUTED)),
                )
                .child(measure(row))
            })
            .children(submenu)
            .into_any_element()
    }
}

fn menu_height(height: Pixels) -> Pixels {
    // Leave room for the trigger and avoid obscuring both sides of a short window.
    theme::MENU_MAX_HEIGHT
        .min(height * 0.44)
        .max(theme::MENU_ROW)
}

impl Render for MenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let time = crate::motion::duration(cx, crate::motion::FAST);
        let elapsed = self.appeared.elapsed();
        let enter = if elapsed >= time {
            1.
        } else {
            window.request_animation_frame();
            crate::motion::ease(elapsed.as_secs_f32() / time.as_secs_f32())
        };
        let t = enter
            * crate::motion::value(
                "visible",
                u8::from(!self.closing) as f32,
                crate::motion::FAST,
                window,
                cx,
            );
        let lines: Vec<AnyElement> = (self.menu.shown().into_iter())
            .map(|index| self.line(index, cx))
            .collect();
        // A long one scrolls instead of leaving the window.
        let room = menu_height(window.viewport_size().height);
        let list = v_flex()
            .id("menu-lines")
            .max_h(room - (PADDING + theme::HAIRLINE) * 2.)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(lines);
        frosted(v_flex())
            .id("menu")
            .relative()
            .opacity(t)
            .top(crate::motion::distance(cx, -4.) * (1. - t))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .occlude()
            .p(PADDING)
            .min_w(self.menu.min_width.unwrap_or(MIN_WIDTH))
            .max_w(MAX_WIDTH)
            .text_step(theme::MENU)
            .rounded(theme::RADIUS)
            .shadow(theme::menu_shadow())
            .child(list)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(Scrollbar::vertical(&self.scroll).mode(ScrollbarMode::Always)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{IconName, Menu, MenuItem, menu_height, px, theme};

    #[test]
    fn menus_leave_the_trigger_visible_in_short_windows() {
        assert_eq!(menu_height(px(1200.)), theme::MENU_MAX_HEIGHT);
        assert!(menu_height(px(480.)) < px(240.));
        assert!(menu_height(px(600.)) >= theme::MENU_ROW * 8.);
    }

    #[test]
    fn only_visible_rows_count_for_keyboard_scrolling() {
        let menu = Menu::new()
            .separator()
            .item(MenuItem::new("A", IconName::Star))
            .separator()
            .separator()
            .item(MenuItem::new("B", IconName::Trophy).checked(true))
            .separator();
        assert_eq!(menu.shown(), vec![1, 2, 4]);
    }

    #[test]
    fn a_header_that_names_nothing_is_left_out() {
        let menu = Menu::new()
            .header("Empty")
            .header("Full")
            .item(MenuItem::new("A", IconName::Star))
            .header("Before a line")
            .separator()
            .item(MenuItem::new("B", IconName::Trophy))
            .header("Last");
        assert_eq!(menu.shown(), vec![1, 2, 4, 5]);
        assert!(Menu::new().header("Alone").is_empty());
    }
}
