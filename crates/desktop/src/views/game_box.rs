//! The box of a game, to turn around: dragged, with the arrow keys or by itself (space). It is drawn away
//! from the main thread (`boxes`), one picture after the other, and the last one drawn stays until the
//! next is ready.

use std::{
    cell::Cell,
    f32::consts::{PI, TAU},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{button::Button, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use image::{Frame, RgbaImage};
use uroboros_shared::BoxImage;

use crate::{
    boxes::{self, Case, Lens, MAX_PITCH, Pose, Recipe, View},
    images::{self, ImageSize, Picture},
    state::AppState,
    theme,
    views::box_picker::BoxPicker,
    widgets::{
        Glassy as _, dialog_body_height, dialog_title, empty_state, open_dialog, placeholder,
    },
};

/// What the dialog takes of a large window.
const WIDEST: Pixels = px(1160.);
const TALLEST: Pixels = px(900.);
/// Around the dialog in a small one.
const AROUND: Pixels = px(72.);
/// Radians for each pixel the pointer is dragged.
const DRAG: f32 = 0.0075;
/// How the box stands when it opens: enough of the spine to tell that it is a box.
const RESTING: Pose = Pose {
    yaw: 0.55,
    pitch: 0.21,
};
const ARRIVING: Pose = Pose {
    yaw: -0.9,
    pitch: 0.3,
};
const TURN: Duration = Duration::from_millis(850);
/// What an arrow key turns.
const KEY_STEP: f32 = 0.3;
/// Radians a second of a box that turns by itself.
const SPIN: f32 = 0.7;
/// How fast a box that was let go slows down, and how slow it stops at.
const FRICTION: f32 = 3.2;
/// How fast the box and the lens catch up with where they were sent, a second: what gives the box
/// its weight.
const FOLLOW: f32 = 16.;
const CLOSEST: f32 = 4.;
/// How much closer a key brings the box.
const ZOOM_STEP: f32 = 1.3;
const STILL: f32 = 0.05;
/// Pixels drawn for each of the window while the box moves, when nobody sees the difference.
const MOVING_DENSITY: f32 = 1.25;

pub struct GameBox {
    game: i64,
    pose: Pose,
    /// Where the box is sent, which it follows a little behind.
    aim: Pose,
    lens: Lens,
    lens_aim: Lens,
    /// Where the box is on the window, as last drawn.
    stage: Rc<Cell<Bounds<Pixels>>>,
    motion: Motion,
    /// When the pose was last worked out.
    moved_at: Instant,
    /// Where the pointer was last, while the box is dragged.
    grabbed: Option<Grab>,
    /// What the box is made of, and the box made of it, once it is.
    recipe: Option<Recipe>,
    case: Option<Arc<Case>>,
    building: Option<Task<()>>,
    shown: Option<Shown>,
    drawing: Option<Task<()>>,
    focus_handle: FocusHandle,
    _state_changed: Subscription,
    _released: Subscription,
}

#[derive(Clone, Copy)]
enum Motion {
    Still,
    Turning {
        from: Pose,
        to: Pose,
        start: Instant,
    },
    /// Let go while it moved: how fast it still turns and leans, in radians a second.
    Coasting(f32, f32),
    Spinning,
}

#[derive(Clone, Copy)]
struct Grab {
    at: Point<Pixels>,
    when: Instant,
    speed: (f32, f32),
}

/// A picture of the box and what it was drawn from, to tell when it is out of date.
struct Shown {
    image: Arc<RenderImage>,
    drawn: Drawn,
}

#[derive(Clone)]
struct Drawn {
    case: Arc<Case>,
    pose: Pose,
    view: View,
    lens: Lens,
}

impl PartialEq for Drawn {
    fn eq(&self, other: &Self) -> bool {
        let is_same = (self.pose, self.view, self.lens) == (other.pose, other.view, other.lens);
        is_same && Arc::ptr_eq(&self.case, &other.case)
    }
}

/// The images of a box, as far as they have arrived.
enum Parts {
    Waiting,
    /// Its front could not be had.
    Nothing,
    Ready(Recipe),
}

fn width(window: &Window) -> Pixels {
    WIDEST.min(window.viewport_size().width - AROUND)
}

/// Part of the way from one pose to another.
fn between(from: Pose, to: Pose, part: f32) -> Pose {
    Pose {
        yaw: from.yaw + (to.yaw - from.yaw) * part,
        pitch: from.pitch + (to.pitch - from.pitch) * part,
    }
}

fn is_loading(picture: &Picture) -> bool {
    matches!(picture, Picture::Loading)
}

impl GameBox {
    pub fn open(game: i64, window: &mut Window, cx: &mut App) {
        let title = (AppState::get(cx).game(game))
            .map(|game| game.data.title.clone())
            .unwrap_or_default();
        let view = cx.new(|cx| Self::new(game, cx));
        let focus = view.read(cx).focus_handle.clone();
        open_dialog(window, cx, move |dialog, window, _| {
            dialog
                .title(dialog_title(title.clone(), None))
                .w(width(window))
                .centered()
                // There is nothing to confirm: Enter would only close it.
                .on_ok(|_, _, _| false)
                .child(view.clone())
        });
        // The dialog takes the focus when it opens, and the arrow keys need it here.
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
    }

    fn new(game: i64, cx: &mut Context<Self>) -> Self {
        Self {
            game,
            pose: RESTING,
            aim: RESTING,
            lens: Lens::default(),
            lens_aim: Lens::default(),
            stage: Rc::default(),
            motion: Motion::Still,
            moved_at: Instant::now(),
            grabbed: None,
            recipe: None,
            case: None,
            building: None,
            shown: None,
            drawing: None,
            focus_handle: cx.focus_handle(),
            _state_changed: cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
            _released: cx.on_release(|this, cx| {
                if let Some(shown) = this.shown.take() {
                    cx.drop_image(shown.image, None);
                }
            }),
        }
    }

    fn turn_to(&mut self, pose: Pose, cx: &mut Context<Self>) {
        let from = self.pose.wound();
        // The short way around.
        let away = (pose.yaw - from.yaw + PI).rem_euclid(TAU) - PI;
        let to = Pose {
            yaw: from.yaw + away,
            pitch: pose.pitch.clamp(-MAX_PITCH, MAX_PITCH),
        };
        self.pose = from;
        self.motion = Motion::Turning {
            from,
            to,
            start: Instant::now(),
        };
        if cx.reduce_motion() {
            (self.pose, self.aim) = (to, to);
            self.motion = Motion::Still;
        }
        cx.notify();
    }

    /// Turns by a step from where the box is headed, so that keys pressed in a row add up.
    fn step(&mut self, yaw: f32, pitch: f32, cx: &mut Context<Self>) {
        let from = match self.motion {
            Motion::Turning { to, .. } => to,
            _ => self.aim,
        };
        let to = Pose {
            yaw: from.yaw + yaw,
            pitch: from.pitch + pitch,
        };
        self.turn_to(to, cx);
    }

    /// Back to how it opened.
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.lens_aim = Lens::default();
        self.turn_to(RESTING, cx);
    }

    /// Comes closer, or goes away, leaving what is under `at` where it is.
    fn zoom(&mut self, times: f32, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let stage = self.stage.get();
        let height = f32::from(stage.size.height).max(1.);
        let from_middle = at.map_or((0., 0.), |at| {
            let away = at - stage.center();
            (f32::from(away.x) / height, f32::from(away.y) / height)
        });
        let before = self.lens_aim;
        let zoom = (before.zoom * times).clamp(1., CLOSEST);
        let grown = zoom / before.zoom;
        // Never so far that the box leaves the picture.
        let room = (zoom - 1.) / 2.;
        let kept = |middle: f32, at: f32| (at - (at - middle) * grown).clamp(-room, room);
        self.lens_aim = Lens {
            zoom,
            across: kept(before.across, from_middle.0),
            down: kept(before.down, from_middle.1),
        };
        if cx.reduce_motion() {
            self.lens = self.lens_aim;
        }
        cx.notify();
    }

    /// Works out the pose of this frame. Answers whether there will be another.
    fn advance(&mut self) -> bool {
        let now = Instant::now();
        // A window that was not drawn for a while goes on from where it was.
        let passed = (now - self.moved_at).as_secs_f32().min(0.05);
        self.moved_at = now;
        let leaning = |pitch: f32| pitch.clamp(-MAX_PITCH, MAX_PITCH);
        match &mut self.motion {
            Motion::Still => {}
            Motion::Turning { from, to, start } => {
                let done = ((now - *start).as_secs_f32() / TURN.as_secs_f32()).min(1.);
                // Starts and stops softly.
                let eased = match done < 0.5 {
                    true => 4. * done.powi(3),
                    false => 1. - (2. - 2. * done).powi(3) / 2.,
                };
                self.pose = between(*from, *to, eased);
                self.aim = self.pose;
                if done >= 1. {
                    self.motion = Motion::Still;
                }
            }
            Motion::Coasting(yaw, pitch) => {
                self.aim.yaw += *yaw * passed;
                self.aim.pitch = leaning(self.aim.pitch + *pitch * passed);
                let slower = (-FRICTION * passed).exp();
                *yaw *= slower;
                *pitch *= slower;
                if yaw.abs().max(pitch.abs()) < STILL {
                    self.motion = Motion::Still;
                }
            }
            Motion::Spinning => {
                self.aim.yaw += SPIN * passed;
                // Back to the usual height, wherever the user left it.
                self.aim.pitch += (RESTING.pitch - self.aim.pitch) * (passed * 2.).min(1.);
            }
        }
        let caught_up = 1. - (-FOLLOW * passed).exp();
        if !matches!(self.motion, Motion::Turning { .. }) {
            self.pose = between(self.pose, self.aim, caught_up);
            let away =
                (self.aim.yaw - self.pose.yaw).abs() + (self.aim.pitch - self.pose.pitch).abs();
            if away < 0.0005 {
                self.pose = self.aim;
            }
            // Both at once, or it would go all the way around to catch up.
            let turns = self.pose.wound().yaw - self.pose.yaw;
            self.pose.yaw += turns;
            self.aim.yaw += turns;
        }
        let (lens, to) = (self.lens, self.lens_aim);
        let near = |from: f32, to: f32| from + (to - from) * caught_up;
        self.lens = Lens {
            zoom: near(lens.zoom, to.zoom),
            across: near(lens.across, to.across),
            down: near(lens.down, to.down),
        };
        let away = (to.zoom - lens.zoom).abs()
            + (to.across - lens.across).abs()
            + (to.down - lens.down).abs();
        if away < 0.001 {
            self.lens = to;
        }
        !matches!(self.motion, Motion::Still) || self.pose != self.aim || self.lens != to
    }

    fn grab(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.motion = Motion::Still;
        self.aim = self.pose;
        self.grabbed = Some(Grab {
            at,
            when: Instant::now(),
            speed: (0., 0.),
        });
        cx.notify();
    }

    fn drag(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(grab) = &mut self.grabbed else {
            return;
        };
        let moved = to - grab.at;
        // Closer, the same move of the hand passes over less of the box.
        let turn = DRAG / self.lens.zoom.sqrt();
        let (yaw, pitch) = (f32::from(moved.x) * turn, f32::from(moved.y) * turn);
        let now = Instant::now();
        let passed = (now - grab.when).as_secs_f32().max(0.001);
        // Between the last moves, which come at uneven times.
        let speed = |before: f32, moved: f32| before * 0.6 + (moved / passed) * 0.4;
        *grab = Grab {
            at: to,
            when: now,
            speed: (speed(grab.speed.0, yaw), speed(grab.speed.1, pitch)),
        };
        self.aim = Pose {
            yaw: self.aim.yaw + yaw,
            pitch: (self.aim.pitch + pitch).clamp(-MAX_PITCH, MAX_PITCH),
        };
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        /// Held still for this long, a box was put down, and not thrown.
        const HELD: Duration = Duration::from_millis(80);
        const FASTEST: f32 = 9.;
        let Some(grab) = self.grabbed.take() else {
            return;
        };
        if grab.when.elapsed() < HELD && !cx.reduce_motion() {
            let (yaw, pitch) = grab.speed;
            let slowed = |speed: f32| speed.clamp(-FASTEST, FASTEST);
            self.motion = Motion::Coasting(slowed(yaw), slowed(pitch) / 2.);
        }
        cx.notify();
    }

    fn toggle_spin(&mut self, cx: &mut Context<Self>) {
        self.motion = match self.motion {
            Motion::Spinning => Motion::Still,
            _ => Motion::Spinning,
        };
        cx.notify();
    }

    fn parts(&self, cx: &mut App) -> Parts {
        let state = AppState::get(cx);
        let shows_explicit = state.config.show_explicit_covers;
        let Some(art) = state.box_of(self.game).cloned() else {
            return Parts::Nothing;
        };
        // All are asked for before any is waited for, so that they come together.
        let mut picture = |side: &BoxImage| {
            // One the user keeps hidden is only colour, as on the walls.
            let size = match side.explicit && !shows_explicit {
                true => ImageSize::Blur,
                false => ImageSize::Large,
            };
            images::picture(&side.url, size, cx)
        };
        let front = picture(&art.front);
        let others = [&art.spine, &art.back].map(|side| side.as_ref().map(&mut picture));
        if others.iter().flatten().any(is_loading) {
            return Parts::Waiting;
        }
        // Without one of these the box is still worth seeing.
        let [spine, back] = others.map(|side| match side {
            Some(Picture::Ready(image)) => Some(image),
            _ => None,
        });
        match front {
            Picture::Ready(front) => Parts::Ready(Recipe {
                front,
                spine,
                back,
                system: art.system,
            }),
            Picture::Loading => Parts::Waiting,
            Picture::Missing => Parts::Nothing,
        }
    }

    /// Makes the box again when what it is made of changed.
    fn build(&mut self, recipe: Recipe, cx: &mut Context<Self>) {
        if self.building.is_some() || self.recipe.as_ref() == Some(&recipe) {
            return;
        }
        self.recipe = Some(recipe.clone());
        self.building = Some(cx.spawn(async move |this, cx| {
            let case = cx
                .background_executor()
                .spawn(async move { boxes::build(&recipe) })
                .await;
            this.update(cx, |this, cx| {
                let is_first = this.case.replace(Arc::new(case)).is_none();
                this.building = None;
                if is_first && !cx.reduce_motion() {
                    this.pose = ARRIVING;
                    this.turn_to(RESTING, cx);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Draws the box as it is now, unless that is what is shown. One picture at a time: the next one
    /// starts from wherever the box is when this one is done.
    fn draw(&mut self, view: View, cx: &mut Context<Self>) {
        let Some(case) = self.case.clone() else {
            return;
        };
        let wanted = Drawn {
            case,
            pose: self.pose,
            view,
            lens: self.lens,
        };
        if self.drawing.is_some() || (self.shown.as_ref()).is_some_and(|s| s.drawn == wanted) {
            return;
        }
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let job = wanted.clone();
            let pixels = cx
                .background_executor()
                .spawn(async move { boxes::draw(&job.case, job.pose, job.view, job.lens) })
                .await;
            this.update(cx, |this, cx| {
                this.drawing = None;
                let picture = RgbaImage::from_raw(view.width, view.height, pixels);
                if let Some(picture) = picture {
                    let image = Arc::new(RenderImage::new(vec![Frame::new(picture)]));
                    let before = this.shown.replace(Shown {
                        image,
                        drawn: wanted,
                    });
                    // Each picture is drawn once, and would stay in the memory of the graphics card.
                    if let Some(before) = before {
                        cx.drop_image(before.image, None);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn stage(&self, size: Size<Pixels>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_grabbed = self.grabbed.is_some();
        let view = cx.entity().downgrade();
        // The pointer may leave the box, and the window, while it drags.
        let bounds = self.stage.clone();
        let follow = canvas(
            move |stage, _, _| bounds.set(stage),
            move |_, _, window, _| {
                if !is_grabbed {
                    return;
                }
                let dragged = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                    dragged
                        .update(cx, |this, cx| match event.pressed_button {
                            Some(MouseButton::Left) => this.drag(event.position, cx),
                            _ => this.let_go(cx),
                        })
                        .ok();
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    view.update(cx, |this, cx| this.let_go(cx)).ok();
                });
            },
        );
        div()
            .id("box")
            .relative()
            .flex_none()
            .w(size.width)
            .h(size.height)
            .cursor(match is_grabbed {
                true => CursorStyle::ClosedHand,
                false => CursorStyle::OpenHand,
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    match event.click_count {
                        2 => this.reset(cx),
                        _ => this.grab(event.position, cx),
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let moved = f32::from(event.delta.pixel_delta(px(40.)).y);
                this.zoom((moved * 0.005).exp(), Some(event.position), cx);
                cx.stop_propagation();
            }))
            .children(
                (self.shown.as_ref())
                    .map(|shown| img(shown.image.clone()).absolute().inset_0().size_full()),
            )
            // As large as the box it waits for, whose shape nobody knows yet.
            .when(self.shown.is_none(), |this| {
                let height = size.height * 0.8;
                this.child(
                    h_flex()
                        .absolute()
                        .inset_0()
                        .justify_center()
                        .child(placeholder().h(height).w(height / 1.5)),
                )
            })
            .child(follow.absolute().size_full())
    }

    /// All there is besides the box, and only when there is another to see.
    fn others(&self, cx: &App) -> Option<Button> {
        let game = self.game;
        (AppState::get(cx).boxes_of(game).len() > 1).then(|| {
            Button::new("others")
                .glassy()
                .icon(IconName::Package)
                .tooltip("Outras edições")
                .on_click(move |_, window, cx| BoxPicker::open(game, window, cx))
        })
    }
}

impl Render for GameBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = dialog_body_height(TALLEST, false, window);
        let stage = size(width(window) - theme::DIALOG_FRAME, height);
        let frame = v_flex()
            .track_focus(&self.focus_handle)
            .relative()
            .h(height);
        match self.parts(cx) {
            Parts::Ready(recipe) => self.build(recipe, cx),
            Parts::Nothing if self.case.is_none() => {
                return frame.child(empty_state(
                    IconName::ImageOff,
                    "Não foi possível carregar a caixa",
                    "As imagens dela não puderam ser baixadas.",
                ));
            }
            Parts::Waiting | Parts::Nothing => {}
        }
        let is_moving = self.advance() || self.grabbed.is_some();
        if is_moving {
            window.request_animation_frame();
        }
        let density = match is_moving {
            true => window.scale_factor().min(MOVING_DENSITY),
            false => window.scale_factor(),
        };
        let pixels = |side: Pixels| (f32::from(side) * density).round().max(1.) as u32;
        let view = View {
            width: pixels(stage.width),
            height: pixels(stage.height),
        };
        self.draw(view, cx);
        frame
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "left" => this.step(-KEY_STEP, 0., cx),
                    "right" => this.step(KEY_STEP, 0., cx),
                    "up" => this.step(0., -KEY_STEP / 2., cx),
                    "down" => this.step(0., KEY_STEP / 2., cx),
                    "+" | "=" => this.zoom(ZOOM_STEP, None, cx),
                    "-" => this.zoom(1. / ZOOM_STEP, None, cx),
                    "0" | "home" => this.reset(cx),
                    // Over a button, it presses the button.
                    "space" if this.focus_handle.is_focused(window) => this.toggle_spin(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(self.stage(stage, cx))
            .children((self.others(cx)).map(|others| {
                div()
                    .occlude()
                    .absolute()
                    .right_3()
                    .bottom_3()
                    .child(others)
            }))
    }
}
