//! A case seen in perspective, under the light of a room. Each articulated piece
//! is solid and round outside, so that no part of a piece
//! hides another, and the edge of its whole is the only one to soften. Where pieces cover each other,
//! each pixel puts them one over the other from the nearest, each as much as it covers the pixel: what
//! a buffer of depth would do, but with edges as soft as those of a single piece.

use std::{
    f32::consts::TAU,
    ops::{Add, Mul, Sub},
    thread,
};

use super::{
    case::{Case, Inside, Kind, Spine},
    parts::{self, Look, Part, Placed},
    texture::Reading,
};

/// How far the eye is from the middle of the case, in heights of it. Closer, the sides would lean too
/// much to be read.
const DISTANCE: f32 = 3.4;
/// Seen from higher or lower than this, a case shows little but its top or its bottom.
pub const MAX_PITCH: f32 = 1.2;
/// Of the picture, what the case takes at most however it goes around.
const FILL: f32 = 0.96;
/// Where the light comes from: over the left shoulder of whoever looks.
const LIGHT: Vec3 = Vec3(-0.34, 0.44, 0.83);
/// What every point has of light, and what the light adds to one that faces it.
const AMBIENT: f32 = 0.58;
const DIRECT: f32 = 0.46;
/// What a box of cardboard shows where its print wore off: the grey of the board under it.
const PULP: [f32; 3] = [188., 199., 208.];
/// Pixels out of its triangle where a point of the edge is still looked for.
const REACH: f32 = 0.8;
const MAX_THREADS: usize = 8;
/// What lets light through, seen through it: the clear plastic of a lid and of the middle of a disc.
const CLEAR: [f32; 3] = [214., 218., 222.];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3(pub f32, pub f32, pub f32);

impl Vec3 {
    pub fn dot(self, other: Self) -> f32 {
        self.0 * other.0 + self.1 * other.1 + self.2 * other.2
    }

    fn unit(self) -> Self {
        self * (1. / self.dot(self).sqrt().max(f32::EPSILON))
    }
}

impl Add for Vec3 {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0, self.1 + other.1, self.2 + other.2)
    }
}

impl Sub for Vec3 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        self + other * -1.
    }
}

impl Mul<f32> for Vec3 {
    type Output = Self;

    fn mul(self, by: f32) -> Self {
        Self(self.0 * by, self.1 * by, self.2 * by)
    }
}

/// How the case is turned, in radians. At zero, its front faces the eye.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pose {
    /// Positive shows the spine.
    pub yaw: f32,
    /// Positive shows the top.
    pub pitch: f32,
}

pub type Rotation = euclid::default::Rotation3D<f32>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inspection {
    /// Zero on the seat, one in the hand. Reversing follows the same path.
    pub out: f32,
    pub rotation: Rotation,
}

impl Default for Inspection {
    fn default() -> Self {
        Self {
            out: 0.,
            rotation: Rotation::identity(),
        }
    }
}

impl Pose {
    pub fn rotation(self) -> Rotation {
        Rotation::around_y(euclid::Angle::radians(self.yaw))
            .then(&Rotation::around_x(euclid::Angle::radians(self.pitch)))
    }

    /// `yaw` within half a turn of zero, the same pose.
    pub fn wound(self) -> Self {
        Self {
            yaw: (self.yaw + TAU / 2.).rem_euclid(TAU) - TAU / 2.,
            ..self
        }
    }
}

/// A pose with its angles worked out, since every point goes through them.
#[derive(Clone, Copy)]
struct Turn {
    yaw: (f32, f32),
    pitch: (f32, f32),
}

impl Turn {
    fn new(pose: Pose) -> Self {
        Self {
            yaw: pose.yaw.sin_cos(),
            pitch: pose.pitch.sin_cos(),
        }
    }

    fn apply(&self, point: Vec3) -> Vec3 {
        let (sin, cos) = self.yaw;
        let point = Vec3(
            point.0 * cos + point.2 * sin,
            point.1,
            point.2 * cos - point.0 * sin,
        );
        let (sin, cos) = self.pitch;
        Vec3(
            point.0,
            point.1 * cos - point.2 * sin,
            point.1 * sin + point.2 * cos,
        )
    }
}

/// The picture to draw, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub width: u32,
    pub height: u32,
}

/// What of the picture is seen: how many times closer, and how far the middle of the case is from that
/// of the picture, in heights of it, to the right and down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lens {
    pub zoom: f32,
    pub across: f32,
    pub down: f32,
}

impl Default for Lens {
    fn default() -> Self {
        Self {
            zoom: 1.,
            across: 0.,
            down: 0.,
        }
    }
}

/// Where the eye looks from, and how much a unit takes on the picture.
#[derive(Clone, Copy)]
struct Eye {
    focal: f32,
    centre: (f32, f32),
}

impl Eye {
    /// For pieces that reach this far from the upright line through the middle, seen from above, and
    /// this far up or down. A corner that goes around comes closer to the eye too, and closer still
    /// the more the case leans.
    fn new(reach: f32, tall: f32, pitch: f32, view: View, lens: Lens) -> Self {
        let (sin, cos) = pitch.abs().sin_cos();
        let near = DISTANCE - tall * sin;
        let across = reach / (near * near - reach * reach).sqrt();
        let up = (tall * cos + reach * sin) / (near - reach * cos);
        let fits = |side: u32, taken: f32| side as f32 / 2. * FILL / taken;
        Self {
            focal: fits(view.width, across).min(fits(view.height, up)) * lens.zoom,
            centre: (
                view.width as f32 / 2. + lens.across * view.height as f32,
                view.height as f32 * (0.5 + lens.down),
            ),
        }
    }

    /// The place on the picture, and how near it is.
    fn project(&self, point: Vec3) -> (f32, f32, f32) {
        let near = 1. / (DISTANCE - point.2);
        let scale = self.focal * near;
        (
            self.centre.0 + point.0 * scale,
            self.centre.1 - point.1 * scale,
            near,
        )
    }
}

/// A number that changes evenly over the picture.
type Plane = [f32; 3];

fn on(plane: &Plane, x: f32, y: f32) -> f32 {
    plane[0] * x + plane[1] * y + plane[2]
}

/// A point of the surface: where it is on the case and the way it faces.
#[derive(Clone, Copy)]
struct Corner {
    place: Vec3,
    facing: Vec3,
    /// On the picture.
    at: (f32, f32, f32),
}

/// A piece of the surface that faces the eye.
struct Triangle {
    /// How far inside of each edge a pixel is.
    edges: [Plane; 3],
    top: f32,
    bottom: f32,
    /// How much of each corner there is at a pixel.
    shares: [Plane; 3],
    corners: [Corner; 3],
}

impl Triangle {
    fn new(corners: [Corner; 3]) -> Option<Self> {
        let [a, b, c] = corners.map(|corner| corner.at);
        // Twice the area. The corners go as a clock does when seen from outside.
        let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if area < 1e-3 {
            return None;
        }
        let shares = [(b, c), (c, a), (a, b)].map(|(from, to)| {
            let (dx, dy) = ((to.0 - from.0) / area, (to.1 - from.1) / area);
            [-dy, dx, dy * from.0 - dx * from.1]
        });
        let edges = shares.map(|share| {
            let length = share[0].hypot(share[1]).max(f32::EPSILON);
            share.map(|part| part / length)
        });
        let heights = [a.1, b.1, c.1];
        Some(Self {
            edges,
            top: heights.into_iter().fold(f32::INFINITY, f32::min) - REACH,
            bottom: heights.into_iter().fold(f32::NEG_INFINITY, f32::max) + REACH,
            shares,
            corners,
        })
    }

    /// Says in `found` which pixels of a row are its own: those deeper inside it than in any other.
    fn claim(&self, index: u16, y: f32, found: &mut [(f32, u16)]) {
        let (mut start, mut end) = (0., found.len() as f32);
        for [a, b, c] in self.edges {
            let rest = b * y + c + REACH;
            if a.abs() < 1e-6 {
                if rest <= 0. {
                    return;
                }
            } else if a > 0. {
                start = f32::max(start, -rest / a - 1.);
            } else {
                end = f32::min(end, -rest / a + 1.);
            }
        }
        if end <= start {
            return;
        }
        let range = start as usize..(end.ceil() as usize).min(found.len());
        for (x, best) in range.clone().zip(&mut found[range]) {
            let x = x as f32 + 0.5;
            let inside = (self.edges.iter())
                .map(|edge| on(edge, x, y))
                .fold(f32::INFINITY, f32::min);
            if inside > best.0 {
                // Beyond a corner the extended edge lines can pass close to
                // the pixel while the triangle itself is several pixels away.
                let distance = if inside < 0. {
                    -self.closest(x, y).0.sqrt()
                } else {
                    inside
                };
                if distance > best.0 {
                    *best = (distance, index);
                }
            }
        }
    }

    /// Squared distance and barycentric weights of the nearest boundary point.
    fn closest(&self, x: f32, y: f32) -> (f32, [f32; 3]) {
        let mut best = f32::INFINITY;
        let mut weights = [0.; 3];
        for i in 0..3 {
            let j = (i + 1) % 3;
            let (a, b) = (self.corners[i].at, self.corners[j].at);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(f32::EPSILON))
                .clamp(0., 1.);
            let d = (a.0 + t * dx - x).powi(2) + (a.1 + t * dy - y).powi(2);
            if d < best {
                best = d;
                weights = [0.; 3];
                weights[i] = 1. - t;
                weights[j] = t;
            }
        }
        (best, weights)
    }

    fn look(&self, x: f32, y: f32) -> (Vec3, Vec3) {
        // Sample the nearest point at the softened edge, then correct for perspective.
        let mut weights: [f32; 3] = std::array::from_fn(|i| on(&self.shares[i], x, y));
        if weights.iter().any(|&w| w < 0.) {
            weights = self.closest(x, y).1;
        }
        let shares: [f32; 3] = std::array::from_fn(|i| weights[i] * self.corners[i].at.2);
        let whole = 1. / (shares[0] + shares[1] + shares[2]).max(f32::EPSILON);
        let mix = |read: fn(&Corner) -> Vec3| {
            let [a, b, c] = std::array::from_fn(|i| read(&self.corners[i]) * shares[i]);
            (a + b + c) * whole
        };
        (
            mix(|corner| corner.place),
            mix(|corner| corner.facing).unit(),
        )
    }
}

/// The edge of the whole case on the picture: how far inside of each line a pixel is.
fn outline(corners: &[Corner]) -> Vec<Plane> {
    let mut points: Vec<_> = (corners.iter())
        .map(|corner| (corner.at.0, corner.at.1))
        .collect();
    points.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let half = |points: &mut dyn Iterator<Item = (f32, f32)>| {
        let mut line: Vec<(f32, f32)> = Vec::new();
        for point in points {
            while let [.., before, last] = line[..]
                && cross(before, last, point) <= 0.
            {
                line.pop();
            }
            line.push(point);
        }
        line.pop();
        line
    };
    let mut around = half(&mut points.iter().copied());
    around.extend(half(&mut points.iter().rev().copied()));
    (0..around.len())
        .filter_map(|index| {
            let (from, to) = (around[index], around[(index + 1) % around.len()]);
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let length = dx.hypot(dy);
            let (dx, dy) = (dx / length, dy / length);
            (length > 1e-4).then_some([-dy, dx, dy * from.0 - dx * from.1])
        })
        .collect()
}

/// What a point is made of.
struct Matter {
    colour: [f32; 3],
    /// How smooth it is: 1 for plastic, less for paper that nothing covers.
    gloss: f32,
    facing: Vec3,
    /// How much light it stops: less for clear plastic, nothing in the hole of a disc.
    solid: f32,
    /// The way the tracks of a disc run there, which spread what they mirror into colours, and how
    /// much they show.
    tracks: Option<(Vec3, f32)>,
}

impl Matter {
    fn of(colour: [f32; 3], gloss: f32, facing: Vec3) -> Self {
        Self {
            colour,
            gloss,
            facing,
            solid: 1.,
            tracks: None,
        }
    }
}

/// What every point needs to know to be coloured.
struct Scene<'a> {
    case: &'a Case,
    turn: Turn,
    front: Reading<'a>,
    spine: Reading<'a>,
    back: Reading<'a>,
    /// Of what came in the box, as photographed.
    label: Option<Reading<'a>>,
    label_back: Option<Reading<'a>>,
    /// How open the box is, from 0 to 1.
    open: f32,
    /// Heights of the case that a pixel takes.
    pixel: f32,
    media_pixel: f32,
}

impl<'a> Scene<'a> {
    fn new(
        case: &'a Case,
        pose: Pose,
        open: f32,
        eye: &Eye,
        media_eye: &Eye,
        parts: &[Part],
    ) -> Self {
        let turn = Turn::new(pose);
        let shape = &case.shape;
        let (x, z) = (shape.width / 2., shape.depth / 2.);
        let span = |a: Vec3, b: Vec3| {
            let (a, b) = (eye.project(turn.apply(a)), eye.project(turn.apply(b)));
            (a.0 - b.0).hypot(a.1 - b.1)
        };
        let side = |from: Vec3, to: Vec3| {
            let middle = (from + to) * 0.5;
            let up = Vec3(0., 0.5, 0.);
            (span(from, to), span(middle - up, middle + up))
        };
        let placed = |look, point| {
            parts
                .iter()
                .find(|p| p.look == look)
                .map_or(point, |p| p.placed.point(point))
        };
        let front = side(
            placed(Look::Lid, Vec3(-x, 0., z)),
            placed(Look::Lid, Vec3(x, 0., z)),
        );
        let back = side(
            placed(Look::Base, Vec3(-x, 0., -z)),
            placed(Look::Base, Vec3(x, 0., -z)),
        );
        let spine = match shape.spine {
            Spine::Left if shape.kind == Kind::Keep => side(
                placed(Look::Spine, Vec3(-z, 0., 0.)),
                placed(Look::Spine, Vec3(z, 0., 0.)),
            ),
            Spine::Left => side(
                placed(Look::Base, Vec3(-x, 0., -z)),
                placed(Look::Base, Vec3(-x, 0., z)),
            ),
            // Read across from the front to the back, and along from the left to the right.
            Spine::Top => (
                span(Vec3(0., 0.5, -z), Vec3(0., 0.5, z)),
                span(Vec3(-x, 0.5, 0.), Vec3(x, 0.5, 0.)),
            ),
        };
        // The label can now be edge-on while the cover is facing us, or vice versa.
        let (wide, tall, _) = parts::inside_size(case);
        let media = parts.iter().find(|p| p.look.is_media());
        let size = |axis| {
            media.map_or(1., |p| {
                span(p.placed.point(axis * -0.5), p.placed.point(axis * 0.5)) * media_eye.focal
                    / eye.focal
            })
        };
        let shown = (size(Vec3(wide, 0., 0.)), size(Vec3(0., tall, 0.)));
        let labelled = |label: &'a Option<super::texture::Texture>| {
            label.as_ref().map(|label| label.reading(shown.0, shown.1))
        };
        Self {
            case,
            turn,
            front: case.front.reading(front.0, front.1),
            spine: case.spine.reading(spine.0, spine.1),
            back: case.back.reading(back.0, back.1),
            label: labelled(&case.label),
            label_back: labelled(&case.label_back),
            open,
            pixel: DISTANCE / eye.focal,
            media_pixel: DISTANCE / media_eye.focal,
        }
    }

    /// What a point of a piece is made of, where it is on the piece.
    fn shade(&self, look: Look, place: Vec3, facing: Vec3) -> Matter {
        let shape = &self.case.shape;
        let mm = self.mm();
        let meet = parts::tray(shape);
        let lid = parts::lid_inside(shape);
        match look {
            Look::Sleeve => self.cardboard(place, facing),
            // Its edge too, which is round, and would take the seam of the sides.
            Look::Base if facing.2 > 0.2 && place.2 > meet - mm => self.inner(place, facing, true),
            Look::Lid if facing.2 < -0.2 && place.2 < lid + mm => self.inner(place, facing, false),
            Look::Lid if shape.kind == Kind::Jewel => self.clear_lid(place, facing),
            Look::Spine => self.strip(place, facing),
            Look::Clip | Look::Tooth | Look::Pin | Look::Rib => {
                let glow = match look {
                    Look::Clip | Look::Pin if shape.kind == Kind::Jewel => 0.42,
                    Look::Rib => 0.06,
                    _ => 0.13,
                };
                Matter::of(self.blend(self.case.plastic, CLEAR, glow), 1., facing)
            }
            Look::Base | Look::Lid if shape.kind == Kind::Keep && facing.0 < -0.7 => {
                self.plastic(place, facing, mm)
            }
            Look::Base | Look::Lid => self.matter(place, facing),
            Look::Rim if shape.kind == Kind::Jewel => {
                let spine = facing.0.abs() > 0.7 && place.0.abs() > shape.width / 2. - mm;
                let bridge = facing.2 > 0.7 && place.0 < shape.hinge - shape.width / 2.;
                if spine || bridge || facing.1.abs() > 0.7 {
                    self.jewel(place, facing)
                } else {
                    Matter::of(self.case.plastic, 0.88, facing)
                }
            }
            Look::Rim => self.plastic(place, facing, mm),
            Look::Rail => Matter::of(self.case.inside_plastic, 0.62, facing),
            Look::Board => self.contacts(place, facing),
            Look::Disc => self.disc(place, facing),
            Look::Card => self.card(place, facing),
        }
    }

    /// The strip is modelled flat, from the back fold to the front fold. Neither
    /// coordinate of the scan depends on the angle between the covers.
    fn strip(&self, place: Vec3, facing: Vec3) -> Matter {
        let shape = &self.case.shape;
        let edge = shape.depth / 2. - place.0.abs();
        let mm = self.mm();
        if facing.2 < 0.4 {
            let shade = 0.8 - 0.3 * self.line(edge - 1.6 * mm, 0.45 * mm);
            return Matter::of(self.case.plastic.map(|c| c * shade), 0.85, facing);
        }
        let tall = 0.5 - shape.margin;
        let paper = self
            .spine
            .at(0.5 + place.0 / shape.depth, 0.5 - place.1 / (2. * tall));
        let covered = self.past(tall - place.1.abs());
        Matter::of(
            self.blend(self.case.plastic, paper, covered),
            1.,
            ripple(place, facing, covered),
        )
    }

    /// The inside of a half of a case: its plastic with a rim around it, and the hub of the disc or
    /// the holder of the card in the half that stays, or the clips of the booklet in the other.
    fn inner(&self, place: Vec3, facing: Vec3, is_base: bool) -> Matter {
        let shape = &self.case.shape;
        let mm = self.mm();
        let x = shape.width / 2.;
        if shape.kind == Kind::Jewel && !is_base {
            // The back of the booklet, seen through the lid, and the lid around it.
            let from = place.0 + x - shape.hinge;
            let wide = shape.width - shape.hinge - shape.lip;
            let inside = (from.min(wide - from)).min(0.5 - shape.margin - place.1.abs());
            let part = self.past(inside);
            return Matter {
                solid: part + 0.25 * (1. - part),
                ..Matter::of(self.blend(CLEAR, self.case.paper, part), 1., facing)
            };
        }
        let mut shade = 0.88 + 0.16 * place.1 - 0.1 * place.0;
        let from_edge = (x - place.0.abs()).min(0.5 - place.1.abs());
        // The rim stands around it, lit on its top, with a little shade inside of it.
        shade *= 1. + 0.14 * self.past(2.2 * mm - from_edge);
        shade *= 1. - 0.25 * self.line(from_edge - 2.5 * mm, 0.6 * mm);
        shade *= 1. - 0.39 * (1. - from_edge / (9. * mm)).clamp(0., 1.).powi(2);
        let (across, up) = parts::seat(self.case);
        let (dx, dy) = (place.0 - across, place.1 - up);
        if is_base != parts::left_tray(self.case) {
            match self.case.inside {
                Inside::Disc { .. } => {
                    let away = dx.hypot(dy);
                    shade *= 1. - 0.55 * self.past(7.5 * mm - away);
                    shade *= 1. + 0.22 * self.line(away - 19. * mm, 0.8 * mm);
                    // Interrupted guide around the perimeter and two finger wells.
                    let radius = parts::inside_size(self.case).0 / 2.;
                    let edge = away - radius;
                    let gap = if self.case.system == "GC" {
                        (dx.abs() - dy.abs()).abs()
                    } else {
                        dy.abs()
                    };
                    let rim = self.past(gap - 11. * mm);
                    shade *= 1. - 0.28 * self.past(1.3 * mm - edge);
                    shade *= 1.
                        + rim
                            * (0.38 * self.line(edge - 1.6 * mm, 1.4 * mm)
                                - 0.39 * self.line(edge - 2.9 * mm, 1. * mm));
                    let outer = if self.case.system == "GC" { 8. } else { 3.7 };
                    shade *= 1. - rim * 0.38 * self.line(edge - outer * mm, 1.6 * mm);
                    shade *= 1. + rim * 0.45 * self.line(edge - (outer - 1.35) * mm, 1.1 * mm);
                    let well = 1. - self.past(gap - 10. * mm);
                    shade *=
                        1. - well * 0.22 * self.past(4. * mm - edge) * self.past(edge + 11. * mm);
                }
                Inside::Card { .. } | Inside::Umd { .. } => {
                    let (wide, tall, _) = parts::inside_size(self.case);
                    let room = if matches!(self.case.inside, Inside::Umd { .. }) {
                        let arc = if dy > 0. {
                            dx.hypot(dy)
                        } else {
                            dx.hypot(dy - wide * 0.75) - wide * 0.75
                        };
                        wide / 2. + mm - arc.max(dx.abs())
                    } else {
                        (wide / 2. + mm - dx.abs()).min(tall / 2. + mm - dy.abs())
                    };
                    shade *= 1. - 0.29 * self.line(room + 2.6 * mm, 1.7 * mm);
                    shade *= 1. + 0.19 * self.line(room + 1.5 * mm, 1. * mm);
                    shade *= 1. - 0.3 * self.past(room);
                    shade *= 1. + 0.2 * self.line(room, 0.5 * mm);
                }
            }
            if shape.kind == Kind::Jewel {
                // The ribs of the hinge, beside the tray.
                let from = place.0 + x - shape.hinge;
                let is_rib = from < -2.5 * mm && from > -(shape.hinge - 4. * mm);
                let rib = ((from / mm * 2.2).sin() * 0.5 + 0.5) * f32::from(u8::from(is_rib));
                shade *= 1. + 0.2 * rib;
            }
        } else {
            // The little shadow under the free end of each raised clip.
            let dx = (place.0 + x - shape.hinge - 10. * mm).abs();
            let dy = (0.5 - place.1.abs() - 16.7 * mm).abs();
            shade *= 1. - 0.38 * self.past((7. * mm - dx).min(3.2 * mm - dy));
        }
        let glow = (0.53 + 0.44 * place.1 - 0.24 * place.0).max(0.);
        let plastic = self
            .case
            .plastic
            .map(|part| (part + glow * (12. + self.case.clear * 14.)) * shade);
        Matter::of(plastic, 0.84, facing)
    }

    /// The clear lid of a jewel case, when it opens: the booklet in it, and clear plastic elsewhere.
    fn clear_lid(&self, place: Vec3, facing: Vec3) -> Matter {
        let matter = self.jewel(place, facing);
        let shape = &self.case.shape;
        let x = shape.width / 2.;
        let from = place.0 + x - shape.hinge;
        let wide = shape.width - shape.hinge - shape.lip;
        let inside = (from.min(wide - from)).min(0.5 - shape.margin - place.1.abs());
        let part = match facing.2 > 0.7 {
            true => self.past(inside),
            false => 0.,
        };
        Matter {
            colour: self.blend(CLEAR, matter.colour, part),
            solid: part + 0.16 * (1. - part),
            ..matter
        }
    }

    /// A disc, its label up: a hole, clear plastic around it, the label on one side and the tracks of
    /// its data on the other, which spread the light into colours.
    fn disc(&self, place: Vec3, facing: Vec3) -> Matter {
        let mm = self.mm();
        let past = |distance: f32| (distance / self.media_pixel + 0.5).clamp(0., 1.);
        let line = |distance: f32, width: f32| {
            let shown = width.max(self.media_pixel);
            past(shown / 2. - distance.abs()) * width / shown
        };
        let black = matches!(self.case.inside, Inside::Disc { black: true, .. });
        let (wide, ..) = parts::inside_size(self.case);
        let away = place.0.hypot(place.1);
        let metal = if black {
            [34., 34., 38.]
        } else {
            [176., 179., 184.]
        };
        if facing.2.abs() < 0.6 {
            return Matter::of(metal, 1., facing);
        }
        let hole = past(away - 7.5 * mm);
        // The clear plastic in the middle, with the ring it is stacked on.
        let clear = 1. - past(away - 16.5 * mm);
        let ring = line(away - 11.5 * mm, 0.8 * mm);
        let clear_solid = 0.25 + 0.35 * ring;
        let mut matter = match facing.2 > 0. {
            true => {
                let plain = [190., 192., 197.];
                let [b, g, r, a] = match &self.label {
                    Some(label) => {
                        let (u, v) = (0.5 + place.0 / wide, 0.5 - place.1 / wide);
                        label.solid_at(u, v)
                    }
                    None => [0.; 4],
                };
                // A scan may include an opaque background through the hub. Its
                // premultiplied colour and alpha must be masked together.
                let ink = past(away - 12.5 * mm);
                let printed = a / 255. * ink;
                let under = self.blend(plain, CLEAR, clear);
                let colour = [b, g, r].map(|c| c * ink);
                let colour = std::array::from_fn(|i| colour[i] + under[i] * (1. - printed));
                let solid = printed + (1. - printed) * (clear_solid * clear + (1. - clear));
                Matter {
                    solid,
                    ..Matter::of(colour, 0.5 + 0.4 * (1. - printed), facing)
                }
            }
            false => {
                let tangent = Vec3(-place.1, place.0, 0.) * (1. / away.max(f32::EPSILON));
                let dark = if black {
                    [16., 16., 19.]
                } else {
                    [74., 76., 82.]
                };
                let rim = past(away - wide / 2. + 0.9 * mm);
                let strength = if black { 0.055 } else { 1. } * (1. - clear) * (1. - rim);
                let substrate = self.blend(dark, metal, rim);
                Matter {
                    solid: clear_solid * clear + (1. - clear),
                    tracks: Some((tangent, strength)),
                    ..Matter::of(self.blend(substrate, CLEAR, clear), 1., facing)
                }
            }
        };
        let edge = line(away - 7.8 * mm, 0.55 * mm);
        matter.colour = self.blend(matter.colour, CLEAR, edge * 0.7);
        matter.solid = (matter.solid + edge * 0.5).min(1.) * hole;
        matter
    }

    /// Gold fingers share one board. Keep the pad gaps in physical space
    /// instead of stretching them over the protective ribs or the end lips.
    fn contacts(&self, place: Vec3, facing: Vec3) -> Matter {
        let (w, h, _) = parts::inside_size(self.case);
        let (x, y) = (0.5 + place.0 / w, 0.5 - place.1 / h);
        let system = self.case.system.as_str();
        let (margin, count, top, bottom) = match system {
            "PSVITA" => (0.174, 10., 0.802, 0.951),
            "DS" | "3DS" => (0.11, 17., 0.724, 0.92),
            "NS" | "NS2" => (0.08, 16., 0.515, 0.919),
            "NES" => (0.11, 36., 0.904, 0.971),
            "SNES" => (0.124, 31., 0.877, 0.968),
            "N64" => (0.135, 25., 0.866, 0.971),
            "MD" => (0.103, 32., 0.863, 0.971),
            _ => (
                0.058,
                32.,
                if system == "GBA" { 0.835 } else { 0.905 },
                0.973,
            ),
        };
        let handheld = matches!(system, "PSVITA" | "DS" | "3DS" | "NS" | "NS2");
        let mut base = if handheld {
            [30., 33., 32.]
        } else {
            [43., 77., 35.]
        };
        let width = match system {
            "3DS" => 0.76,
            "DS" => 0.83,
            _ => 1. - 2. * margin,
        };
        let mut pitch = width / count;
        let mut u = (x - margin) / pitch;
        let mut top = top;
        let mut bottom = bottom;
        let mut split = false;
        if matches!(system, "NS" | "NS2") {
            // Each window exposes both long and split pads on the PCB.
            let (left, span, n) = if x < 0.295 {
                (0.093, 0.186, 3.)
            } else {
                (0.311 + ((x - 0.295) / 0.154).floor() * 0.154, 0.122, 2.)
            };
            pitch = span / n;
            u = (x - left) / pitch;
            split = u.floor() == 0.;
            if u.floor() == 1. {
                top -= 0.026;
            } else {
                bottom -= 0.035;
            }
        }
        let finger = if system == "SNES" && !(4. ..27.).contains(&u) {
            0.
        } else {
            1.
        };
        let edge = (0.42 - (u.fract() - 0.5).abs()) * pitch * w;
        let mut end = (y - top).min(bottom - y) * h;
        if split {
            end = end.min(((y - 0.69).abs() - 0.028) * h);
        }
        let mut pad = (edge.min(end) / self.media_pixel + 0.5).clamp(0., 1.) * finger;
        if facing.2.abs() < 0.7
            || (handheld && facing.2 > 0.)
            || (matches!(system, "GB" | "GBC" | "GBA") && facing.2 < 0.)
        {
            pad = 0.;
            base = base.map(|c| c * 0.67);
        }
        let shine = (u * 12.).sin() * 6. + (y * 18. + x * 4.).cos() * 17. + 5.;
        Matter::of(
            self.blend(base, [83. + shine, 171. + shine, 206. + shine], pad),
            0.3 + pad,
            facing,
        )
    }

    /// A cartridge or a card: its photographs on its front and its back, as large as they fit
    /// without being stretched, and its plastic around them.
    fn card(&self, place: Vec3, facing: Vec3) -> Matter {
        let (wide, tall, depth) = parts::inside_size(self.case);
        let plastic = self.case.inside_plastic;
        let (x, y) = (0.5 + place.0 / wide, 0.5 - place.1 / tall);
        // The inside of an open socket is unprinted.
        if facing.2.abs() > 0.7 && place.2 * facing.2.signum() < 0.405 * depth {
            return Matter::of(plastic.map(|c| c * 0.43), 0.22, facing);
        }
        if matches!(self.case.inside, Inside::Umd { .. })
            && facing.2 < -0.7
            && self.label_back.is_none()
        {
            let radius = place.0.hypot(place.1);
            let ring = radius / wide;
            let port = x > 0.61 && (y - 0.5).abs() < 0.102;
            let inner = if ring < 0.093 {
                [121., 124., 129.]
            } else {
                [192., 194., 197.]
            };
            let colour = if ring < 0.117 || (port && ring < 0.463) {
                inner
            } else if ring < 0.445 {
                [205., 208., 211.]
            } else {
                plastic
            };
            let rim = self
                .line_media((ring - 0.117) * wide, 0.014 * wide)
                .max(self.line_media((ring - 0.441) * wide, 0.007 * wide));
            return Matter {
                tracks: Some((
                    Vec3(-place.1, place.0, 0.) * (1. / radius.max(f32::EPSILON)),
                    if port { 0.66 } else { 0.14 },
                )),
                ..Matter::of(colour.map(|c| c * (1. - 0.35 * rim)), 0.88, facing)
            };
        }
        let printed =
            |reading: &Option<Reading>, texture: &Option<super::texture::Texture>, u: f32| {
                let (Some(reading), Some(texture)) = (reading, texture) else {
                    return plastic;
                };
                let aspect = texture.width as f32 / texture.height as f32;
                let scale = (wide / aspect).min(tall);
                let (shown_wide, shown_tall) = (aspect * scale, scale);
                let (u, v) = (0.5 + u / shown_wide, 0.5 - place.1 / shown_tall);
                if !(0. ..=1.).contains(&u) || !(0. ..=1.).contains(&v) {
                    return plastic;
                }
                let [b, g, r, a] = reading.solid_at(u, v);
                let left = 1. - a / 255.;
                [
                    b + plastic[0] * left,
                    g + plastic[1] * left,
                    r + plastic[2] * left,
                ]
            };
        let colour = if facing.2 > 0.7 {
            printed(&self.label, &self.case.label, place.0)
        } else if facing.2 < -0.7 {
            // Seen from behind, its left is on the right of the front.
            printed(&self.label_back, &self.case.label_back, -place.0)
        } else {
            plastic.map(|part| part * 0.9)
        };
        let mut colour = colour;
        if facing.2.abs() < 0.7 {
            let seam = self.line_media(place.2, depth * 0.043);
            colour = colour.map(|c| c * (1. - 0.53 * seam));
        } else if matches!(self.case.inside, Inside::Card { .. })
            && (if facing.2 > 0. {
                self.label.is_none()
            } else {
                self.label_back.is_none()
            })
        {
            let shade = self.moulding(x, y, wide, tall, facing.2 > 0.);
            let light = 0.86 + 0.18 * (1. - y) + 0.09 * (1. - x);
            let grain = (noise(place * (310. / wide)) - 0.5) * 7.;
            colour = colour.map(|c| (c * light + 12. * (1. - y) + grain) * shade);
        }
        Matter::of(colour, 0.55, facing)
    }

    fn line_media(&self, delta: f32, width: f32) -> f32 {
        ((width * 0.5 - delta.abs()) / self.media_pixel + 0.5).clamp(0., 1.)
    }

    /// Unlabelled plastic retains the moulded label well, grips and fasteners.
    fn moulding(&self, x: f32, y: f32, w: f32, h: f32, front: bool) -> f32 {
        let system = self.case.system.as_str();
        let mut shade = 1.;
        let rect =
            |l: f32, t: f32, r: f32, b: f32| ((x - l).min(r - x) * w).min((y - t).min(b - y) * h);
        let line = |distance| self.line_media(distance, w * 0.005);
        let inset = |distance| 1. - 0.28 * line(distance) + 0.15 * line(distance + w * 0.006);
        let side = x.min(1. - x);
        if front {
            let well = match system {
                "GB" | "GBC" => rect(0.1, 0.264, 0.90, 0.883),
                "GBA" => rect(0.129, 0.22, 0.871, 0.87),
                "SNES" => rect(0.2, 0., 0.8, 0.45),
                "NES" => rect(0.37, 0., 0.89, 0.68),
                "MD" => rect(0.14, 0., 0.86, 0.88),
                "N64" => rect(0.26, 0.085, 0.74, 0.913),
                _ => rect(0.07, 0.09, 0.93, 0.87),
            };
            shade *= inset(well);
            if well > 0. {
                shade *= 0.87;
            }
            if system == "SNES" && side < 0.16 {
                shade *= inset((y % 0.16 - 0.08) * h);
            }
            if matches!(system, "GB" | "GBC" | "GBA") {
                let r = if system == "GBA" { 0.064 } else { 0.073 };
                let groove = r - ((x - 0.5).abs() - 0.244).max(0.).hypot((y - 0.139) * h / w);
                shade *= inset(groove * w);
                if groove > 0. {
                    shade *= 0.82 + groove;
                }
            }
            if system == "SNES" {
                shade *= inset(rect(0.206, 0.6, 0.794, 1.1));
            }
            if matches!(
                system,
                "NS" | "NS2" | "DS" | "3DS" | "PSVITA" | "GBA" | "GB" | "GBC"
            ) && y > 0.884
                && y < 0.95 - 0.6 * (x - 0.5).abs()
            {
                shade *= 0.58;
            }
        } else {
            let (sx, sy) = match system {
                "N64" => (0.18, 0.19),
                "NES" => (0.055, 0.765),
                "MD" => (0.22, 0.513),
                "GBA" | "GB" | "GBC" => (0.5, 0.617),
                _ => (-1., 0.),
            };
            if sx >= 0. {
                let r = ((side - sx) * w).hypot((y - sy) * h);
                let bolt = if sx == 0.5 { 0.044 * w } else { 0.021 * w };
                shade *= inset(r - bolt);
                if r < bolt {
                    shade *= if r < bolt * 0.57 { 0.67 } else { 0.25 };
                }
            }
            if matches!(system, "N64" | "SNES" | "NES" | "MD") {
                let well = match system {
                    "NES" => rect(0.204, 0.557, 0.796, 0.788),
                    "MD" => rect(0.186, 0.60, 0.814, 0.932),
                    "SNES" => rect(0.212, 0.171, 0.788, 0.495),
                    _ => rect(0.149, 0.315, 0.851, 0.845),
                };
                shade *= inset(well);
                if well > 0. {
                    shade *= 0.93;
                }
            }
            if system == "SNES" && (side < 0.21 || y > 0.5) {
                shade *= inset((y % 0.155 - 0.13) * h);
            }
            if system == "NES" {
                let grip = rect(0.154, -0.03, 0.349, 0.148);
                shade *= inset(grip);
                if grip > 0. {
                    shade *= 0.58 + 0.11 * (y * 291.).sin();
                }
            }
            if matches!(system, "GB" | "GBC" | "GBA") {
                let edge = side * w;
                shade *= inset(edge - w * 0.065);
                shade *= inset((y - 0.17) * h);
                if side < 0.065 {
                    shade *= 0.86;
                }
            }
            if system == "MD" && (0.13..0.87).contains(&x) {
                shade *= 1. - 0.36 * self.line_media((y - 0.27) * h, 0.086 * h);
            }
        }
        shade
    }

    /// Part of the way from one colour to another.
    fn blend(&self, from: [f32; 3], to: [f32; 3], part: f32) -> [f32; 3] {
        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part)
    }

    /// How much of a pixel is on the far side of a line this far away.
    fn past(&self, distance: f32) -> f32 {
        (distance / self.pixel + 0.5).clamp(0., 1.)
    }

    /// A line of this width, and how much of it is at this distance from its middle.
    fn line(&self, away: f32, width: f32) -> f32 {
        // Thinner than a pixel, it fades and does not break.
        let shown = width.max(self.pixel);
        self.past(shown / 2. - away.abs()) * width / shown
    }

    fn matter(&self, place: Vec3, facing: Vec3) -> Matter {
        match self.case.shape.kind {
            Kind::Keep => self.keep(place, facing),
            Kind::Jewel => self.jewel(place, facing),
            Kind::Cardboard => self.cardboard(place, facing),
        }
    }

    /// The plastic where nothing is printed, with what is cut in its sides.
    fn plastic(&self, place: Vec3, facing: Vec3, mm: f32) -> Matter {
        let shape = &self.case.shape;
        let flat = facing.2.abs();
        // Seen through its edges, plastic that lets light through is brighter.
        let glow = 1. + self.case.clear * (1. - flat) * 0.35;
        let mut shade = glow;
        let side = (1. - flat * 2.).clamp(0., 1.);
        // Where the two halves meet, all around but by the hinge.
        let by_hinge = self.past(-place.0 - shape.width / 2. + 7. * mm);
        let seam = self.line(place.2, 0.5 * mm) * (1. - by_hinge) * side;
        let lip = self.line(place.2 - 0.6 * mm, 0.5 * mm) * (1. - by_hinge) * side;
        shade *= 1. - 0.6 * seam;
        shade += 0.25 * lip;
        // The notch for the thumb, in the middle of the side that opens.
        let opens = (facing.0 * 2. - 1.).clamp(0., 1.);
        let (across, along) = (place.2 / (2.6 * mm), place.1 / (9. * mm));
        let notch = 1. - (across * across + along.powi(4)).sqrt();
        shade *= 1. - 0.4 * opens * self.past(notch * 2.6 * mm);
        Matter::of(self.case.plastic.map(|part| part * shade), 0.75, facing)
    }

    fn keep(&self, place: Vec3, facing: Vec3) -> Matter {
        let shape = &self.case.shape;
        let mm = self.mm();
        let x = shape.width / 2.;
        let (bend, flat) = (shape.half_fold(), shape.fold);
        // Map the paper from the middle of the fold to the free edge.
        let on_fold = place.0 < -x + flat && facing.0 < -1e-3;
        let from_fold = match on_fold {
            // Half of a right angle is the middle.
            true => {
                let turned = facing.2.abs().atan2(-facing.0) / std::f32::consts::FRAC_PI_4 - 1.;
                turned * bend
            }
            false => place.0 + x - flat + bend,
        };
        let length = shape.width - flat - shape.lip + bend;
        let tall = 0.5 - shape.margin;
        // How far inside the paper, from its three free sides.
        let inside = (tall - place.1.abs()).min(length - from_fold);
        let is_side = facing.0 > 0.4 || facing.1.abs() > 0.6;
        let plastic = self.plastic(place, facing, mm);
        if is_side || inside < -1.2 * mm - self.pixel {
            return plastic;
        }
        let v = 0.5 - place.1 / (2. * tall);
        let is_front = place.2 > 0.;
        let u = from_fold.max(0.) / length;
        let paper = if is_front {
            self.front.at(u, v)
        } else {
            self.back.at(1. - u, v)
        };
        let part = self.past(inside);
        // The plastic stands a little over the paper, which is in its shade along the edge.
        let shade = 1. - 0.3 * (1. - (inside / (0.9 * mm)).clamp(0., 1.));
        // The weld of the film, around the paper.
        let weld = self.line(inside + 0.6 * mm, 0.45 * mm);
        let colour = std::array::from_fn(|channel| {
            let around = plastic.colour[channel] * (1. - 0.25 * weld) + 40. * weld;
            paper[channel] * shade * part + around * (1. - part)
        });
        Matter::of(
            colour,
            plastic.gloss + (1. - plastic.gloss) * part,
            ripple(place, facing, part),
        )
    }

    fn jewel(&self, place: Vec3, facing: Vec3) -> Matter {
        let shape = &self.case.shape;
        let mm = self.mm();
        let x = shape.width / 2.;
        let v = |margin: f32| 0.5 - place.1 / (1. - 2. * margin);
        let mut colour = self.case.plastic;
        if facing.2 > 0.7 {
            let from = place.0 + x - shape.hinge;
            let wide = shape.width - shape.hinge - shape.lip;
            let inside = (from.min(wide - from)).min(0.5 - shape.margin - place.1.abs());
            let paper = self.front.at(from / wide, v(shape.margin));
            // The ribs of the hinge, beside the booklet.
            let is_rib = from < -2.5 * mm && from > -(shape.hinge - 4. * mm);
            let rib = ((from / mm * 2.2).sin() * 0.5 + 0.5) * f32::from(u8::from(is_rib));
            let around = colour.map(|part| part + 16. * rib);
            let part = self.past(inside);
            colour = std::array::from_fn(|i| paper[i] * part + around[i] * (1. - part));
        } else if facing.2 < -0.7 {
            let inside = (x - 2. * mm - place.0.abs()).min(0.5 - 2. * mm - place.1.abs());
            let paper = self
                .back
                .at(0.5 - place.0 / (shape.width - 4. * mm), v(2. * mm));
            let part = self.past(inside);
            colour = std::array::from_fn(|i| paper[i] * part + colour[i] * (1. - part));
        } else if facing.0.abs() > 0.7 {
            // The paper of the back folds into a spine on each side, under the lid.
            let thick = shape.depth * 0.62;
            let across = place.2 + shape.depth * 0.14;
            let inside = (thick / 2. - across.abs()).min(0.5 - 2. * mm - place.1.abs());
            let u = 0.5 - across / thick * facing.0.signum();
            let part = self.past(inside);
            let paper = self.spine.at(u, v(2. * mm));
            colour = std::array::from_fn(|i| paper[i] * part + (colour[i] + 24.) * (1. - part));
        } else {
            let gap = self.line(place.2 - shape.depth * 0.2, 0.4 * mm);
            colour = colour.map(|part| (part + 26.) * (1. - 0.6 * gap));
        }
        Matter::of(colour, 1., facing)
    }

    fn cardboard(&self, place: Vec3, facing: Vec3) -> Matter {
        let shape = &self.case.shape;
        let mm = self.mm();
        let half = Vec3(shape.width / 2., 0.5, shape.depth / 2.);
        let (u, v) = (place.0 / shape.width, 0.5 - place.1);
        let on_top = shape.spine == Spine::Top;
        let mut colour = if facing.2 > 0.7 {
            self.front.at(0.5 + u, v)
        } else if facing.2 < -0.7 {
            self.back.at(0.5 - u, v)
        } else if facing.0 < -0.7 && !on_top {
            self.spine.at(0.5 + place.2 / shape.depth, v)
        } else if facing.1 > 0.7 && on_top {
            self.spine.at(0.5 - place.2 / shape.depth, 0.5 + u)
        } else {
            // A left without its spine has the colour of the left of the front, as `plastic`.
            let [top, bottom, right] = self.case.rims;
            match (facing.0, facing.1) {
                (x, _) if x > 0.7 => right,
                (x, _) if x < -0.7 => self.case.plastic,
                (_, y) if y > 0. => top,
                _ => bottom,
            }
        };
        // Both ends have folded seams. Only the right or top end opens,
        // following the direction of the cartridge in parts::slid.
        let (end, from_end) = match shape.spine {
            Spine::Left => (facing.1, place.0.abs() - half.0),
            Spine::Top => (facing.0, place.1.abs() - half.1),
        };
        if end.abs() > 0.7 {
            let (from_front, from_back) = (half.2 - place.2, half.2 + place.2);
            let tuck = self.line(from_front - 1.1 * mm, 0.35 * mm);
            let crease = self.line(from_back - 0.9 * mm, 0.6 * mm);
            let seams = self.line(from_end + 1.2 * mm, 0.3 * mm) * self.past(from_front - 1.4 * mm);
            let shade = (1. - 0.5 * tuck) * (1. - 0.22 * seams) * (1. + 0.08 * crease);
            colour = colour.map(|part| part * shade);
            if end > 0. && self.open > 0. {
                let (wide, tall, thick) = parts::inside_size(self.case);
                let across = match on_top {
                    false => wide / 2. - place.0.abs(),
                    true => tall / 2. - place.1.abs(),
                };
                let room = (across + 0.8 * mm).min(thick / 2. + 0.8 * mm - place.2.abs());
                let dark = 0.85 * self.past(room) * (self.open * 6.).min(1.);
                colour = colour.map(|part| part * (1. - dark));
            }
        }
        // How close it is to an edge, and closer still to a corner, where hands wore the print off.
        let mut gaps = [
            half.0 - place.0.abs(),
            half.1 - place.1.abs(),
            half.2 - place.2.abs(),
        ];
        gaps.sort_by(f32::total_cmp);
        let [_, edge, corner] = gaps;
        if edge < 2.5 * mm {
            let grain = noise(place * (1. / (0.7 * mm)));
            let reach = (0.15 + 0.7 * grain * grain) * mm + (2.5 * mm - corner).max(0.) * 0.35;
            let worn = 0.6 * self.past(reach - edge);
            colour = std::array::from_fn(|i| colour[i] * (1. - worn) + PULP[i] * worn);
        }
        // Printed paper, with no film over it: a faint sheen.
        Matter::of(colour, 0.2, ripple(place, facing, 0.3))
    }

    /// A millimetre, in heights of the case.
    fn mm(&self) -> f32 {
        // The edges of every plastic case are this many millimetres round.
        match self.case.shape.kind {
            Kind::Jewel => self.case.shape.edge / 0.5,
            Kind::Cardboard => self.case.shape.edge / 0.6,
            Kind::Keep => self.case.shape.edge / 1.1,
        }
    }

    /// The colour of a point of a piece put where `placed` says, as the light of the room falls on it.
    fn lit(&self, matter: &Matter, place: Vec3, placed: &Placed) -> [f32; 3] {
        let facing = self.turn.apply(placed.way(matter.facing));
        let place = self.turn.apply(placed.point(place));
        let to_eye = (Vec3(0., 0., DISTANCE) - place).unit();
        let toward = facing.dot(to_eye).max(0.);
        let bounced = facing * (2. * toward) - to_eye;
        // Any smooth surface is a mirror when seen from its side.
        let mirror = 0.065 + 0.6 * (1. - toward).powi(5);
        let shine = room(bounced) * mirror * matter.gloss * 255.;
        let light = AMBIENT + DIRECT * facing.dot(LIGHT).max(0.);
        let mut colour = matter.colour.map(|part| part * light + shine);
        if let Some((tracks, strength)) = matter.tracks {
            // Along the tracks, the light is spread by its colours, at an angle that turns with the
            // way from the light to the eye: the rainbow that runs around a disc as it turns.
            let along = self.turn.apply(placed.way(tracks));
            let between = (to_eye + LIGHT).unit().dot(along);
            // The strongest diffracted light lies in two narrow sectors. Away
            // from them the reflective metal and the room are still visible.
            let bright = (1. - between.abs()).powi(4) * strength * 155.;
            let rainbow = spectrum(between * 4.2 + 0.15);
            for (part, tint) in colour.iter_mut().zip(rainbow) {
                *part += tint * bright;
            }
        }
        colour
    }
}

/// The colours of light in order, from 0 to 1 and on around again, in BGR.
fn spectrum(at: f32) -> [f32; 3] {
    let wave = |shift: f32| 0.5 + 0.5 * ((at - shift) * TAU).cos();
    [wave(0.66), wave(0.33), wave(0.)]
}

/// A film is never quite flat, and what it mirrors wavers.
fn ripple(place: Vec3, facing: Vec3, by: f32) -> Vec3 {
    const SIZE: f32 = 0.012;
    let (x, y) = (place.0 + place.2, place.1);
    let across = (x * 9. + y * 14. + 0.7).sin() + 0.5 * (y * 31. - x * 17.).sin();
    let along = (y * 11. - x * 13. + 2.1).sin();
    facing + Vec3(across, along, 0.) * (SIZE * by)
}

/// A smooth noise between 0 and 1 that changes about once a unit, the same every time.
fn noise(at: Vec3) -> f32 {
    let hash = |x: i32, y: i32, z: i32| {
        let mut h = (x as u32).wrapping_mul(0x8da6_b343)
            ^ (y as u32).wrapping_mul(0xd816_3841)
            ^ (z as u32).wrapping_mul(0xcb1a_b31f);
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        (h ^ (h >> 12)) as f32 / u32::MAX as f32
    };
    let (fx, fy, fz) = (at.0.floor(), at.1.floor(), at.2.floor());
    let (x, y, z) = (fx as i32, fy as i32, fz as i32);
    let ease = |part: f32| part * part * (3. - 2. * part);
    let (dx, dy, dz) = (ease(at.0 - fx), ease(at.1 - fy), ease(at.2 - fz));
    let mix = |a: f32, b: f32, by: f32| a + (b - a) * by;
    let plane = |z: i32| {
        let top = mix(hash(x, y, z), hash(x + 1, y, z), dx);
        let bottom = mix(hash(x, y + 1, z), hash(x + 1, y + 1, z), dx);
        mix(top, bottom, dy)
    };
    mix(plane(z), plane(z + 1), dz)
}

/// How bright the room is this way: a large window up on the left, a thin lamp on the right, and a
/// ceiling that is lighter than the floor.
fn room(way: Vec3) -> f32 {
    let within = |at: f32, middle: f32, half: f32, soft: f32| {
        let part = ((half - (at - middle).abs()) / soft + 0.5).clamp(0., 1.);
        part * part * (3. - 2. * part)
    };
    // What is behind the case lights nothing that the eye sees.
    let ahead = (way.2 * 2. + 1.).clamp(0., 1.);
    let window = within(way.0, -0.52, 0.26, 0.16) * within(way.1, 0.36, 0.34, 0.2);
    // Leaning, so that its light crosses a side at an angle.
    let lamp = within(way.0 + way.1 * 0.45, 0.74, 0.06, 0.1);
    let ceiling = (way.1 * 0.5 + 0.5).clamp(0., 1.);
    (window * 3.4 + lamp * 3.2) * ahead + ceiling * 0.5
}

/// A piece as it stands on the picture: its points, and the triangles of them that face the eye.
fn surface(part: &Part, turn: &Turn, eye: &Eye) -> (Vec<Corner>, Vec<Triangle>) {
    let rings: Vec<Vec<Corner>> = (part.rings.iter())
        .map(|ring| {
            (ring.iter())
                .map(|&(place, facing)| Corner {
                    place,
                    facing,
                    at: eye.project(turn.apply(part.placed.point(place))),
                })
                .collect()
        })
        .collect();
    let mut triangles = Vec::new();
    let around = rings.first().map_or(0, Vec::len);
    for pair in rings.windows(2) {
        for index in 0..around {
            let next = (index + 1) % around;
            let (a, b) = (pair[0][index], pair[0][next]);
            let (c, d) = (pair[1][next], pair[1][index]);
            triangles.extend(Triangle::new([a, d, b]));
            triangles.extend(Triangle::new([b, d, c]));
        }
    }
    // The flat of the front and of the back, from its middle: triangles fanned out of one corner
    // would be long and thin, and a pixel along one could take a point far from it.
    for (ring, is_front) in rings
        .first()
        .zip(Some(true))
        .into_iter()
        .chain(rings.last().zip(Some(false)))
    {
        let sum = (ring.iter()).fold(Vec3(0., 0., 0.), |sum, corner| sum + corner.place);
        let place = sum * (1. / around.max(1) as f32);
        let facing = Vec3(0., 0., if is_front { 1. } else { -1. });
        let middle = Corner {
            place,
            facing,
            at: eye.project(turn.apply(part.placed.point(place))),
        };
        for index in 0..around {
            let (a, b) = (ring[index], ring[(index + 1) % around]);
            triangles.extend(match is_front {
                true => Triangle::new([middle, a, b]),
                false => Triangle::new([middle, b, a]),
            });
        }
    }
    (rings.into_iter().flatten().collect(), triangles)
}

/// A piece ready to be drawn.
struct Drawn<'a> {
    part: &'a Part<'a>,
    triangles: Vec<Triangle>,
    outline: Vec<Plane>,
    top: f32,
    bottom: f32,
    light: f32,
    foreground: bool,
}

/// The pixel selected belongs to the picture actually displayed, even while the
/// next one is being drawn. The clear hub is selectable but its empty hole isn't.
pub struct Hits {
    width: u32,
    pieces: Vec<Option<Look>>,
}

impl Hits {
    pub fn media_at(&self, u: f32, v: f32) -> bool {
        if !(0. ..1.).contains(&u) || !(0. ..1.).contains(&v) {
            return false;
        }
        let width = self.width as usize;
        let height = self.pieces.len() / width;
        let index = (v * height as f32) as usize * width + (u * width as f32) as usize;
        self.pieces
            .get(index)
            .copied()
            .flatten()
            .is_some_and(Look::is_media)
    }
}

pub struct Picture {
    pub pixels: Vec<u8>,
    pub hits: Hits,
}

struct Composition<'a> {
    parts: Vec<Part<'a>>,
    case_eye: Eye,
    media_eye: Eye,
    light: f32,
}

/// Keep a disc parallel to its tray until the case has passed behind the
/// entire volume it can sweep while turning, including on its return.
const UNSEATED: f32 = 0.23;
const CLEAR_OF_CASE: f32 = 0.48;

fn disc_tray(case: &Case) -> bool {
    case.shape.kind != Kind::Cardboard
        && matches!(case.inside, Inside::Disc { .. } | Inside::Umd { .. })
}

fn smooth(out: f32, start: f32, end: f32) -> f32 {
    let t = ((out - start) / (end - start)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// A reset can turn the case past edge-on with a disc still in flight.
/// Turn the whole assembly together while lifting so the tray cannot
/// move through the disc when the case starts travelling away from us.
fn tray_pose(case: &Case, mut pose: Pose, open: f32, out: f32) -> Pose {
    if out > 0. && disc_tray(case) {
        let yaw = Pose {
            yaw: pose.yaw + parts::media_yaw(case, open),
            ..pose
        }
        .wound()
        .yaw;
        let edge = TAU / 4.;
        pose.yaw += (yaw.clamp(-edge, edge) - yaw) * smooth(out, 0., UNSEATED);
    }
    pose
}

fn disc_clearance(parts: &[Part], turn: &Turn, mut release: Vec3) -> (Vec3, f32) {
    let Some(disc) = parts.iter().find(|p| p.look.is_media()) else {
        return (release, 0.95);
    };
    let normal = disc.placed.way(Vec3(0., 0., 1.));
    let mut case_top = f32::NEG_INFINITY;
    let mut disc_bottom = f32::INFINITY;
    let mut nearest = f32::NEG_INFINITY;
    let mut radius_squared = 0_f32;

    for part in parts {
        if part.look.is_media() {
            for &(point, _) in part.rings.iter().flatten() {
                radius_squared = radius_squared.max(point.dot(point));
                disc_bottom = disc_bottom.min(point.2);
            }
        } else {
            for &(point, _) in part.rings.iter().flatten() {
                let position = part.placed.point(point);
                case_top = case_top.max(normal.dot(position - disc.placed.shift));
                nearest = nearest.max(turn.apply(position).2);
            }
        }
    }
    // First clear the raised hinge and the far edge of the open lid along
    // the tray normal. Then reserve the disc's swept radius in camera space.
    release.2 = release.2.max(case_top - disc_bottom + 0.01);
    let farthest_centre = turn.apply(disc.placed.point(release)).2.min(0.);
    (
        release,
        (nearest - farthest_centre + radius_squared.sqrt() + 0.02).max(0.95),
    )
}

/// A short lift, then the case recedes into the shade. Only the foreground
/// follows the zoom so the box keeps its scale behind even a tiny Switch card.
fn compose(
    case: &Case,
    pose: Pose,
    open: f32,
    view: View,
    lens: Lens,
    inspection: Inspection,
) -> Composition<'_> {
    let out = inspection.out;
    let mut parts = parts::assemble(case, open);
    let (reach, tall) = parts::extent(&parts);
    let mut eye = Eye::new(reach, tall, pose.pitch, view, lens);
    if out <= 0. {
        return Composition {
            parts,
            case_eye: eye,
            media_eye: eye,
            light: 1.,
        };
    }
    let turn = Turn::new(pose);
    let inverse = pose.rotation().inverse();
    let camera = Placed::rotated(inverse, Vec3(0., 0., 0.));
    let release = parts::release(case);
    let (release, lift, centre, retreat) = if disc_tray(case) {
        let lift = smooth(out, 0., UNSEATED);
        let back = smooth(out, UNSEATED, CLEAR_OF_CASE);
        let centre = smooth(out, CLEAR_OF_CASE, 0.92);
        let (release, distance) = disc_clearance(&parts, &turn, release);
        // No sideways movement while the disc is still over the spindle.
        (
            release,
            lift,
            centre,
            Vec3(-0.06 * centre, -0.22 * centre, -distance * back),
        )
    } else {
        (
            release,
            smooth(out, 0., 0.35),
            smooth(out, 0.32, 0.86),
            Vec3(-0.06, -0.22, -0.95) * smooth(out, 0.24, 0.84),
        )
    };
    let retreat = camera.way(retreat);
    let zoom = smooth(out, 0.51, 1.);
    let away = smooth(out, 0.24, 0.84);
    let case_eye = Eye::new(
        reach,
        tall,
        pose.pitch,
        view,
        Lens {
            zoom: lens.zoom + (1. - lens.zoom) * away,
            across: lens.across * (1. - away),
            down: lens.down * (1. - away),
        },
    );
    let (w, h, _) = parts::inside_size(case);
    let mut focal = DISTANCE * view.width.min(view.height) as f32 / w.max(h);
    let start = Rotation::around_y(euclid::Angle::radians(parts::media_yaw(case, open)));
    let mut goal = inspection.rotation.then(&inverse).normalize();
    // q and -q are the same rotation. Keep the shortest arc well-defined
    // even after dragging all the way around to negative identity.
    if start.r * goal.r + start.j * goal.j < 0. {
        goal = Rotation::quaternion(-goal.i, -goal.j, -goal.k, -goal.r);
    }
    let rotation = start.slerp(&goal, centre);
    for part in &mut parts {
        if !part.look.is_media() {
            part.placed.shift = part.placed.shift + retreat;
            continue;
        }
        let released = part.placed.shift + part.placed.way(release) * lift;
        let shift = released * (1. - centre);
        part.placed = Placed::rotated(rotation, shift);
        if zoom > 0. {
            // Fit the projected outline in both dimensions. Limit magnification
            // edge-on so turning a thin card doesn't turn into an unintended zoom.
            for &(point, _) in part.rings.iter().flatten() {
                let Vec3(x, y, z) = turn.apply(part.placed.point(point));
                let scale = (DISTANCE - z) * 0.45;
                focal = focal
                    .min(scale * view.width as f32 / x.abs())
                    .min(scale * view.height as f32 / y.abs());
            }
        }
    }
    // Every moulding, including the recessed board, uses one projection.
    eye.focal += (focal * lens.zoom - eye.focal) * zoom;
    Composition {
        parts,
        case_eye,
        media_eye: eye,
        light: 1. - 0.67 * away,
    }
}

#[cfg(test)]
fn draw(case: &Case, pose: Pose, open: f32, view: View, lens: Lens) -> Vec<u8> {
    frame(case, pose, open, view, lens, Inspection::default()).pixels
}

/// BGRA and the visible piece at each pixel, produced in the same pass.
pub fn frame(
    case: &Case,
    pose: Pose,
    open: f32,
    view: View,
    lens: Lens,
    inspection: Inspection,
) -> Picture {
    let pose = tray_pose(case, pose, open, inspection.out);
    let Composition {
        parts,
        case_eye,
        media_eye,
        light,
    } = compose(case, pose, open, view, lens, inspection);
    let scene = Scene::new(case, pose, open, &case_eye, &media_eye, &parts);
    let mut drawn: Vec<_> = (parts.iter())
        .map(|part| {
            let media = part.look.is_media();
            let eye = if media { &media_eye } else { &case_eye };
            let (corners, triangles) = surface(part, &scene.turn, eye);
            Drawn {
                part,
                light: if media { 1. } else { light },
                foreground: media && inspection.out == 1.,
                top: triangles
                    .iter()
                    .map(|t| t.top)
                    .fold(f32::INFINITY, f32::min),
                bottom: triangles
                    .iter()
                    .map(|t| t.bottom)
                    .fold(f32::NEG_INFINITY, f32::max),
                triangles,
                outline: outline(&corners),
            }
        })
        .collect();
    // In the hand the two projections are independent. The case can only
    // show through the hole, clear hub and softened edge, even when tilted.
    if inspection.out == 1. {
        drawn.sort_by_key(|piece| !piece.foreground);
    }
    let stride = view.width as usize * 4;
    let mut picture = vec![0; stride * view.height as usize];
    let threads = thread::available_parallelism().map_or(1, |count| count.get().min(MAX_THREADS));
    let (scene, drawn) = (&scene, &drawn);
    // Each thread takes rows from all over the picture, since those at its top and bottom are empty.
    let mut hits = Hits {
        width: view.width,
        pieces: vec![None; picture.len() / 4],
    };
    let mut shares: Vec<Vec<_>> = (0..threads).map(|_| Vec::new()).collect();
    let rows = picture
        .chunks_exact_mut(stride)
        .zip(hits.pieces.chunks_exact_mut(view.width as usize));
    for (y, row) in rows.enumerate() {
        shares[y % threads].push((y as u32, row));
    }
    thread::scope(|scope| {
        for share in shares {
            scope.spawn(move || {
                let mut found = vec![vec![(0., 0); view.width as usize]; drawn.len()];
                for (y, (row, hits)) in share {
                    draw_row(scene, drawn, y as f32 + 0.5, &mut found, row, hits);
                }
            });
        }
    });
    Picture {
        pixels: picture,
        hits,
    }
}

/// What of a piece a pixel shows, before it is put over or under the others.
#[derive(Clone, Copy)]
struct Layer {
    near: f32,
    covered: f32,
    part: usize,
    place: Vec3,
    facing: Vec3,
}

fn draw_row(
    scene: &Scene,
    drawn: &[Drawn],
    y: f32,
    found: &mut [Vec<(f32, u16)>],
    row: &mut [u8],
    hits: &mut [Option<Look>],
) {
    let wide = row.len() as f32 / 4.;
    // Most rows miss the small mouldings entirely. Only their own rows pay for them.
    let mut active = Vec::with_capacity(drawn.len());
    for (index, (piece, found)) in drawn.iter().zip(found.iter_mut()).enumerate() {
        if !(piece.top..=piece.bottom).contains(&y) {
            continue;
        }
        found.fill((-REACH, u16::MAX));
        for (index, triangle) in piece.triangles.iter().enumerate() {
            if (triangle.top..=triangle.bottom).contains(&y) {
                triangle.claim(index as u16, y, found);
            }
        }
        // Intersect the half-planes once per row. Only the softened boundary
        // needs the exact distance to every edge.
        let (mut left, mut right) = (0_f32, wide);
        let (mut start, mut end) = (0_f32, wide);
        for &[a, b, c] in &piece.outline {
            let offset = 0.5 - b * y - c;
            if a > 0. {
                left = left.max(offset / a);
                start = start.max((offset - 1.) / a);
            } else if a < 0. {
                right = right.min(offset / a);
                end = end.min((offset - 1.) / a);
            } else if offset > 0. {
                right = -1.;
            }
        }
        if end >= start {
            active.push((
                index,
                piece,
                left..=right,
                start as usize..end.ceil() as usize,
            ));
        }
    }
    if active.is_empty() {
        return;
    }
    // A narrow rail or contact only needs a few columns. Cull in small
    // runs, preserving depth order and the half pixel of antialiasing.
    const RUN: usize = 32;
    let mut nearby = Vec::with_capacity(active.len());
    let mut layers = Vec::<Layer>::with_capacity(active.len());
    'pixel: for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x_at = x as f32 + 0.5;
        layers.clear();
        if x % RUN == 0 {
            nearby.clear();
            for (index, piece, full, span) in &active {
                if span.start < x + RUN && span.end > x {
                    nearby.push((*index, *piece, full));
                }
            }
        }
        for &(index, piece, full) in &nearby {
            if !piece.foreground
                && layers.first().is_some_and(|layer| {
                    let front = &drawn[layer.part];
                    front.foreground && front.part.look != Look::Disc && layer.covered == 1.
                })
            {
                break;
            }
            let Some(triangle) = piece.triangles.get(usize::from(found[index][x].1)) else {
                continue;
            };
            let covered = if full.contains(&x_at) {
                1.
            } else {
                let inside = piece
                    .outline
                    .iter()
                    .map(|line| on(line, x_at, y))
                    .fold(1., f32::min);
                (inside + 0.5).clamp(0., 1.)
            };
            if covered <= 0. {
                continue;
            }
            let (place, facing) = triangle.look(x_at, y);
            let near = if piece.foreground {
                // Skip both sorting and sampling the hidden pieces on the
                // opaque part of a label, which can fill most of the frame.
                if covered == 1. && piece.part.look == Look::Disc {
                    let matter = scene.shade(piece.part.look, place, facing);
                    if matter.solid == 1. {
                        let lit = scene.lit(&matter, place, &piece.part.placed);
                        let [b, g, r] = lit.map(|value| value.round() as u8);
                        *pixel = [b, g, r, 255];
                        hits[x] = Some(piece.part.look);
                        continue 'pixel;
                    }
                }
                // Media always covers the recessed case, but the rails must
                // still occlude contacts when the card turns edge-on.
                2. * DISTANCE + scene.turn.apply(piece.part.placed.point(place)).2
            } else {
                scene.turn.apply(piece.part.placed.point(place)).2
            };
            let layer = Layer {
                near,
                covered,
                part: index,
                place,
                facing,
            };
            // Nearest first.
            let at = layers.partition_point(|before| before.near >= near);
            layers.insert(at, layer);
        }
        let (mut colour, mut taken) = ([0.; 3], 0.);
        for layer in &layers {
            let part = drawn[layer.part].part;
            let matter = scene.shade(part.look, layer.place, layer.facing);
            let lit = scene.lit(&matter, layer.place, &part.placed);
            let light = drawn[layer.part].light;
            let share = (1. - taken) * matter.solid * layer.covered;
            if hits[x].is_none() && share > 0.1 {
                hits[x] = Some(part.look);
            }
            for (total, part) in colour.iter_mut().zip(lit) {
                *total += part.clamp(0., 255.) * light * share;
            }
            taken += share;
            if taken > 0.998 {
                break;
            }
        }
        if taken <= 0. {
            continue;
        }
        let [b, g, r] = colour.map(|part| (part / taken).round() as u8);
        *pixel = [b, g, r, (taken * 255.).round() as u8];
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{case::Shape, texture::Texture},
        *,
    };

    const FRONT: [u8; 4] = [200, 0, 0, 255];
    const BACK: [u8; 4] = [0, 200, 0, 255];
    const SPINE: [u8; 4] = [0, 0, 200, 255];
    const VIEW: View = View {
        width: 120,
        height: 120,
    };

    fn plain(colour: [u8; 4]) -> Texture {
        Texture::from_pixels(1, 1, vec![colour])
    }

    fn case(kind: Kind) -> Case {
        let is_boxed = kind == Kind::Cardboard;
        let round = |by: f32| if is_boxed { 0.003 } else { by };
        Case {
            model: Default::default(),
            system: String::new(),
            shape: Shape {
                kind,
                width: 0.7,
                height: 1.,
                depth: 0.1,
                margin: 0.02,
                lip: 0.02,
                corner: round(0.02),
                heel: round(0.01),
                edge: round(0.006),
                fold: round(0.012),
                hinge: 0.1,
                spine: Spine::Left,
            },
            plastic: [0.; 3],
            clear: 0.,
            front: plain(FRONT),
            spine: plain(SPINE),
            back: plain(BACK),
            rims: [[0.; 3]; 3],
            paper: [0.; 3],
            inside: Inside::Disc {
                diameter: 0.6,
                black: false,
            },
            label: None,
            label_back: None,
            inside_plastic: [0.; 3],
        }
    }

    fn at(degrees: f32, pitch: f32) -> Pose {
        Pose {
            yaw: degrees.to_radians(),
            pitch,
        }
    }

    fn pixel(picture: &[u8], x: u32, y: u32) -> [u8; 4] {
        let start = ((y * VIEW.width + x) * 4) as usize;
        std::array::from_fn(|channel| picture[start + channel])
    }

    /// Which colour leads, leaving out how lit it is and what it mirrors.
    fn side(pixel: [u8; 4]) -> Option<usize> {
        (0..3).find(|&channel| {
            (0..3).all(|other| other == channel || pixel[channel] > pixel[other].saturating_add(40))
        })
    }

    #[test]
    fn shows_the_side_that_faces_the_eye() {
        for kind in [Kind::Keep, Kind::Jewel, Kind::Cardboard] {
            let case = case(kind);
            for (degrees, expected) in [(0., 0), (180., 1), (90., 2), (360., 0)] {
                let picture = draw(&case, at(degrees, 0.), 0., VIEW, Lens::default());
                let middle = pixel(&picture, 60, 60);
                assert_eq!(side(middle), Some(expected), "{kind:?} {degrees}");
                assert_eq!(middle[3], 255);
                assert_eq!(pixel(&picture, 2, 2), [0; 4], "{kind:?} {degrees}");
            }
        }
    }

    #[test]
    fn has_the_spine_on_the_left_of_the_front() {
        let picture = draw(&case(Kind::Keep), at(35., 0.), 0., VIEW, Lens::default());
        let row: Vec<_> = (0..VIEW.width)
            .filter_map(|x| side(pixel(&picture, x, 60)))
            .collect();
        assert_eq!(row.first(), Some(&2));
        assert_eq!(row.last(), Some(&0));
    }

    /// No hole between two of its triangles, where the page would show through.
    #[test]
    fn is_whole() {
        for degrees in (0..360).step_by(15) {
            let picture = draw(
                &case(Kind::Keep),
                at(degrees as f32, 0.2),
                0.,
                VIEW,
                Lens::default(),
            );
            for y in 0..VIEW.height {
                let row: Vec<_> = (0..VIEW.width).map(|x| pixel(&picture, x, y)[3]).collect();
                let first = row.iter().position(|alpha| *alpha > 0);
                let last = row.iter().rposition(|alpha| *alpha > 0);
                if let (Some(first), Some(last)) = (first, last)
                    && last > first + 4
                {
                    // Along the top and the bottom, a whole row may be the soft edge.
                    let inner = &row[first + 2..last - 1];
                    let solid = inner.iter().filter(|alpha| **alpha > 0).count();
                    assert_eq!(solid, inner.len(), "{degrees} {y}");
                }
            }
            assert_eq!(pixel(&picture, 60, 60)[3], 255);
        }
    }

    #[test]
    fn prints_a_side_the_right_way_around() {
        let mut case = case(Kind::Cardboard);
        // Blue on the left of the front, green on the right; dark under both.
        case.front = Texture::from_pixels(2, 2, vec![FRONT, BACK, [0; 4], [0; 4]]);
        let picture = draw(&case, Pose::default(), 0., VIEW, Lens::default());
        assert_eq!(side(pixel(&picture, 40, 25)), Some(0));
        assert_eq!(side(pixel(&picture, 80, 25)), Some(1));
        assert_eq!(side(pixel(&picture, 40, 100)), None);
    }

    #[test]
    fn has_plastic_around_the_paper() {
        let picture = draw(
            &case(Kind::Keep),
            Pose::default(),
            0.,
            VIEW,
            Lens::default(),
        );
        let column: Vec<_> = (0..VIEW.height)
            .map(|y| pixel(&picture, 60, y))
            .filter(|pixel| pixel[3] == 255)
            .collect();
        assert_eq!(side(column[0]), None);
        assert_eq!(side(column[column.len() / 2]), Some(0));
    }

    #[test]
    fn stays_within_the_picture_however_it_is_turned() {
        let mut case = case(Kind::Cardboard);
        case.shape.width = 1.4;
        for step in 0..24 {
            let picture = draw(
                &case,
                at(step as f32 * 15., MAX_PITCH),
                0.,
                VIEW,
                Lens::default(),
            );
            for at in 0..120 {
                for (x, y) in [(at, 0), (at, 119), (0, at), (119, at)] {
                    assert_eq!(pixel(&picture, x, y)[3], 0, "{step}");
                }
            }
        }
    }

    #[test]
    fn comes_closer_to_where_it_is_told() {
        let lens = Lens {
            zoom: 4.,
            across: 1.,
            down: 0.,
        };
        // Past the edges of the picture on every side but the left, where the case ends.
        let picture = draw(&case(Kind::Keep), Pose::default(), 0., VIEW, lens);
        assert_eq!(side(pixel(&picture, 119, 60)), Some(0));
        assert_eq!(pixel(&picture, 119, 0)[3], 255);
        let far = Lens { across: 3., ..lens };
        let picture = draw(&case(Kind::Keep), Pose::default(), 0., VIEW, far);
        assert!(picture.iter().all(|part| *part == 0));
    }

    /// Seen from above, a box lying down shows its spine on its top, and its left is plain.
    #[test]
    fn prints_a_spine_on_the_top_of_a_box_lying_down() {
        let mut case = case(Kind::Cardboard);
        case.shape.width = 1.4;
        case.shape.depth = 0.24;
        case.shape.spine = Spine::Top;
        case.rims = [[90.; 3]; 3];
        let picture = draw(&case, at(0., MAX_PITCH), 0., VIEW, Lens::default());
        let column: Vec<_> = (0..VIEW.height)
            .map(|y| pixel(&picture, 60, y))
            .filter(|pixel| pixel[3] == 255)
            .collect();
        // The top is above the front on the picture.
        assert_eq!(side(column[column.len() / 6]), Some(2));
        let picture = draw(&case, at(90., 0.), 0., VIEW, Lens::default());
        assert_eq!(side(pixel(&picture, 60, 60)), None);
    }

    /// The print wears off along the edges of a box, and not in the middle of its sides.
    #[test]
    fn wears_the_edges_of_cardboard() {
        let mut case = case(Kind::Cardboard);
        case.front = plain([0, 0, 0, 255]);
        // A millimetre of a few pixels, as in the window.
        case.shape.edge = 0.03;
        let picture = draw(&case, Pose::default(), 0., VIEW, Lens::default());
        let row: Vec<_> = (0..VIEW.width)
            .map(|x| pixel(&picture, x, 60))
            .filter(|pixel| pixel[3] == 255)
            .collect();
        let middle = row[row.len() / 2];
        let edge = row[0].max(row[row.len() - 1]);
        assert!(edge[1] > middle[1] + 10, "{edge:?} {middle:?}");
    }

    #[test]
    fn noise_stays_between_zero_and_one() {
        for step in 0..500 {
            let at = step as f32 * 0.37;
            let value = noise(Vec3(at, -at * 0.5, at * 1.3));
            assert!((0. ..=1.).contains(&value));
        }
        assert_eq!(noise(Vec3(1.5, 2.5, 3.5)), noise(Vec3(1.5, 2.5, 3.5)));
    }

    #[test]
    fn the_first_motion_keeps_the_closed_case_and_its_art() {
        for system in ["PS1", "PS4", "NS", "MD", "XONE", "SNES"] {
            let game = sample(system);
            for yaw in [0., 38., 90., -75., 160.] {
                let pose = at(yaw, 0.2);
                let draw_at = |open| {
                    frame(
                        &game,
                        pose,
                        open,
                        VIEW,
                        Lens::default(),
                        Inspection::default(),
                    )
                };
                let closed = draw_at(0.);
                assert!(
                    !closed
                        .hits
                        .pieces
                        .iter()
                        .flatten()
                        .any(|look| look.is_media()),
                    "{system} {yaw}"
                );
                let first = draw_at(0.000001);
                let change: u64 = closed
                    .pixels
                    .iter()
                    .zip(&first.pixels)
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum();
                assert!(
                    change < closed.pixels.len() as u64 / 10,
                    "{system} {yaw} {change}"
                );
            }
        }
    }

    #[test]
    fn no_daylight_between_covers_throughout_the_turn() {
        for kind in [Kind::Keep, Kind::Jewel] {
            let case = case(kind);
            for step in 0..=100 {
                let open = step as f32 / 100.;
                for pose in [at(0., 0.), at(32., 0.21), at(-48., -0.17), at(166., 0.13)] {
                    let picture = draw(&case, pose, open, VIEW, Lens::default());
                    // Each row crossing both full-height hinges must stay connected.
                    // A clear CD lid transmits light but never leaves a hole.
                    for y in [51, 60, 69] {
                        let row: Vec<_> =
                            (0..VIEW.width).map(|x| pixel(&picture, x, y)[3]).collect();
                        let first = row.iter().position(|&a| a > 0).unwrap();
                        let last = row.iter().rposition(|&a| a > 0).unwrap();
                        assert!(
                            !row[first..=last].contains(&0),
                            "{kind:?} {step} {pose:?} {y} {row:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn reads_the_whole_spine_once_from_back_to_front() {
        let mut case = case(Kind::Keep);
        case.spine = Texture::from_pixels(128, 1, (0..128).map(|u| [u * 2, 0, 0, 255]).collect());
        let z = case.shape.depth / 2.;
        for open in [0., 0.01, 0.4, 0.7, 1.] {
            let pieces = parts::assemble(&case, open);
            let strip = pieces.iter().find(|p| p.look == Look::Spine).unwrap();
            let pose = Pose {
                yaw: {
                    let axis = strip.placed.way(Vec3(1., 0., 0.));
                    axis.2.atan2(axis.0)
                },
                pitch: 0.,
            };
            let eye = Eye::new(
                0.5,
                0.5,
                0.,
                View {
                    width: 1800,
                    height: 1800,
                },
                Lens::default(),
            );
            let scene = Scene::new(&case, pose, open, &eye, &eye, &pieces);
            for u in 0..=100 {
                let place = Vec3(z * (u as f32 / 50. - 1.), 0., 0.);
                let ink = scene.shade(Look::Spine, place, Vec3(0., 0., 1.)).colour[0];
                assert!((ink - 2.54 * u as f32).abs() < 2., "{open} {u} {ink}");
            }
        }
    }

    fn sample(system: &str) -> Case {
        let (shape, inside) = super::super::case::sample(system);
        Case {
            system: system.into(),
            shape,
            inside,
            ..case(shape.kind)
        }
    }

    #[test]
    fn discs_clear_the_tray_before_turning_even_edge_on() {
        for system in ["PS1", "DC", "PS2", "PS4", "GC", "PSP", "XONE"] {
            let game = sample(system);
            for (yaw, pitch) in [
                (77., 0.18),
                (-76., 0.18),
                (90., 0.),
                (-90., 0.),
                (36., -1.1),
                (125., 0.7),
            ] {
                // Check both directions, including putting back a disc that was flipped.
                for step in 0..=40 {
                    let out = 1. - (step as f32 / 20. - 1.).abs();
                    let rotation = if step <= 20 {
                        Rotation::identity()
                    } else {
                        at(172., 0.6).rotation()
                    };
                    let pose = tray_pose(&game, at(yaw, pitch), 1., out);
                    let turn = Turn::new(pose);
                    let scene = compose(
                        &game,
                        pose,
                        1.,
                        VIEW,
                        Lens::default(),
                        Inspection { out, rotation },
                    );
                    let disc = scene
                        .parts
                        .iter()
                        .find(|part| part.look.is_media())
                        .unwrap();
                    let normal = disc.placed.way(Vec3(0., 0., 1.));
                    if out <= CLEAR_OF_CASE {
                        let tray = at(parts::media_yaw(&game, 1.).to_degrees(), 0.);
                        assert!(normal.dot(Turn::new(tray).apply(Vec3(0., 0., 1.))) > 0.9999);
                    }
                    if out < UNSEATED {
                        continue;
                    }
                    // Once lifted, first the tray plane, then the camera depth
                    // separates every point of the disc from the entire case.
                    let depth = |point: Vec3| {
                        if out < CLEAR_OF_CASE {
                            normal.dot(point)
                        } else {
                            turn.apply(point).2
                        }
                    };
                    let mut front = f32::NEG_INFINITY;
                    let mut back = f32::INFINITY;
                    for part in &scene.parts {
                        for &(point, _) in part.rings.iter().flatten() {
                            let z = depth(part.placed.point(point));
                            if part.look.is_media() {
                                back = back.min(z);
                            } else {
                                front = front.max(z);
                            }
                        }
                    }
                    assert!(
                        back > front,
                        "{system} {yaw} {pitch} {out} gap {}",
                        back - front
                    );
                }
            }
        }
    }

    #[test]
    fn picks_only_visible_media_in_the_displayed_frame() {
        let game = sample("PS4");
        let picture = |pose, open, out| {
            frame(
                &game,
                pose,
                open,
                VIEW,
                Lens::default(),
                Inspection {
                    out,
                    ..Inspection::default()
                },
            )
        };
        let closed = picture(Pose::default(), 0., 0.);
        assert!(!closed.hits.media_at(0.75, 0.5));
        let open = picture(Pose::default(), 1., 0.);
        assert!(open.hits.media_at(0.76, 0.38));
        assert!(!open.hits.media_at(0.24, 0.38));
        let behind = picture(at(180., 0.), 1., 0.);
        assert!(!behind.hits.pieces.contains(&Some(Look::Disc)));
        let held = picture(at(37., -0.3), 1., 1.);
        for (u, v) in [(-0.01, 0.3), (0.5, 0.5), (1., 0.5), (0., 0.)] {
            assert!(!held.hits.media_at(u, v));
        }
        assert!(held.hits.media_at(0.75, 0.5));
        // The box is still visible through the empty hole.
        assert!(held.hits.pieces[60 * 120 + 60].is_some());
        assert!(held.hits.pieces.contains(&Some(Look::Lid)));
    }

    #[test]
    fn only_the_flap_in_the_direction_of_travel_opens() {
        for system in ["SNES", "NES", "N64", "GB"] {
            let mut game = sample(system);
            game.plastic = [120.; 3];
            game.rims = [game.plastic; 3];
            let exit = parts::slid(&game, 1.).unit();
            let eye = Eye::new(1., 0.5, 0., VIEW, Lens::default());
            let shade = |open, facing: Vec3| {
                let parts = parts::assemble(&game, open);
                let scene = Scene::new(&game, Pose::default(), open, &eye, &eye, &parts);
                let centre = Vec3(facing.0 * game.shape.width / 2., facing.1 / 2., 0.);
                scene.shade(Look::Sleeve, centre, facing).colour[0]
            };
            let opposite = exit * -1.;
            for open in [0.1, 0.5, 1.] {
                assert_eq!(shade(open, opposite), shade(0., opposite), "{system}");
                assert!(shade(open, exit) < shade(0., exit), "{system}");
            }
        }
    }

    #[test]
    fn cardboard_only_releases_the_exposed_end() {
        for system in ["NES", "SNES", "N64", "GB"] {
            let game = sample(system);
            let shot = frame(
                &game,
                Pose::default(),
                1.,
                VIEW,
                Lens::default(),
                Inspection::default(),
            );
            let layout = compose(
                &game,
                Pose::default(),
                1.,
                VIEW,
                Lens::default(),
                Inspection::default(),
            );
            let offset = parts::slid(&game, 1.);
            let hit = |along| {
                let (x, y, _) = layout.media_eye.project(offset * along);
                shot.hits
                    .media_at(x / VIEW.width as f32, y / VIEW.height as f32)
            };
            assert!(hit(0.5), "{system}");
            assert!(!hit(0.1), "{system}");
        }
    }

    #[test]
    fn centres_and_fits_the_held_piece_in_landscape_and_portrait() {
        for system in [
            "PS4", "PS2", "PS1", "NS", "NS2", "MD", "N64", "SNES", "PSP", "GC", "DS", "3DS",
            "PSVITA", "GB", "GBC", "GBA", "NES", "XONE", "XSX", "XBOX", "X360", "PS3", "PS5",
            "WII", "WIIU", "DC", "SAT", "PC",
        ] {
            let game = sample(system);
            let pose = at(43., -0.35);
            for view in [
                View {
                    width: 900,
                    height: 500,
                },
                View {
                    width: 450,
                    height: 800,
                },
            ] {
                for tilt in [0., 0.8, 1.57, 2.7, 3.5] {
                    let rotation = at(tilt * 60., tilt)
                        .rotation()
                        .then(&Rotation::around_z(euclid::Angle::radians(tilt)));
                    let layout = compose(
                        &game,
                        pose,
                        1.,
                        view,
                        Lens::default(),
                        Inspection { out: 1., rotation },
                    );
                    let part = layout
                        .parts
                        .iter()
                        .find(|part| part.look.is_media())
                        .unwrap();
                    let project = |p| {
                        layout
                            .media_eye
                            .project(Turn::new(pose).apply(part.placed.point(p)))
                    };
                    let (x, y, _) = project(Vec3(0., 0., 0.));
                    assert!(
                        (x - view.width as f32 / 2.).abs() < 0.01
                            && (y - view.height as f32 / 2.).abs() < 0.01
                    );
                    let media = layout.parts.iter().filter(|p| p.look.is_media());
                    for piece in media {
                        assert_eq!(piece.placed, part.placed, "{system}");
                        for &(point, _) in piece.rings.iter().flatten() {
                            let (x, y, _) = project(point);
                            assert!(
                                (1. ..view.width as f32 - 1.).contains(&x)
                                    && (1. ..view.height as f32 - 1.).contains(&y),
                                "{system} {x} {y}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn disc_and_hub_share_the_tray_axis_throughout_opening() {
        for system in [
            "GC", "PS2", "PS1", "PS3", "PS4", "PS5", "XONE", "XBOX", "X360", "XSX", "SAT", "DC",
            "WII", "WIIU", "PC",
        ] {
            let game = sample(system);
            let mm = game.shape.edge
                / if game.shape.kind == Kind::Jewel {
                    0.5
                } else {
                    1.1
                };
            let (x, y) = parts::seat(&game);
            if game.shape.kind == Kind::Keep {
                assert_eq!(x, 0., "{system}");
            }
            if system == "GC" {
                assert!((y / mm + 17.).abs() < 0.01);
                let (diameter, _, depth) = parts::inside_size(&game);
                assert!((diameter / mm - 80.).abs() < 0.01 && (depth / mm - 1.2).abs() < 0.01);
            }
            for opening in [0.01, 0.25, 0.5, 0.75, 1.] {
                let pieces = parts::assemble(&game, opening);
                let disc = pieces.iter().find(|p| p.look == Look::Disc).unwrap();
                let axis = disc.placed.way(Vec3(0., 0., 1.));
                let panel = if system == "XONE" {
                    Look::Lid
                } else {
                    Look::Base
                };
                let tray = pieces.iter().find(|p| p.look == panel).unwrap();
                let offset = disc.placed.shift - tray.placed.point(Vec3(x, y, 0.));
                let lateral = offset - axis * offset.dot(axis);
                assert!(lateral.dot(lateral) < 1e-10, "{system} {opening}");
                for tooth in pieces.iter().filter(|p| p.look == Look::Tooth) {
                    assert_eq!(tooth.placed, tray.placed);
                    for &(point, _) in tooth.rings.iter().flatten() {
                        let radius = (point.0 - x).hypot(point.1 - y) / mm;
                        assert!(radius < 7.51, "{system} {radius}");
                    }
                }
            }
        }
    }

    #[test]
    fn keep_cases_have_enough_space_between_the_panels_for_the_entire_shell() {
        for system in ["MD", "PSVITA", "DS", "3DS", "NS", "NS2", "PSP"] {
            let case = sample(system);
            let pieces = parts::assemble(&case, 1.);
            let base = pieces.iter().find(|part| part.look == Look::Base).unwrap();
            let floor = parts::tray(&case.shape);
            for piece in pieces.iter().filter(|p| p.look.is_media()) {
                for &(point, _) in piece.rings.iter().flatten() {
                    let Vec3(x, y, z) = piece.placed.point(point) - base.placed.shift;
                    assert!(
                        z > floor
                            && z < -floor
                            && x.abs() < case.shape.width / 2. - case.shape.lip
                            && y.abs() < 0.48,
                        "{system} {x} {y} {z}"
                    );
                }
            }
        }
    }

    #[test]
    fn connector_boards_are_recessed_visible_and_pickable() {
        for system in [
            "NES", "SNES", "MD", "GB", "GBC", "GBA", "N64", "NS", "NS2", "DS", "3DS", "PSVITA",
        ] {
            let game = sample(system);
            let portable = matches!(system, "NS" | "NS2" | "DS" | "3DS" | "PSVITA");
            let rotation = if portable {
                at(180., 0.)
            } else {
                at(0., -1.23)
            };
            let shot = |rotation: Pose| {
                frame(
                    &game,
                    at(15., 0.11),
                    1.,
                    VIEW,
                    Lens::default(),
                    Inspection {
                        out: 1.,
                        rotation: rotation.rotation(),
                    },
                )
            };
            let front = shot(at(0., 0.));
            assert!(!front.hits.pieces.contains(&Some(Look::Board)), "{system}");
            let tilted = shot(rotation);
            let board = tilted
                .hits
                .pieces
                .iter()
                .position(|p| *p == Some(Look::Board))
                .unwrap_or_else(|| panic!("{system}"));
            let x = (board % VIEW.width as usize) as f32;
            let y = (board / VIEW.width as usize) as f32;
            assert!(
                tilted.hits.media_at(
                    (x + 0.5) / VIEW.width as f32,
                    (y + 0.5) / VIEW.height as f32
                ),
                "{system}"
            );
        }
    }

    #[test]
    fn vita_notch_and_3ds_tab_are_part_of_the_silhouette() {
        let held = |system| {
            frame(
                &sample(system),
                at(0., 0.),
                1.,
                VIEW,
                Lens::default(),
                Inspection {
                    out: 1.,
                    rotation: Rotation::identity(),
                },
            )
        };
        let vita = held("PSVITA");
        let across = |y| {
            (0..VIEW.width)
                .filter(|x| vita.hits.media_at(*x as f32 / VIEW.width as f32, y))
                .count()
        };
        assert!(across(0.575) < across(0.46));
        assert!(across(0.94) < across(0.78));
        let three = held("3DS");
        assert!(three.hits.media_at(0.93, 0.12));
        assert!(!three.hits.media_at(0.93, 0.43));
    }

    #[test]
    fn turns_a_card_over_without_reversing_its_print() {
        let mut game = sample("NS");
        game.label = Some(plain(FRONT));
        game.label_back = Some(Texture::from_pixels(2, 2, vec![BACK, SPINE, BACK, SPINE]));
        let shot = |angle| {
            frame(
                &game,
                at(28., 0.2),
                1.,
                VIEW,
                Lens::default(),
                Inspection {
                    out: 1.,
                    rotation: at(angle, 0.).rotation(),
                },
            )
        };
        let front = shot(0.);
        assert!(front.hits.media_at(0.5, 0.5));
        assert_eq!(side(pixel(&front.pixels, 60, 60)), Some(0));
        let back = shot(180.);
        // Read the unbroken plastic above the Switch connector windows.
        assert_eq!(side(pixel(&back.pixels, 42, 39)), Some(1));
        assert_eq!(side(pixel(&back.pixels, 78, 39)), Some(2));
    }

    #[test]
    fn opens_to_show_its_inside() {
        for kind in [Kind::Keep, Kind::Jewel] {
            let mut case = case(kind);
            case.plastic = [0., 0., 160.];
            case.paper = [0., 0., 160.];
            let picture = draw(&case, Pose::default(), 1., VIEW, Lens::default());
            let row: Vec<_> = (0..VIEW.width)
                .map(|x| pixel(&picture, x, 60))
                .filter(|pixel| pixel[3] == 255)
                .collect();
            // Both halves side by side, and no more of the front, which faces away.
            assert!(row.len() > 80, "{kind:?} {}", row.len());
            assert!(row.iter().all(|pixel| side(*pixel) != Some(0)), "{kind:?}");
            assert_eq!(side(row[row.len() / 4]), Some(2), "{kind:?}");
        }
    }

    #[test]
    fn stays_within_the_picture_however_open_and_turned() {
        for kind in [Kind::Keep, Kind::Jewel, Kind::Cardboard] {
            let case = case(kind);
            for open in [0.3, 0.7, 1.] {
                for step in 0..12 {
                    let pose = at(step as f32 * 30., MAX_PITCH * (step % 3) as f32 / 2.);
                    let picture = draw(&case, pose, open, VIEW, Lens::default());
                    for at in 0..120 {
                        for (x, y) in [(at, 0), (at, 119), (0, at), (119, at)] {
                            assert_eq!(pixel(&picture, x, y)[3], 0, "{kind:?} {open} {step}");
                        }
                    }
                }
            }
        }
    }

    /// Out of a box of cardboard, what came in it shows above it.
    #[test]
    fn slides_what_came_in_out_of_a_box_of_cardboard() {
        let mut case = case(Kind::Cardboard);
        case.inside = Inside::Card {
            width: 0.5,
            height: 0.6,
            depth: 0.05,
            plastic: 0,
        };
        case.inside_plastic = [0., 160., 0.];
        let top = |picture: &[u8]| (0..VIEW.height).find(|&y| pixel(picture, 60, y)[3] > 0);
        let closed = draw(&case, Pose::default(), 0., VIEW, Lens::default());
        let open = draw(&case, Pose::default(), 1., VIEW, Lens::default());
        let (closed_top, open_top) = (top(&closed).unwrap(), top(&open).unwrap());
        assert_eq!(side(pixel(&closed, 60, closed_top + 2)), Some(0));
        assert_eq!(side(pixel(&open, 60, open_top + 2)), Some(1));
    }

    /// The tracks of a disc spread the light into colours that change as it turns, and only where
    /// it has them.
    #[test]
    fn mirrors_a_rainbow_that_turns_with_the_disc() {
        let case = case(Kind::Keep);
        let view = View {
            width: 100,
            height: 100,
        };
        let colour_at = |yaw: f32, tracks: bool| {
            let pose = Pose { yaw, pitch: 0.2 };
            let eye = Eye::new(0.5, 0.5, pose.pitch, view, Lens::default());
            let scene = Scene::new(&case, pose, 0., &eye, &eye, &[]);
            let facing = Vec3(0., 0., 1.);
            let matter = Matter {
                tracks: tracks.then_some((Vec3(0., 1., 0.), 1.)),
                ..Matter::of([60.; 3], 1., facing)
            };
            scene.lit(&matter, Vec3(0.1, 0., 0.), &Placed::STILL)
        };
        let plain = colour_at(0.3, false);
        let (one, other) = (colour_at(0.3, true), colour_at(-0.6, true));
        let spread = |colour: [f32; 3]| {
            colour.iter().fold(0., |most: f32, part| most.max(*part))
                - colour
                    .iter()
                    .fold(f32::MAX, |least: f32, part| least.min(*part))
        };
        assert!(spread(plain) < 1., "{plain:?}");
        assert!(spread(one) > 10., "{one:?}");
        let apart: f32 = (0..3).map(|i| (one[i] - other[i]).abs()).sum();
        assert!(apart > 10., "{one:?} {other:?}");
    }

    #[test]
    fn spreads_the_colours_in_order() {
        let [b, _, r] = spectrum(0.);
        assert!(r > 0.99 && b < 0.6);
        let [b, _, r] = spectrum(0.66);
        assert!(b > 0.99 && r < 0.6);
        let (once, again) = (spectrum(0.25), spectrum(1.25));
        assert!((0..3).all(|i| (once[i] - again[i]).abs() < 1e-5));
    }

    #[test]
    fn winds_to_the_same_pose() {
        let wound = |yaw| Pose { yaw, pitch: 0. }.wound().yaw;
        assert!((wound(TAU + 0.5) - 0.5).abs() < 1e-5);
        assert!((wound(-TAU - 0.5) + 0.5).abs() < 1e-5);
        assert_eq!(wound(0.5), 0.5);
    }
}
