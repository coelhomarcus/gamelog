//! The menus of the app: the gear of a page, a right click on a game, the order of a list. The kit
//! has menus of its own, but their lines are fixed at a size too small to read at a glance and their
//! shadow barely shows; these are as Steam draws its own, in the colours of the theme.
//!
//! A menu is built when it opens, from what the state is then, and only one is open at a time: what
//! is behind it takes no click until it closes.

use std::{cell::Cell, rc::Rc};

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};

use crate::theme::{self, TypeScale as _, color};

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
type Content = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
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
            .all(|entry| matches!(entry, Entry::Separator))
    }

    /// The entries that are drawn, by their place in `entries`.
    fn shown(&self) -> Vec<usize> {
        let mut shown: Vec<usize> = Vec::new();
        for (index, entry) in self.entries.iter().enumerate() {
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

    fn has_icons(&self) -> bool {
        self.entries.iter().any(|entry| match entry {
            Entry::Item(item) => item.icon.is_some() || item.checked,
            Entry::Submenu { .. } => true,
            Entry::Separator => false,
        })
    }
}

impl FluentBuilder for Menu {}

/// A line that does something.
pub struct MenuItem {
    label: SharedString,
    icon: Option<IconName>,
    checked: bool,
    disabled: bool,
    /// Drawn instead of the label, for a line that needs more than a name.
    content: Option<Content>,
    action: Option<Action>,
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            checked: false,
            disabled: false,
            content: None,
            action: None,
        }
    }

    pub fn element<E: IntoElement>(content: impl Fn(&mut Window, &mut App) -> E + 'static) -> Self {
        Self {
            content: Some(Rc::new(move |window, cx| {
                content(window, cx).into_any_element()
            })),
            ..Self::new("")
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The option in use, among others of its kind.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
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
    let close: Action = {
        let slot = slot.downgrade();
        Rc::new(move |_, cx| {
            slot.update(cx, |slot, cx| {
                slot.open = None;
                cx.notify();
            })
            .ok();
        })
    };
    let view = cx.new(|cx| MenuView::new(menu, close, None, cx));
    view.read(cx).focus.clone().focus(window, cx);
    slot.update(cx, |slot, cx| {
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
    deferred(div().child(outside).child(placed.child(open.view.clone()))).with_priority(PRIORITY)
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
        let popup = (slot.read(cx).open.as_ref()).map(|open| popup(open, window, cx));
        let build = self.build;
        (self.trigger)(popup.is_some())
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
        let popup = (slot.read(cx).open.as_ref()).map(|open| popup(open, window, cx));
        let bounds = slot.read(cx).bounds.clone();
        let (build, anchor) = (self.build, self.anchor);
        let mut element = div().id(self.id);
        element.style().refine(&self.style);
        element
            .child((self.trigger)(popup.is_some(), bounds.clone()))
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
    menu: Menu,
    focus: FocusHandle,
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
        Self {
            menu,
            focus: cx.focus_handle(),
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
            Some(Entry::Item(item)) => !item.disabled,
            Some(Entry::Submenu { .. }) => true,
            Some(Entry::Separator) | None => false,
        }
    }

    fn hover(&mut self, index: usize, cx: &mut Context<Self>) {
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
                view.hovered = None;
                view.submenu = None;
            });
        }
        Some(view)
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_enabled(index) {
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
            Some(Entry::Separator) | None => {}
        }
    }

    fn enter_submenu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.hovered = Some(index);
        if let Some(view) = self.open_submenu(index, cx) {
            view.update(cx, |view, cx| {
                view.hovered = view.menu.shown().into_iter().find(|i| view.is_enabled(*i));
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

    fn line(
        &self,
        index: usize,
        has_icons: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entry = &self.menu.entries[index];
        if matches!(entry, Entry::Separator) {
            return div()
                .flex_none()
                .my_1()
                .h(theme::HAIRLINE)
                .bg(color(theme::BORDER))
                .into_any_element();
        }
        let is_enabled = self.is_enabled(index);
        let is_lit = is_enabled && self.hovered == Some(index);
        let (icon, checked) = match entry {
            Entry::Item(item) => (item.icon, item.checked),
            Entry::Submenu { icon, .. } => (Some(*icon), false),
            Entry::Separator => (None, false),
        };
        let mark = match (checked, icon) {
            (true, _) => Some(Icon::new(IconName::Check).text_color(color(theme::ACCENT))),
            (false, Some(icon)) => Some(Icon::new(icon).text_color(color(if is_lit {
                theme::STRONG
            } else {
                theme::MUTED
            }))),
            (false, None) => None,
        };
        let content = match entry {
            Entry::Item(MenuItem {
                content: Some(content),
                ..
            }) => content(window, cx),
            Entry::Item(item) => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(item.label.clone())
                .into_any_element(),
            Entry::Submenu { label, .. } => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(label.clone())
                .into_any_element(),
            Entry::Separator => div().into_any_element(),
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
            .min_h(theme::MENU_ROW)
            .px(px(12.))
            .gap(px(10.))
            .rounded(theme::RADIUS_XS)
            .text_color(color(if !is_enabled {
                theme::MUTED
            } else if is_lit {
                theme::STRONG
            } else {
                theme::TEXT
            }))
            .when(is_lit, |this| this.bg(color(theme::RAISED_HOVER)))
            .when(is_enabled, |this| this.cursor_pointer())
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hover(index, cx);
                } else if this.hovered == Some(index) && this.submenu != Some(index) {
                    this.hovered = None;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.activate(index, window, cx)))
            .when(has_icons, |this| {
                this.child(
                    div()
                        .flex_none()
                        .size_4()
                        .children(mark.map(|mark| mark.size_4())),
                )
            })
            .child(content)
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

impl Render for MenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_icons = self.menu.has_icons();
        let lines: Vec<AnyElement> = (self.menu.shown().into_iter())
            .map(|index| self.line(index, has_icons, window, cx))
            .collect();
        // A long one scrolls instead of leaving the window.
        let room = window.viewport_size().height - MARGIN * 2.;
        v_flex()
            .id("menu")
            .max_h(room)
            .overflow_y_scroll()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .occlude()
            .p(PADDING)
            .min_w(self.menu.min_width.unwrap_or(MIN_WIDTH))
            .max_w(MAX_WIDTH)
            .text_step(theme::MENU)
            .bg(color(theme::RAISED))
            .border_1()
            .border_color(color(theme::BORDER))
            .rounded(theme::RADIUS_SM)
            .shadow(theme::menu_shadow())
            .children(lines)
    }
}
