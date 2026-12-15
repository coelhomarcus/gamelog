//! Small pieces shared by several screens.

use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, Selectable as _, Sizable as _, Size, WindowExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariant, ButtonVariants as _},
    dialog::{Dialog, DialogButtonProps, DialogClose, DialogEntrance, DialogId},
    h_flex,
    scroll::ScrollableElement as _,
    skeleton::Skeleton,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameInput, GameStatus, Platform, Store};

use crate::{
    config::Layout,
    format,
    images::{self, ImageSize, Picture},
    menu::{Dropdown, Menu, MenuItem},
    nav::Route,
    playing::{self, Played, Stage},
    profile,
    state::{AppState, notify_error},
    systems,
    theme::{self, Tone, TypeScale as _, color},
};

/// Proportions of an image frame. Each source has its own kind of art, so a grid takes the
/// shape of what it shows instead of cropping everything into one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Box art, used by the catalogue and by VNDB. 3:4, like the covers of IGDB.
    Portrait,
    /// The box art of Steam and JAST Store, 600×900.
    Tall,
    /// PlayStation.
    Square,
    /// The banners of the Steam store.
    Wide,
    /// The wide art of JAST Store, less so than that of Steam.
    Capsule,
}

impl Shape {
    /// The cover of an account game, as [`uroboros_shared::PlatformGame::cover`] gives it.
    pub fn of(platform: Platform) -> Self {
        match platform {
            Platform::Playstation => Self::Square,
            Platform::Steam | Platform::Jast => Self::Tall,
            Platform::Vndb => Self::Portrait,
        }
    }

    /// The image of an account game in the store tab, the only place for the banners of Steam.
    pub fn in_store(platform: Platform) -> Self {
        match platform {
            Platform::Steam => Self::Wide,
            other => Self::of(other),
        }
    }

    /// The wide art each store shows its games with.
    pub fn of_store(store: Store) -> Self {
        match store {
            Store::Steam => Self::Wide,
            Store::Jast => Self::Capsule,
        }
    }

    pub fn height(self, width: Pixels) -> Pixels {
        match self {
            Self::Portrait => width * (4. / 3.),
            Self::Tall => width * 1.5,
            Self::Square => width,
            Self::Wide => width * (215. / 460.),
            Self::Capsule => width * (353. / 616.),
        }
    }

    /// Width of a thumbnail in a list. The shapes get about the same height.
    pub fn row_width(self) -> Pixels {
        match self {
            Self::Portrait | Self::Tall => px(32.),
            Self::Square => px(46.),
            Self::Wide => px(98.),
            Self::Capsule => px(80.),
        }
    }

    /// Narrowest a card of this shape gets in a grid.
    pub fn min_card_width(self) -> Pixels {
        match self {
            Self::Portrait | Self::Tall => px(152.),
            Self::Square => px(184.),
            Self::Wide => px(220.),
            Self::Capsule => px(220.),
        }
    }
}

/// A portrait cover.
/// Opens a dialog the way every dialog of the app opens. gpui-component slides dialogs down from
/// the top of the window by default; a fade where the dialog rests feels less abrupt.
pub fn open_dialog(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) -> DialogId {
    window.open_dialog(cx, move |dialog, window, cx| {
        build(dialog.entrance(DialogEntrance::Fade), window, cx)
    })
}

/// Height for a dialog body that scrolls on its own, like a list of results: `preferred`, or less
/// in a short window. Taller than what the dialog has room for, the dialog would scroll too, and
/// the user would get one scroll bar inside another.
pub fn dialog_body_height(preferred: Pixels, has_footer: bool, window: &Window) -> Pixels {
    let footer = if has_footer {
        theme::DIALOG_FOOTER
    } else {
        px(0.)
    };
    let room = window.viewport_size().height - theme::DIALOG_CHROME - footer;
    preferred.min(room).max(px(200.))
}

/// Opens a dialog holding a form. A click outside does nothing, and closing it any other way (Esc,
/// the ×, "Cancelar") first asks whether to throw away what `is_dirty` says was changed.
pub fn open_form_dialog(
    window: &mut Window,
    cx: &mut App,
    is_dirty: impl Fn(&App) -> bool + 'static,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) {
    // The id only exists once the dialog is open, and the alert needs it to close the form beneath.
    let opened: Rc<Cell<Option<DialogId>>> = Rc::default();
    let is_dirty = Rc::new(is_dirty);
    let id = opened.clone();
    let form = open_dialog(window, cx, move |dialog, window, cx| {
        let (id, is_dirty) = (id.clone(), is_dirty.clone());
        build(dialog, window, cx)
            .overlay_closable(false)
            .on_cancel(move |_, window, cx| {
                let Some(form) = id.get().filter(|_| is_dirty(cx)) else {
                    return true;
                };
                confirm_discard(form, window, cx);
                false
            })
    });
    opened.set(Some(form));
}

fn confirm_discard(form: DialogId, window: &mut Window, cx: &mut App) {
    window.open_alert_dialog(cx, move |alert, _, _| {
        alert
            .centered()
            .title(dialog_title("Descartar alterações?", None))
            .description("O que você mudou neste formulário será perdido.")
            .button_props(
                DialogButtonProps::default()
                    .ok_text("Descartar")
                    .ok_variant(ButtonVariant::Danger)
                    .cancel_text("Continuar editando")
                    .show_cancel(true),
            )
            .on_ok(move |_, window, cx| {
                window.close_dialog_by_id(form, cx);
                true
            })
    });
}

/// The buttons under a form. Given to [`Dialog::footer`] they stay outside the part that scrolls,
/// so a short window never hides the one that saves, which says what it does in `label`. `leading`
/// goes on the other side, away from them.
pub fn form_footer(
    leading: Option<Button>,
    label: impl Into<SharedString>,
    saving: bool,
    on_save: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .children(leading)
        .child(div().flex_1())
        .child(cancel_button())
        .child(
            Button::new("save")
                .primary()
                .label(label)
                .loading(saving)
                .disabled(saving)
                .on_click(move |_, window, cx| on_save(window, cx)),
        )
}

/// Closes a dialog the way Esc does, so whatever the dialog checks before closing applies.
pub fn cancel_button() -> Div {
    // By itself it would take all the room of the row.
    div()
        .flex_none()
        .child(DialogClose::new().trigger(|button| button.secondary().label("Cancelar")))
}

/// An action that is not the main one of where it is, by its text: tinted with the colour of the
/// theme, so it reads as something to click. A button with an icon only is `secondary()` instead,
/// on a raised square. No button is left bare, only those of the title bar, which sit with the buttons
/// of the window, and those of the bar at the foot.
pub trait Soft {
    fn soft(self) -> Self;
}

impl Soft for Button {
    // Over the ghost, whose hover and press stay: those of the kit read well on every theme.
    fn soft(self) -> Self {
        self.ghost()
            .bg(color(theme::PRIMARY).opacity(0.16))
            .text_color(color(theme::ACCENT))
    }
}

pub fn cover(game: &GameInput, width: Pixels, cx: &mut App) -> Div {
    cover_image(
        &game.title,
        game.cover_url.as_deref(),
        game.cover_explicit,
        width,
        cx,
    )
}

/// The cover beside a page, in the shape of its own image. Steam, IGDB and SteamGridDB give boxes of
/// different ratios, from the tall box of Steam to the square of the consoles, and a frame of one
/// would crop or shrink the others. Art outside that range, such as a banner, keeps the box of
/// [`cover`], where it shows whole over a blur of itself.
pub fn page_cover(game: &GameInput, width: Pixels, cx: &mut App) -> Div {
    // Width over height: a tall box of 2:3 and a square, with some room around them.
    const RATIOS: std::ops::RangeInclusive<f32> = 0.6..=1.05;
    let hidden = game.cover_explicit && !AppState::get(cx).config.show_explicit_covers;
    let size = if width <= px(ImageSize::Cover as u32 as f32) {
        ImageSize::Cover
    } else {
        ImageSize::Large
    };
    let picture = (game.cover_url.as_deref())
        .filter(|_| !hidden)
        .map(|url| images::picture(url, size, cx));
    match picture {
        Some(Picture::Ready(image)) if RATIOS.contains(&aspect_ratio(&image)) => div()
            .flex_none()
            .w(width)
            .h((width / aspect_ratio(&image)).round())
            .rounded(theme::RADIUS)
            .overflow_hidden()
            .bg(color(theme::RAISED))
            // GPUI clips to a rectangle, so the image keeps the corners itself.
            .child(
                img(image)
                    .size_full()
                    .rounded(theme::RADIUS)
                    .object_fit(ObjectFit::Cover),
            ),
        _ => cover(game, width, cx),
    }
}

pub fn cover_image(
    title: &str,
    url: Option<&str>,
    explicit: bool,
    width: Pixels,
    cx: &mut App,
) -> Div {
    artwork(title, url, explicit, Shape::Portrait, width, cx)
}

/// An image in a frame of the given shape. Pulses while it loads, and falls back to the title when
/// there is no image. One that is explicit while the user keeps those hidden shows only blurred,
/// under the title.
pub fn artwork(
    title: &str,
    url: Option<&str>,
    explicit: bool,
    shape: Shape,
    width: Pixels,
    cx: &mut App,
) -> Div {
    let hidden = explicit && !AppState::get(cx).config.show_explicit_covers;
    let veiled = url
        .filter(|_| hidden)
        .map(|url| images::picture(url, ImageSize::Blur, cx));
    let url = url.filter(|_| !hidden);
    let height = shape.height(width);
    let is_small = width <= px(60.) || height <= px(60.);
    let size = if is_small && !matches!(shape, Shape::Wide | Shape::Capsule) {
        ImageSize::Thumb
    } else if width <= px(ImageSize::Cover as u32 as f32) {
        ImageSize::Cover
    } else {
        ImageSize::Large
    };
    let radius = if is_small {
        theme::RADIUS_SM
    } else {
        theme::RADIUS
    };
    let picture = url.map(|url| images::picture(url, size, cx));
    let frame = div()
        .relative()
        .flex_none()
        .w(width)
        .h(height)
        .rounded(radius)
        .overflow_hidden()
        .bg(color(theme::RAISED));
    if matches!(picture, Some(Picture::Loading)) || matches!(veiled, Some(Picture::Loading)) {
        return frame.child(placeholder().absolute().inset_0().size_full());
    }
    let veil = match veiled {
        Some(Picture::Ready(image)) => Some(veil(image, radius)),
        _ => None,
    };
    if let Some(Picture::Ready(image)) = picture {
        let fits = is_small || fits(&image, width / height);
        // Cropping art of another shape would cut its title off, so show it whole over a
        // blurred copy of itself.
        let backdrop = url
            .filter(|_| !fits)
            .and_then(|url| images::load(url, ImageSize::Blur, cx));
        return frame
            .children(backdrop.map(|image| {
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(radius)
                    .object_fit(ObjectFit::Cover)
            }))
            .child(
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .when(fits, |this| this.rounded(radius))
                    .object_fit(if fits {
                        ObjectFit::Cover
                    } else {
                        ObjectFit::Contain
                    }),
            );
    }
    // There is no room for a readable title on a small cover.
    if width <= px(80.) || height <= px(60.) {
        return frame
            .flex()
            .items_center()
            .justify_center()
            .text_color(color(if veil.is_some() {
                theme::TEXT
            } else {
                theme::MUTED
            }))
            .children(veil)
            .child(Icon::new(if hidden {
                IconName::EyeOff
            } else {
                IconName::Gamepad2
            }));
    }
    frame
        .flex()
        .flex_col()
        .justify_end()
        .p_3()
        .gap_2()
        .bg(no_art())
        .when(hidden, |this| {
            let tint = if veil.is_some() {
                theme::TEXT
            } else {
                theme::MUTED
            };
            this.children(veil)
                .child(Icon::new(IconName::EyeOff).size_4().text_color(color(tint)))
        })
        .child(
            div()
                .text_step(theme::CAPTION)
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(4)
                .child(title.to_owned()),
        )
}

/// Covers a frame with an explicit image the user keeps hidden: blurred too much to make out, and
/// darkened so the title drawn over it stays readable.
fn veil(image: Arc<RenderImage>, radius: Pixels) -> Div {
    div()
        .absolute()
        .inset_0()
        .child(
            img(image)
                .absolute()
                .inset_0()
                .size_full()
                .rounded(radius)
                .object_fit(ObjectFit::Cover),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(radius)
                .bg(color(theme::BACKGROUND).opacity(0.45)),
        )
}

/// Stands in for missing art.
pub fn no_art() -> Background {
    linear_gradient(
        160.,
        linear_color_stop(color(theme::NO_ART), 0.),
        linear_color_stop(color(theme::SURFACE), 1.),
    )
}

/// Whether cropping the image to the proportions of the frame only trims its edges.
fn fits(image: &RenderImage, frame: f32) -> bool {
    (0.78..=1.28).contains(&(aspect_ratio(image) / frame))
}

pub fn aspect_ratio(image: &RenderImage) -> f32 {
    let size = image.size(0);
    size.width.0.max(1) as f32 / size.height.0.max(1) as f32
}

/// Art to put behind a title.
pub enum Backdrop {
    /// The art is still downloading.
    Loading,
    /// A banner, meant to be seen whole.
    Banner(Arc<RenderImage>),
    /// The cover blurred, which can fill any space.
    Blur(Arc<RenderImage>),
}

pub fn backdrop(game: &GameInput, cx: &mut App) -> Option<Backdrop> {
    if let Some(url) = &game.hero_url {
        match images::picture(url, ImageSize::Hero, cx) {
            Picture::Ready(image) => return Some(Backdrop::Banner(image)),
            Picture::Loading => return Some(Backdrop::Loading),
            Picture::Missing => {}
        }
    }
    // Blurred, even an explicit cover the user keeps hidden is only colour.
    let url = game.cover_url.as_deref()?;
    match images::picture(url, ImageSize::Blur, cx) {
        Picture::Ready(image) => Some(Backdrop::Blur(image)),
        Picture::Loading => Some(Backdrop::Loading),
        Picture::Missing => None,
    }
}

/// The icon of a game, which is small and may have any outline, so it has no frame. `None` when it
/// cannot be read.
pub fn game_icon(url: &str, side: Pixels, cx: &mut App) -> Option<Div> {
    let frame = div().flex_none().size(side);
    match images::picture(url, ImageSize::Thumb, cx) {
        Picture::Ready(image) => Some(
            frame.child(
                img(image)
                    .size_full()
                    .rounded(theme::RADIUS_XS)
                    .object_fit(ObjectFit::Contain),
            ),
        ),
        Picture::Loading => Some(frame.child(placeholder().size_full())),
        Picture::Missing => None,
    }
}

/// A pulsing block that holds the place of something still loading, so it does not pop in.
pub fn placeholder() -> Skeleton {
    Skeleton::new().rounded(theme::RADIUS_SM)
}

/// Frames the options of which exactly one holds, each a [`choice`]. What can be turned on and off
/// by itself is a [`toggle`], which looks different on purpose: side by side with the same look,
/// nobody could tell which ones add up.
pub fn choices(options: impl IntoIterator<Item = impl IntoElement>) -> Div {
    h_flex()
        .flex_none()
        // A column would stretch the frame past the last option.
        .self_start()
        .max_w_full()
        .flex_wrap()
        .p_0p5()
        .gap_0p5()
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(color(theme::BORDER))
        .children(options)
}

/// One of the options in [`choices`].
pub fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    bare_choice(id, selected).child(label.into())
}

/// A [`choice`] of a system, with its icon when there is one.
pub fn system_choice(
    id: impl Into<ElementId>,
    system: &str,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    bare_choice(id, selected)
        .gap_1p5()
        .children(system_icon(system))
        .child(label.into())
}

/// Tabs over what they switch, on a line that runs the whole width.
pub fn tab_bar(tabs: impl IntoIterator<Item = impl IntoElement>) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .border_b_1()
        .border_color(color(theme::BORDER))
        .children(tabs)
}

/// One of a [`tab_bar`]: its icon before its name, as everywhere else, and what it counts after,
/// quieter. The chosen one is underlined in the colour of the theme.
pub fn tab(
    id: impl Into<ElementId>,
    icon: Option<Icon>,
    label: impl Into<SharedString>,
    count: Option<String>,
    selected: bool,
) -> Stateful<Div> {
    let text = if selected {
        theme::STRONG
    } else {
        theme::MUTED
    };
    h_flex()
        .id(id)
        .flex_none()
        .h(px(40.))
        .px_3()
        .gap_2()
        // Over the line of the bar, which the underline replaces.
        .mb(-theme::HAIRLINE)
        .border_b_2()
        .border_color(if selected {
            color(theme::PRIMARY)
        } else {
            hsla(0., 0., 0., 0.)
        })
        .text_color(color(text))
        .cursor_pointer()
        .hover(|this| this.text_color(color(theme::STRONG)))
        .children(icon.map(|icon| icon.size_4().flex_none()))
        .child(
            div()
                .text_step(theme::BODY)
                .font_weight(FontWeight::SEMIBOLD)
                .child(label.into()),
        )
        .children(count.map(|count| {
            div()
                .px_1p5()
                .rounded(theme::RADIUS_XS)
                .bg(color(theme::RAISED))
                .text_step(theme::LABEL)
                .text_color(color(theme::MUTED))
                .child(count)
        }))
}

fn bare_choice(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .h(theme::CONTROL_HEIGHT_SM)
        .px_3()
        .rounded(theme::RADIUS_SM)
        .text_step(theme::CAPTION)
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|this| {
            if selected {
                this.bg(color(theme::PRIMARY))
                    .text_color(color(theme::ON_PRIMARY))
                    // GPUI only follows the pointer on elements with a hover style. Without one it
                    // would miss the pointer leaving, and keep the text bright once unselected.
                    .hover(|this| this)
            } else {
                this.text_color(color(theme::MUTED)).hover(|this| {
                    this.bg(color(theme::RAISED))
                        .text_color(color(theme::STRONG))
                })
            }
        })
}

/// A filter that is on or off whatever else is chosen, with a box to tick.
pub fn toggle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .h(theme::CONTROL_HEIGHT)
        .px_2()
        .gap_2()
        .rounded(theme::RADIUS)
        .text_step(theme::CAPTION)
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .text_color(color(if checked { theme::STRONG } else { theme::MUTED }))
        .hover(|this| {
            this.bg(color(theme::RAISED))
                .text_color(color(theme::STRONG))
        })
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded(theme::RADIUS_XS)
                .border_1()
                .border_color(color(if checked {
                    theme::PRIMARY
                } else {
                    theme::MUTED
                }))
                .when(checked, |this| {
                    this.bg(color(theme::PRIMARY)).child(
                        Icon::new(IconName::Check)
                            .size(px(12.))
                            .text_color(color(theme::ON_PRIMARY)),
                    )
                }),
        )
        .child(label.into())
}

/// Switches every screen between grid and list, and remembers the choice.
pub fn layout_toggle(cx: &App) -> impl IntoElement + use<> {
    let current = AppState::get(cx).config.layout;
    let options = [
        (Layout::Grid, IconName::LayoutGrid, "Ver em grade"),
        (Layout::List, IconName::List, "Ver em lista"),
    ];
    h_flex()
        .flex_none()
        .h(theme::CONTROL_HEIGHT)
        .p_0p5()
        .gap_0p5()
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(color(theme::BORDER))
        .children(options.into_iter().map(|(layout, icon, tooltip)| {
            let selected = layout == current;
            div()
                .id(tooltip)
                .flex()
                .items_center()
                .justify_center()
                .w(theme::CONTROL_HEIGHT)
                .h_full()
                .rounded(theme::RADIUS_SM)
                .cursor_pointer()
                .text_color(color(if selected {
                    theme::ON_PRIMARY
                } else {
                    theme::MUTED
                }))
                .when(selected, |this| this.bg(color(theme::PRIMARY)))
                .when(!selected, |this| {
                    this.hover(|this| this.bg(color(theme::RAISED)))
                })
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tooltip).build(window, cx)
                })
                .on_click(move |_, window, cx| {
                    let saved = AppState::global(cx).update(cx, |state, cx| {
                        state.config.layout = layout;
                        cx.notify();
                        state.config.save()
                    });
                    if let Err(error) = saved {
                        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
                    }
                })
                .child(Icon::new(icon).size_4())
        }))
}

/// A menu to choose the order of a screen.
pub fn sort_menu<S: Copy + PartialEq + 'static>(
    options: &'static [(S, &'static str)],
    current: S,
    on_pick: impl Fn(S, &mut App) + 'static,
) -> impl IntoElement {
    let label = options
        .iter()
        .find(|(option, _)| *option == current)
        .map_or("", |(_, label)| label);
    let on_pick = Rc::new(on_pick);
    let button = Button::new("sort")
        .icon(IconName::ArrowUpDown)
        .label(label)
        .dropdown_caret(true);
    Dropdown::new(
        "sort",
        move |is_open| button.selected(is_open),
        move |_, _| {
            options.iter().fold(Menu::new(), |menu, &(option, label)| {
                let on_pick = on_pick.clone();
                menu.item(
                    MenuItem::new(label)
                        .checked(option == current)
                        .on_click(move |_, cx| on_pick(option, cx)),
                )
            })
        },
    )
    .anchor(Anchor::TopRight)
}

/// What to look at on the left. What narrows it down and how to see it on the right, or below when
/// both do not fit side by side.
pub fn toolbar(choices: impl IntoElement, options: impl IntoElement) -> Div {
    h_flex()
        .flex_none()
        .flex_wrap()
        .items_start()
        .justify_between()
        .gap_x_4()
        .gap_y_3()
        .child(div().flex_none().max_w_full().child(choices))
        .child(options)
}

/// A bordered block that groups related content.
pub fn panel() -> Div {
    v_flex()
        .p_5()
        .gap_4()
        .rounded(theme::RADIUS_XL)
        .border_1()
        .border_color(color(theme::BORDER))
        .bg(color(theme::SURFACE))
}

/// One of five stars. `rating` goes from 1 to 10, so each point is half a star.
pub fn star(index: u8, rating: u8, size: Pixels) -> Div {
    let filled = match rating.saturating_sub(index * 2) {
        0 => 0.,
        1 => 0.5,
        _ => 1.,
    };
    let icon = || Icon::new(IconName::StarFill).size(size).flex_none();
    div()
        .relative()
        .flex_none()
        .size(size)
        .child(icon().text_color(color(theme::EMPTY_STAR)))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(size * filled)
                .overflow_hidden()
                .child(icon().text_color(color(theme::ACCENT))),
        )
}

pub fn stars(rating: u8, size: Pixels) -> Div {
    h_flex()
        .flex_none()
        .gap(size * 0.14)
        .children((0..5).map(|index| star(index, rating, size)))
}
/// A small read-only label.
pub fn tag(label: impl Into<SharedString>) -> Div {
    bare_tag().child(label.into())
}

fn bare_tag() -> Div {
    div()
        .flex_none()
        .px_1p5()
        .py_0p5()
        .rounded(theme::RADIUS_XS)
        .bg(color(theme::RAISED))
        .text_step(theme::LABEL)
        .text_color(color(theme::MUTED))
}

/// A `tag` for the system a game is played on, with its icon. One typed in older versions and not
/// on the list is only text.
pub fn system_tag(system: impl Into<SharedString>) -> Div {
    let system = system.into();
    match system_icon(&system) {
        Some(icon) => bare_tag().child(h_flex().gap_1().child(icon).child(system)),
        None => tag(system),
    }
}

/// A `tag` for an account, with its logo. `named` is false where only the logo fits.
pub fn platform_tag(platform: Platform, named: bool) -> Div {
    bare_tag().child(
        h_flex()
            .gap_1()
            .child(platform_icon(platform).size_3())
            .when(named, |this| this.child(format::platform(platform))),
    )
}

/// The logo of a platform, in the colour of the text. VNDB has none.
pub fn platform_icon(platform: Platform) -> Icon {
    let logo: &[u8] = match platform {
        Platform::Steam => include_bytes!("../assets/platforms/steam.svg"),
        Platform::Playstation => include_bytes!("../assets/platforms/playstation.svg"),
        Platform::Vndb => return Icon::new(IconName::BookOpen),
        Platform::Jast => include_bytes!("../assets/platforms/jast.svg"),
    };
    Icon::empty().data(logo)
}

/// The icon of a page in the sidebar.
pub fn page_icon(page: Route) -> Icon {
    Icon::new(match page {
        Route::Shop(store) => return platform_icon(store.platform()),
        Route::Platform(platform) => return platform_icon(platform),
        Route::Home => IconName::House,
        Route::Owned(_) | Route::Game(_) => IconName::Gamepad2,
        Route::Downloads => IconName::Download,
        Route::Wishlist => IconName::Heart,
        Route::Upcoming => IconName::CalendarDays,
        Route::Activity => IconName::NotebookText,
        Route::Catalogue => IconName::LayoutGrid,
        Route::Shelf(_) => IconName::Layers,
        Route::Finished(_) => IconName::Trophy,
        Route::Stats => IconName::ChartColumn,
        Route::Settings => IconName::Settings,
    })
}

/// Drawn on a grid of 16 pixels, so this is the size it is sharp at.
pub fn system_icon(system: &str) -> Option<Icon> {
    Some(systems::find(system)?.icon().size(px(16.)))
}

pub fn status_badge(status: GameStatus) -> Div {
    h_flex()
        .flex_none()
        .gap_1p5()
        .text_step(theme::LABEL)
        .text_color(color(theme::TEXT))
        .child(
            div()
                .size(px(8.))
                .rounded_full()
                .bg(theme::status_color(status)),
        )
        .child(format::status(status))
}

/// A vertical scroll area whose position lives in `handle`, owned by the screen. The position
/// then survives a visit to a game page, which does not draw the screen.
pub fn scroll_area(
    id: &'static str,
    handle: &ScrollHandle,
    content: impl IntoElement,
) -> impl IntoElement {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(content),
        )
        .vertical_scrollbar(handle)
}

/// The round picture of an account, or the first letter of its name. It fills its frame.
pub fn avatar(url: Option<&str>, name: &str, cx: &mut App) -> AnyElement {
    match url.map(|url| images::picture(url, ImageSize::Thumb, cx)) {
        Some(Picture::Ready(image)) => img(image)
            .size_full()
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        Some(Picture::Loading) => placeholder().size_full().rounded_full().into_any_element(),
        Some(Picture::Missing) | None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(color(theme::RAISED))
            .text_step(theme::LABEL)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(theme::STRONG))
            .child(name.chars().next().unwrap_or('?').to_string())
            .into_any_element(),
    }
}

/// The logo of a platform where its name would be a badge, with the name on hover.
pub fn platform_logo(id: impl Into<ElementId>, platform: Platform, size: Pixels) -> Stateful<Div> {
    let name = format::platform(platform);
    div()
        .id(id)
        .flex_none()
        .child(platform_icon(platform).size(size))
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(name).build(window, cx)
        })
}

/// The picture of the profile, round, filling what it is put in.
pub fn profile_picture(shown: &profile::Shown, cx: &mut App) -> AnyElement {
    match &shown.picture {
        profile::Shows::Url(url) => avatar(Some(url), &shown.name, cx),
        profile::Shows::File(path) => img(path.clone())
            .size_full()
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        profile::Shows::Initial => avatar(None, &shown.name, cx),
    }
}

/// The corner mark of a game this computer can start.
pub fn installed_badge(id: impl Into<ElementId>) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .size(px(22.))
        .justify_center()
        .rounded(theme::RADIUS_XS)
        .bg(color(theme::BACKGROUND).opacity(0.85))
        .text_color(color(theme::SUCCESS))
        .child(Icon::new(IconName::Play).size_3())
        .tooltip(|window, cx| {
            gpui_kit::component::tooltip::Tooltip::new("Instalado").build(window, cx)
        })
}

/// "-50%", for a game on sale.
pub fn discount_badge(percent: u8) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .rounded(theme::RADIUS_XS)
        .bg(color(theme::SUCCESS))
        .text_step(theme::LABEL)
        .font_weight(FontWeight::BOLD)
        .text_color(color(theme::BACKGROUND))
        .child(format!("-{percent}%"))
}

pub fn rating_badge(rating: u8) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .text_step(theme::LABEL)
        .text_color(color(theme::TEXT))
        .child(
            Icon::new(IconName::StarFill)
                .size_3()
                .text_color(color(theme::ACCENT)),
        )
        .child(rating.to_string())
}

pub fn page_header(title: impl Into<SharedString>, subtitle: impl Into<SharedString>) -> Div {
    h_flex().flex_none().justify_between().gap_4().child(
        v_flex()
            .gap_0p5()
            .child(
                div()
                    .text_step(theme::HEADING)
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(theme::STRONG))
                    .child(title.into()),
            )
            .child(div().text_color(color(theme::MUTED)).child(subtitle.into())),
    )
}

/// The header of a page about one account or store, after its logo.
pub fn platform_header(platform: Platform, subtitle: impl Into<SharedString>) -> Div {
    h_flex()
        .flex_none()
        .gap_4()
        .child(
            h_flex()
                .flex_none()
                .size(px(48.))
                .justify_center()
                .rounded(theme::RADIUS_LG)
                .bg(color(theme::RAISED))
                .text_color(color(theme::STRONG))
                .child(platform_icon(platform).size(px(28.))),
        )
        .child(
            page_header(format::platform(platform), subtitle)
                .flex_1()
                .min_w_0(),
        )
}

/// The title of every dialog, at the step of a section. One about a game puts what is being done
/// over the name of the game, which is not repeated in the body.
pub fn dialog_title(action: impl Into<SharedString>, name: Option<SharedString>) -> AnyElement {
    let title = |text: SharedString| {
        div()
            .text_step(theme::SECTION)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(theme::STRONG))
            .truncate()
            .child(text)
    };
    let action = action.into();
    let Some(name) = name else {
        return title(action).pr_8().into_any_element();
    };
    v_flex()
        // Clear of the close button in the corner.
        .pr_8()
        .gap_0p5()
        .child(
            div()
                .text_step(theme::LABEL)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(theme::MUTED))
                .child(action),
        )
        .child(title(name))
        .into_any_element()
}

/// The title of a section of a page. Of the three steps of titles, the middle one: under the name of
/// the page, over [`block_title`].
pub fn section_title(title: impl Into<SharedString>) -> Div {
    div()
        .text_step(theme::SECTION)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::STRONG))
        .child(title.into())
}

/// The title of a part of a section, a card or a dialog: the smallest of the titles, at the size of
/// the text, which its weight sets apart.
pub fn block_title(title: impl Into<SharedString>) -> Div {
    div()
        .text_step(theme::BODY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::STRONG))
        .child(title.into())
}

/// [`section_title`] with what sums the section up beside it, quieter, so the title stays a name.
pub fn section_heading(title: impl Into<SharedString>, summary: Option<String>) -> Div {
    h_flex()
        .gap_2p5()
        .items_baseline()
        .child(section_title(title))
        .children(summary.map(|summary| {
            div()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child(summary)
        }))
}

/// The name of a group of games, how many they are, and a line to the end of the page. `icon` says
/// where the group comes from, such as an account.
pub fn group_heading(icon: Option<Icon>, title: impl Into<SharedString>, count: usize) -> Div {
    h_flex()
        .gap_3()
        .children(icon.map(|icon| {
            icon.size(px(22.))
                .flex_none()
                .text_color(color(theme::STRONG))
        }))
        .child(
            div()
                .text_step(theme::SUBHEADING)
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .child(title.into()),
        )
        .child(tag(count.to_string()))
        .child(div().flex_1().h(theme::HAIRLINE).bg(color(theme::BORDER)))
}

/// A labelled form field.
pub fn field(label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    v_flex()
        .gap_1p5()
        .child(
            div()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child(label.into()),
        )
        .child(control)
}

pub fn empty_state(
    icon: IconName,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
) -> Div {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .py_16()
        .child(Icon::new(icon).size_8().text_color(color(theme::MUTED)))
        .child(section_title(title))
        .child(
            div()
                .max_w(px(420.))
                .text_center()
                .text_color(color(theme::MUTED))
                .child(text.into()),
        )
}

/// Asks before something that cannot be undone.
pub fn confirm_removal(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let (title, description) = (title.into(), description.into());
    let on_confirm = Rc::new(on_confirm);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_confirm = on_confirm.clone();
        alert
            .centered()
            .title(dialog_title(title.clone(), None))
            .description(description.clone())
            .button_props(
                DialogButtonProps::default()
                    .ok_text("Remover")
                    .ok_variant(ButtonVariant::Danger)
                    .cancel_text("Cancelar")
                    .show_cancel(true),
            )
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
    });
}

/// Side of the small icon-only buttons, the height of a small button.
pub const ICON_BUTTON: f32 = 21.;
/// Side of the extra-small icon-only buttons.
pub const ICON_BUTTON_XS: f32 = 19.;

/// One turn of the icon of [`refresh_button`].
pub const REFRESH_TURN: Duration = Duration::from_millis(800);

/// Makes `button` a square holding only `icon`. gpui-component sizes these in rems, and at our
/// 14px rem the icon lands on a fraction of a pixel and is drawn off centre. Here the sizes are
/// whole and leave a whole margin on every side, and the icon is odd-sized so the 1px strokes of
/// "+" and "x" fall on one pixel column instead of blurring over two.
pub fn icon_only(button: Button, icon: IconName, side: f32) -> Button {
    sized_icon_button(button, side).child(Icon::new(icon).size(px(side - 8.)))
}

/// The ↻ of something that can be read again. It turns, and takes no clicks, while `pending`.
pub fn refresh_button(button: Button, pending: bool, side: f32) -> Button {
    let button = button.secondary();
    if !pending {
        return icon_only(button, IconName::RefreshCw, side);
    }
    let icon = Icon::new(IconName::RefreshCw)
        .size(px(side - 8.))
        .with_animation(
            "turning",
            Animation::new(REFRESH_TURN).repeat(),
            |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
        );
    sized_icon_button(button.disabled(true), side).child(icon)
}

fn sized_icon_button(button: Button, side: f32) -> Button {
    button.size(px(side)).p_0()
}

/// "Jogar": the one green button, so that starting a game stands apart from everything else. From
/// the click on it turns blue and follows the game: it is opening, it can be stopped, it is closing.
/// The click stops here, for a button that sits on a card that opens something else.
pub fn play_button(id: impl Into<ElementId>, game: Played, cx: &App) -> Stateful<Div> {
    play_face(id, game, cx).h(theme::CONTROL_HEIGHT).px_4()
}

/// [`play_button`] as the action a page leads with.
pub fn play_button_large(id: impl Into<ElementId>, game: Played, cx: &App) -> Stateful<Div> {
    play_face(id, game, cx)
        .h(theme::ACTION_HEIGHT)
        .px_5()
        .gap_2p5()
        .text_size(ACTION_TEXT)
}

/// A button as the action a page leads with, beside or in place of [`play_button_large`].
pub fn action_button(button: Button) -> Button {
    // The kit sizes the label from this, at seven eighths of it.
    button
        .with_size(Size::Size(ACTION_TEXT / 0.875))
        .h(theme::ACTION_HEIGHT)
        .px_5()
}

/// Of the label of the action a page leads with.
const ACTION_TEXT: Pixels = px(16.);

/// [`play_button`] for a card or a line of a list.
pub fn play_button_small(id: impl Into<ElementId>, game: Played, cx: &App) -> Stateful<Div> {
    play_face(id, game, cx)
        .h(theme::CONTROL_HEIGHT_SM)
        .px_2p5()
        .text_step(theme::CAPTION)
}

fn gradient(start: Tone, end: Tone) -> Background {
    linear_gradient(
        90.,
        linear_color_stop(color(start), 0.),
        linear_color_stop(color(end), 1.),
    )
}

/// Makes a button the one that brings a game to this computer: blue, as Steam has it, so that it
/// does not pass for "Jogar".
pub fn installing(button: Button, cx: &App) -> Button {
    // Under the pointer a button has one colour only, so there the gradient gives way to it.
    button
        .custom(
            ButtonCustomVariant::new(cx)
                .color(color(theme::PLAYING_END))
                .foreground(white())
                .hover(color(theme::PLAYING_END_HOVER))
                .active(color(theme::PLAYING_END)),
        )
        .bg(gradient(theme::PLAYING_START, theme::PLAYING_END))
        .font_weight(FontWeight::SEMIBOLD)
}

fn play_face(id: impl Into<ElementId>, game: Played, cx: &App) -> Stateful<Div> {
    let stage = AppState::get(cx).stage_of(game);
    let (resting, hovered) = match stage {
        Stage::Idle => (
            gradient(theme::PLAY_START, theme::PLAY_END),
            gradient(theme::PLAY_START_HOVER, theme::PLAY_END_HOVER),
        ),
        Stage::Running => (
            gradient(theme::PLAYING_START, theme::PLAYING_END),
            gradient(theme::PLAYING_START_HOVER, theme::PLAYING_END_HOVER),
        ),
        Stage::Starting | Stage::Closing => {
            let waiting = gradient(theme::PLAYING_START, theme::PLAYING_END);
            (waiting, waiting)
        }
    };
    let icon = Icon::new(stage.icon()).size_4();
    let icon = if stage.is_waiting() {
        icon.with_animation(
            "waiting",
            Animation::new(REFRESH_TURN).repeat(),
            |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
        )
        .into_any_element()
    } else {
        icon.into_any_element()
    };
    h_flex()
        .id(id)
        .flex_none()
        .gap_2()
        .justify_center()
        .rounded(theme::RADIUS)
        .bg(resting)
        .hover(|this| this.bg(hovered))
        .text_color(white())
        .font_weight(FontWeight::SEMIBOLD)
        .when(stage.is_waiting(), |this| this.opacity(0.8))
        .when(!stage.is_waiting(), |this| this.cursor_pointer())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            playing::toggle(game, window, cx);
        })
        .child(icon)
        .child(stage.label())
}

/// A box of the column of facts beside a page, so each reads as a thing of its own: a small title,
/// with where it comes from and what can be done with it, over what it says.
pub fn fact_card(title: &'static str, source: Option<Platform>, action: Option<AnyElement>) -> Div {
    panel().flex_none().p_3p5().gap_3().child(
        h_flex()
            .gap_2()
            .min_h(theme::BODY.line)
            .children(source.map(|platform| {
                platform_icon(platform)
                    .size_4()
                    .text_color(color(theme::STRONG))
            }))
            .child(block_title(title).flex_1())
            .children(action),
    )
}

/// A bar of how far a value goes, as the boxes of facts draw their numbers.
pub fn meter(share: f32, tint: Hsla) -> Div {
    div()
        .h(px(4.))
        .w_full()
        .rounded_full()
        .bg(color(theme::RAISED))
        .child(
            div()
                .h_full()
                .w(relative(share.clamp(0., 1.)))
                .rounded_full()
                .bg(tint),
        )
}

/// An account as the app shows it: the logo of its platform on a rounded square, filling what it is
/// put in. Not the picture of the user there, since the profile is who the user is in the app.
pub fn account_logo(platform: Platform) -> Div {
    h_flex()
        .size_full()
        .justify_center()
        .rounded(theme::RADIUS_SM)
        .bg(color(theme::RAISED))
        .child(platform_icon(platform).size(px(18.)))
}
