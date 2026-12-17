//! The box of a game, to turn around: dragged, with the arrow keys or by itself (space), and opened by a
//! click, to see what came in it. It is drawn away from the main thread (`boxes`), one picture after
//! the other, and the last one drawn stays until the next is ready.

use crate::widgets::Button;
use std::{
    cell::Cell,
    f32::consts::{PI, TAU},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::assets::IconName;
use gpui_kit::base::{FocusTrapElement as _, Root, RootPlugin};
use gpui_kit::component::{WindowExt as _, h_flex, spinner::Spinner};
use gpui_kit::{prelude::*, *};
use image::{Frame, RgbaImage};
use uroboros_shared::{BoxArt, BoxImage};

use crate::{
    boxes::{self, Case, Hits, Inspection, Lens, MAX_PITCH, Pose, Recipe, Rotation, View},
    images::{self, Cache, ImageSize, Picture},
    state::AppState,
    theme::{self, color},
    views::box_picker::BoxPicker,
    widgets::{Glassy as _, empty_state, icon_only},
};

const DIM: Duration = Duration::from_millis(200);
const REVEAL: Duration = Duration::from_millis(380);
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
/// How long the box takes to open or to close.
const OPENING: Duration = Duration::from_millis(750);
/// A press shorter than this, that moved less than `NUDGE`, is a click, which opens the box. It is
/// only taken once a second one could not come any more, which would be a double click.
const CLICK: Duration = Duration::from_millis(350);
const NUDGE: f32 = 4.;
const DOUBLE_CLICK: Duration = Duration::from_millis(280);
/// Pixels drawn for each of the window while the box moves, when nobody sees the difference.
const MOVING_DENSITY: f32 = 1.25;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Target {
    #[default]
    Closed,
    Open,
    Examining,
}

#[derive(Default)]
struct Travel {
    target: Target,
    open: f32,
    out: f32,
}

impl Travel {
    fn after_click(&self, media: bool) -> Target {
        match (self.target, media) {
            (Target::Closed, _) | (Target::Examining, true) => Target::Open,
            (Target::Open, true) if self.open == 1. => Target::Examining,
            _ => Target::Closed,
        }
    }

    fn go(&mut self, target: Target, still: bool) {
        self.target = target;
        if still {
            self.open = if target == Target::Closed { 0. } else { 1. };
            self.out = if target == Target::Examining { 1. } else { 0. };
        }
    }

    /// Even a reset in mid-flight puts the piece back before closing the lid.
    fn advance(&mut self, seconds: f32) -> bool {
        let opening = seconds / OPENING.as_secs_f32();
        let moving = seconds / 0.75;
        if self.target != Target::Examining {
            self.out = (self.out - moving).max(0.);
        }
        if self.target != Target::Closed {
            self.open = (self.open + opening).min(1.);
        } else if self.out == 0. {
            self.open = (self.open - opening).max(0.);
        }
        if self.target == Target::Examining && self.open == 1. {
            self.out = (self.out + moving).min(1.);
        }
        match self.target {
            Target::Closed => self.open != 0. || self.out != 0.,
            Target::Open => self.open != 1. || self.out != 0.,
            Target::Examining => self.out != 1.,
        }
    }
}

/// A window-level layer below the edition picker and above the entire shell.
#[derive(Default)]
struct BoxLayer {
    viewer: Option<Entity<GameBox>>,
    previous: Option<WeakFocusHandle>,
}

pub fn init(cx: &mut App) {
    Root::register_plugin::<BoxLayer>(cx, |_, _| BoxLayer::default());
    // The viewer owns Escape even if a control took focus. A picker above
    // it must get the first Escape so the user can return to the same pose.
    cx.intercept_keystrokes(|event, window, cx| {
        if event.keystroke.key == "escape" && is_open(window, cx) && !window.has_active_dialog(cx) {
            cx.stop_propagation();
            GameBox::close(window, cx);
        }
    })
    .detach();
}

fn layer(window: &Window, cx: &App) -> Option<Entity<BoxLayer>> {
    window
        .root::<Root>()
        .flatten()?
        .read(cx)
        .plugin::<BoxLayer>()
}

pub fn is_open(window: &Window, cx: &App) -> bool {
    layer(window, cx).is_some_and(|layer| layer.read(cx).viewer.is_some())
}

impl RootPlugin for BoxLayer {
    fn has_open_layers(&self, _: &App) -> bool {
        self.viewer.is_some()
    }
}

impl Render for BoxLayer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.viewer.clone().map(|viewer| {
                // The first GPUI dialog uses priority 10.
                deferred(div().absolute().inset_0().occlude().child(viewer)).with_priority(9)
            }))
    }
}

pub struct GameBox {
    opened_at: Instant,
    revealed_at: Option<Instant>,
    game: i64,
    pose: Pose,
    /// Where the box is sent, which it follows a little behind.
    aim: Pose,
    lens: Lens,
    lens_aim: Lens,
    travel: Travel,
    /// In screen space, independent of where the case was left.
    hand: Rotation,
    hand_aim: Rotation,
    /// A click, waiting to tell whether it is the first of two.
    clicked: Option<Task<()>>,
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
    /// When it was pressed, and how far the pointer went since, to tell a click from a drag.
    pressed: Instant,
    travelled: f32,
    media: bool,
}

/// A picture of the box and what it was drawn from, to tell when it is out of date.
struct Shown {
    image: Arc<RenderImage>,
    drawn: Drawn,
    hits: Hits,
}

#[derive(Clone)]
struct Drawn {
    case: Arc<Case>,
    pose: Pose,
    open: f32,
    inspection: Inspection,
    view: View,
    lens: Lens,
}

impl PartialEq for Drawn {
    fn eq(&self, other: &Self) -> bool {
        let is_same = (self.pose, self.open, self.view, self.lens)
            == (other.pose, other.open, other.view, other.lens);
        is_same && self.inspection == other.inspection && Arc::ptr_eq(&self.case, &other.case)
    }
}

/// The images of a box, as far as they have arrived.
enum Parts {
    Waiting,
    /// Its front could not be had.
    Nothing,
    Ready(Recipe),
}

/// Keep the same framing at every density. Bound the CPU raster and upload
/// costs on large displays, then sharpen the picture after motion stops.
fn raster(stage: Size<Pixels>, scale: f32, moving: bool) -> View {
    let (density, budget) = if moving {
        (scale.min(MOVING_DENSITY), 1_050_000.)
    } else {
        (scale, 5_000_000.)
    };
    let area = f32::from(stage.width) * f32::from(stage.height);
    let density = density.min((budget / area.max(1.)).sqrt());
    let pixels = |side: Pixels| (f32::from(side) * density).round().max(1.) as u32;
    View {
        width: pixels(stage.width),
        height: pixels(stage.height),
    }
}

fn fade(elapsed: Duration, duration: Duration, reduced: bool) -> f32 {
    if reduced {
        return 1.;
    }
    let progress = (elapsed.as_secs_f32() / duration.as_secs_f32()).min(1.);
    1. - (1. - progress).powi(3)
}

/// Part of the way from one pose to another.
fn between(from: Pose, to: Pose, part: f32) -> Pose {
    Pose {
        yaw: from.yaw + (to.yaw - from.yaw) * part,
        pitch: from.pitch + (to.pitch - from.pitch) * part,
    }
}

fn picture(side: &BoxImage, shows_explicit: bool, cx: &mut App) -> Picture {
    let size = if side.explicit && !shows_explicit {
        ImageSize::Blur
    } else {
        ImageSize::Large
    };
    let picture = Cache::Boxes.picture(&side.url, size, cx);
    if size == ImageSize::Large
        && !matches!(picture, Picture::Ready(_))
        && let Some(image) = images::cached_scan(&side.url, ImageSize::Cover, cx)
    {
        return Picture::Ready(image);
    }
    picture
}

/// Only the front is essential. The next repaint fills in any scans that
/// arrived since the last build, without restarting the opening animation.
fn recipe(front: Picture, others: [Option<Picture>; 5], system: Option<String>) -> Parts {
    let [spine, back, disc, cart_front, cart_back] = others.map(|side| match side {
        Some(Picture::Ready(image)) => Some(image),
        _ => None,
    });
    match front {
        Picture::Ready(front) => Parts::Ready(Recipe {
            front,
            spine,
            back,
            disc,
            cart_front,
            cart_back,
            system,
        }),
        Picture::Loading => Parts::Waiting,
        Picture::Missing => Parts::Nothing,
    }
}

/// Starts and stops softly.
fn eased(done: f32) -> f32 {
    match done < 0.5 {
        true => 4. * done.powi(3),
        false => 1. - (2. - 2. * done).powi(3) / 2.,
    }
}

impl GameBox {
    pub fn open(game: i64, window: &mut Window, cx: &mut App) {
        let Some(layer) = layer(window, cx) else {
            return;
        };
        layer.update(cx, |layer, cx| {
            if layer.viewer.is_some() {
                return;
            }
            layer.previous = window.focused(cx).map(|focus| focus.downgrade());
            let viewer = cx.new(|cx| Self::new(game, cx));
            let focus = viewer.read(cx).focus_handle.clone();
            layer.viewer = Some(viewer);
            window.focus(&focus, cx);
            cx.notify();
        });
    }

    fn close(window: &mut Window, cx: &mut App) {
        let Some(layer) = layer(window, cx) else {
            return;
        };
        layer.update(cx, |layer, cx| {
            layer.viewer = None;
            if let Some(focus) = layer.previous.take().and_then(|focus| focus.upgrade()) {
                window.focus(&focus, cx);
            }
            cx.notify();
        });
    }

    fn new(game: i64, cx: &mut Context<Self>) -> Self {
        Self {
            opened_at: Instant::now(),
            revealed_at: None,
            game,
            pose: RESTING,
            aim: RESTING,
            lens: Lens::default(),
            lens_aim: Lens::default(),
            travel: Travel::default(),
            hand: Rotation::identity(),
            hand_aim: Rotation::identity(),
            clicked: None,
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
        if self.travel.target == Target::Examining {
            self.turn_hand(yaw, pitch, cx.reduce_motion());
            cx.notify();
            return;
        }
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

    fn turn_hand(&mut self, yaw: f32, pitch: f32, still: bool) {
        self.hand_aim = self
            .hand_aim
            .then(&Pose { yaw, pitch }.rotation())
            .normalize();
        if still {
            self.hand = self.hand_aim;
        }
    }

    fn go(&mut self, target: Target, cx: &mut Context<Self>) {
        if target == Target::Examining && self.travel.out == 0. {
            self.hand = Rotation::identity();
            self.hand_aim = self.hand;
        }
        self.motion = Motion::Still;
        self.aim = self.pose;
        self.lens_aim = Lens::default();
        if cx.reduce_motion() {
            self.lens = self.lens_aim;
        }
        self.travel.go(target, cx.reduce_motion());
        cx.notify();
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.clicked = None;
        self.grabbed = None;
        self.go(Target::Closed, cx);
        self.turn_to(RESTING, cx);
    }

    /// Decide from the picture under the press, before the double-click delay.
    fn click(&mut self, media: bool, cx: &mut Context<Self>) {
        let target = self.travel.after_click(media);
        self.clicked = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DOUBLE_CLICK).await;
            this.update(cx, |this, cx| {
                this.clicked = None;
                if target == Target::Closed {
                    this.reset(cx);
                } else {
                    this.go(target, cx);
                }
            })
            .ok();
        }));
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
        let travelling = self.travel.advance(passed);
        let in_hand = self.travel.target == Target::Examining;
        match &mut self.motion {
            Motion::Still => {}
            Motion::Turning { from, to, start } => {
                let done = ((now - *start).as_secs_f32() / TURN.as_secs_f32()).min(1.);
                self.pose = between(*from, *to, eased(done));
                self.aim = self.pose;
                if done >= 1. {
                    self.motion = Motion::Still;
                }
            }
            Motion::Coasting(yaw, pitch) => {
                if in_hand {
                    self.hand_aim = self
                        .hand_aim
                        .then(
                            &Pose {
                                yaw: *yaw * passed,
                                pitch: *pitch * passed,
                            }
                            .rotation(),
                        )
                        .normalize();
                } else {
                    self.aim.yaw += *yaw * passed;
                    self.aim.pitch = leaning(self.aim.pitch + *pitch * passed);
                }
                let slower = (-FRICTION * passed).exp();
                *yaw *= slower;
                *pitch *= slower;
                if yaw.abs().max(pitch.abs()) < STILL {
                    self.motion = Motion::Still;
                }
            }
            Motion::Spinning if in_hand => {
                self.turn_hand(SPIN * passed, 0., false);
            }
            Motion::Spinning => {
                self.aim.yaw += SPIN * passed;
                // Back to the usual height, wherever the user left it.
                self.aim.pitch += (RESTING.pitch - self.aim.pitch) * (passed * 2.).min(1.);
            }
        }
        let caught_up = 1. - (-FOLLOW * passed).exp();
        if self.hand != self.hand_aim {
            let delta = self.hand.inverse().then(&self.hand_aim);
            self.hand = if delta.r.abs() > 0.999999 {
                self.hand_aim
            } else {
                self.hand.slerp(&self.hand_aim, caught_up).normalize()
            };
        }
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
        !matches!(self.motion, Motion::Still)
            || self.pose != self.aim
            || self.lens != to
            || self.hand != self.hand_aim
            || travelling
    }

    fn grab(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.motion = Motion::Still;
        self.aim = self.pose;
        let now = Instant::now();
        let bounds = self.stage.get();
        let offset = at - bounds.origin;
        let media = self.shown.as_ref().is_some_and(|shown| {
            shown.hits.media_at(
                f32::from(offset.x) / f32::from(bounds.size.width),
                f32::from(offset.y) / f32::from(bounds.size.height),
            )
        });
        self.grabbed = Some(Grab {
            media,
            at,
            when: now,
            speed: (0., 0.),
            pressed: now,
            travelled: 0.,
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
            travelled: grab.travelled + f32::from(moved.x).hypot(f32::from(moved.y)),
            ..*grab
        };
        if self.travel.target == Target::Examining {
            self.turn_hand(yaw, pitch, cx.reduce_motion());
        } else {
            self.aim = Pose {
                yaw: self.aim.yaw + yaw,
                pitch: (self.aim.pitch + pitch).clamp(-MAX_PITCH, MAX_PITCH),
            };
            if cx.reduce_motion() {
                self.pose = self.aim;
            }
        }
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        /// Held still for this long, a box was put down, and not thrown.
        const HELD: Duration = Duration::from_millis(80);
        const FASTEST: f32 = 9.;
        let Some(grab) = self.grabbed.take() else {
            return;
        };
        if grab.travelled < NUDGE && grab.pressed.elapsed() < CLICK {
            self.click(grab.media, cx);
        } else if grab.when.elapsed() < HELD && !cx.reduce_motion() {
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

    /// Only the game on screen starts a cover download. Hovering the cube
    /// requests the rest of that edition through the same image cache.
    pub(super) fn preload(game: i64, cx: &mut App) {
        let state = AppState::get(cx);
        let visible = state.config.show_explicit_covers;
        if let Some(front) = state.box_of(game).map(|art| art.front.clone()) {
            picture(&front, visible, cx);
        }
    }

    pub(super) fn preload_sides(game: i64, cx: &mut App) {
        Self::parts(game, cx);
    }

    fn parts(game: i64, cx: &mut App) -> Parts {
        let state = AppState::get(cx);
        let shows_explicit = state.config.show_explicit_covers;
        let Some(art) = state.box_of(game).cloned() else {
            return Parts::Nothing;
        };
        // One chosen before what came in it was read takes that of the same box found now.
        let found = (state.boxes_of(game).iter()).find(|other| other.is_same_box(&art));
        let inside = |side: fn(&BoxArt) -> &Option<BoxImage>| {
            side(&art)
                .clone()
                .or_else(|| found.and_then(|found| side(found).clone()))
        };
        let inside = [
            inside(|art| &art.disc),
            inside(|art| &art.cart_front),
            inside(|art| &art.cart_back),
        ];
        let mut load = |side: &BoxImage| picture(side, shows_explicit, cx);
        let front = load(&art.front);
        let others = [&art.spine, &art.back, &inside[0], &inside[1], &inside[2]]
            .map(|side| side.as_ref().map(&mut load));
        recipe(front, others, art.system)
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
                this.case = Some(Arc::new(case));
                this.building = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Draws the box as it is now, unless that is what is shown. One picture at a time: the next one
    /// starts from wherever the box is when this one is done.
    fn draw(&mut self, view: View, reveal: f32, cx: &mut Context<Self>) {
        let Some(case) = self.case.clone() else {
            return;
        };
        let wanted = Drawn {
            case,
            pose: if self.shown.is_none() && !cx.reduce_motion() {
                ARRIVING
            } else {
                self.pose
            },
            open: eased(self.travel.open),
            inspection: Inspection {
                out: self.travel.out,
                rotation: self.hand,
            },
            view,
            lens: Lens {
                zoom: self.lens.zoom * (0.84 + 0.16 * reveal),
                ..self.lens
            },
        };
        if self.drawing.is_some() || (self.shown.as_ref()).is_some_and(|s| s.drawn == wanted) {
            return;
        }
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let job = wanted.clone();
            let frame = cx
                .background_executor()
                .spawn(async move {
                    boxes::frame(
                        &job.case,
                        job.pose,
                        job.open,
                        job.view,
                        job.lens,
                        job.inspection,
                    )
                })
                .await;
            this.update(cx, |this, cx| {
                this.drawing = None;
                let picture = RgbaImage::from_raw(view.width, view.height, frame.pixels);
                if let Some(picture) = picture {
                    let image = Arc::new(RenderImage::new(vec![Frame::new(picture)]));
                    let before = this.shown.replace(Shown {
                        image,
                        drawn: wanted,
                        hits: frame.hits,
                    });
                    // Each picture is drawn once, and would stay in the memory of the graphics card.
                    if let Some(before) = before {
                        cx.drop_image(before.image, None);
                    } else {
                        // Start only after the first frame, never on a texture refresh.
                        this.revealed_at = Some(Instant::now());
                        if !cx.reduce_motion() {
                            this.pose = ARRIVING;
                            this.turn_to(RESTING, cx);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn stage(&self, reveal: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_grabbed = self.grabbed.is_some();
        let view = cx.entity().downgrade();
        // The pointer may leave the box, and the window, while it drags.
        let bounds = self.stage.clone();
        let follow = canvas(
            move |stage, _, _| bounds.set(stage),
            move |_, _, window, _| {
                if is_grabbed {
                    let dragged = view.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() {
                            dragged
                                .update(cx, |this, cx| match event.pressed_button {
                                    Some(MouseButton::Left) => this.drag(event.position, cx),
                                    _ => this.let_go(cx),
                                })
                                .ok();
                        }
                    });
                }
                // A quick click can end before the next frame sees the grab.
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        view.update(cx, |this, cx| this.let_go(cx)).ok();
                    }
                });
            },
        );
        div()
            .id("box")
            .relative()
            .flex_none()
            .size_full()
            .cursor(match is_grabbed {
                true => CursorStyle::ClosedHand,
                false => CursorStyle::OpenHand,
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    match event.click_count {
                        2 => {
                            // The first click did not open it.
                            this.clicked = None;
                            this.reset(cx);
                        }
                        _ => this.grab(event.position, cx),
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let moved = f32::from(event.delta.pixel_delta(px(40.)).y);
                this.zoom((moved * 0.005).exp(), Some(event.position), cx);
                cx.stop_propagation();
            }))
            .children(self.shown.as_ref().map(|shown| {
                img(shown.image.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .opacity(reveal)
            }))
            .child(follow.absolute().size_full())
    }
}

impl Render for GameBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let game = self.game;
        let stage = window.viewport_size();
        let reduced = cx.reduce_motion();
        let dim = fade(self.opened_at.elapsed(), DIM, reduced);
        let reveal = fade(
            self.revealed_at.map_or(Duration::ZERO, |at| at.elapsed()),
            REVEAL,
            reduced,
        );
        let parts = Self::parts(game, cx);
        let unavailable = matches!(parts, Parts::Nothing) && self.case.is_none();
        if let Parts::Ready(recipe) = parts {
            self.build(recipe, cx);
        }
        let moving = self.advance() || self.grabbed.is_some() || reveal < 1.;
        if dim < 1. || (moving && self.shown.is_some()) {
            window.request_animation_frame();
        }
        self.draw(raster(stage, window.scale_factor(), moving), reveal, cx);

        // Keep the controls legible even when a bright cover is zoomed underneath.
        let corner = || {
            div()
                .absolute()
                .right_5()
                .occlude()
                .rounded(theme::RADIUS_SM)
                .bg(color(theme::OVERLAY).opacity(0.82))
        };
        div()
            .id("box-viewer")
            .track_focus(&self.focus_handle)
            .focus_trap("box-viewer", &self.focus_handle)
            .relative()
            .w(stage.width)
            .h(stage.height)
            .overflow_hidden()
            .bg(color(theme::OVERLAY).opacity(0.84 * dim))
            .text_color(color(theme::TEXT))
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
            .when(self.shown.is_some(), |frame| {
                frame.child(self.stage(reveal, cx))
            })
            .when(self.shown.is_none(), |frame| {
                let center = h_flex().size_full().justify_center();
                frame.child(if unavailable {
                    center.child(empty_state(
                        IconName::ImageOff,
                        "Não foi possível carregar a caixa",
                        "As imagens dela não puderam ser baixadas.",
                    ))
                } else {
                    center.when(dim >= 1., |center| center.child(Spinner::new()))
                })
            })
            .child(
                corner().top_5().child(
                    icon_only(Button::new("close-box").glassy(), IconName::X, 31.)
                        .tooltip("Fechar visualização (Esc)")
                        .on_click(|_, window, cx| Self::close(window, cx)),
                ),
            )
            .child(
                corner().bottom_5().child(
                    Button::new("customize-box")
                        .glassy()
                        .icon(IconName::Palette)
                        .label("Personalizar")
                        .tooltip("Escolher outra edição da caixa")
                        .on_click(move |_, window, cx| BoxPicker::open(game, window, cx)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{DIM, Parts, Picture, REVEAL, Target, Travel, fade, raster, recipe};
    use gpui_kit::{RenderImage, px, size};
    use image::{Frame, RgbaImage};
    use std::{sync::Arc, time::Duration};

    #[test]
    fn entrance_finishes_once_and_respects_reduced_motion() {
        for duration in [DIM, REVEAL] {
            assert_eq!(fade(Duration::ZERO, duration, false), 0.);
            assert_eq!(fade(Duration::ZERO, duration, true), 1.);
            assert!((0. ..1.).contains(&fade(duration / 2, duration, false)));
            assert_eq!(fade(duration * 2, duration, false), 1.);
        }
    }

    #[test]
    fn full_window_raster_preserves_aspect_and_sharpens_at_rest() {
        let stage = size(px(3840.), px(2160.));
        let moving = raster(stage, 2., true);
        let still = raster(stage, 2., false);
        assert!(moving.width * moving.height < 1_060_000);
        assert!(still.width * still.height < 5_010_000);
        assert!(still.width > moving.width);
        for view in [moving, still] {
            assert!((view.width as f32 / view.height as f32 - 16. / 9.).abs() < 0.002);
        }
        let small = raster(size(px(800.), px(600.)), 2., false);
        assert_eq!((small.width, small.height), (1600, 1200));
    }

    #[test]
    fn draws_the_front_while_the_other_scans_are_on_the_way() {
        let front = Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::new(1, 1))]));
        let pending = || {
            [
                Some(Picture::Loading),
                Some(Picture::Missing),
                Some(Picture::Loading),
                None,
                None,
            ]
        };
        assert!(matches!(
            recipe(Picture::Loading, pending(), None),
            Parts::Waiting
        ));
        assert!(matches!(
            recipe(Picture::Missing, pending(), None),
            Parts::Nothing
        ));
        let Parts::Ready(first) = recipe(Picture::Ready(front.clone()), pending(), None) else {
            panic!()
        };
        assert!(first.spine.is_none() && first.back.is_none() && first.disc.is_none());
        let mut arrived = pending();
        arrived[2] = Some(Picture::Ready(front.clone()));
        let Parts::Ready(next) = recipe(Picture::Ready(front), arrived, None) else {
            panic!()
        };
        assert_eq!(first.front.id, next.front.id);
        assert!(next.disc.is_some() && next != first);
    }

    #[test]
    fn takes_out_and_returns_the_piece_before_closing() {
        let mut travel = Travel::default();
        assert_eq!(travel.target, Target::Closed);
        travel.go(travel.after_click(false), false);
        assert!(!travel.advance(1.));
        assert_eq!((travel.open, travel.out), (1., 0.));
        travel.go(travel.after_click(true), false);
        assert!(travel.advance(0.3));
        assert!(travel.out > 0. && travel.out < 1.);
        assert!(!travel.advance(1.));
        assert_eq!((travel.target, travel.out), (Target::Examining, 1.));
        travel.go(travel.after_click(true), false);
        assert!(travel.advance(0.25));
        assert!(!travel.advance(1.));
        assert_eq!((travel.open, travel.out), (1., 0.));

        // Click elsewhere or reset while taking it out.
        travel.go(Target::Examining, false);
        travel.advance(0.5);
        travel.go(travel.after_click(false), false);
        assert!(travel.advance(0.2));
        assert_eq!(travel.open, 1.);
        assert!(travel.out > 0.);
        assert!(!travel.advance(1.));
        assert_eq!((travel.open, travel.out), (0., 0.));
    }

    #[test]
    fn reduced_motion_reaches_each_destination_immediately() {
        let mut travel = Travel::default();
        for (target, open, out) in [
            (Target::Open, 1., 0.),
            (Target::Examining, 1., 1.),
            (Target::Open, 1., 0.),
            (Target::Closed, 0., 0.),
        ] {
            travel.go(target, true);
            assert_eq!((travel.open, travel.out), (open, out));
            assert!(!travel.advance(0.01));
        }
    }
}
