//! A case seen in perspective, under the light of a room. Its surface is made of triangles, and since
//! no part of it hides another, the only edge to soften is that of the whole.

use std::{
    f32::consts::TAU,
    ops::{Add, Mul, Sub},
    thread,
};

use super::{
    case::{Case, Kind, Shape},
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
/// Pixels out of its triangle where a point of the edge is still looked for.
const REACH: f32 = 0.8;
const MAX_THREADS: usize = 8;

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

impl Pose {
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
struct Eye {
    focal: f32,
    centre: (f32, f32),
}

impl Eye {
    fn new(shape: &Shape, pitch: f32, view: View, lens: Lens) -> Self {
        // From the middle to a corner, seen from above. A corner that goes around comes closer to
        // the eye too, and closer still the more the case leans.
        let reach = shape.width.hypot(shape.depth) / 2.;
        let (sin, cos) = pitch.abs().sin_cos();
        let near = DISTANCE - 0.5 * sin;
        let across = reach / (near * near - reach * reach).sqrt();
        let up = (0.5 * cos + reach * sin) / (near - reach * cos);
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
                *best = (inside, index);
            }
        }
    }

    fn look(&self, x: f32, y: f32) -> (Vec3, Vec3) {
        // A pixel of the edge may be out of the triangle, and has what is nearest to it. What is
        // closer to the eye takes more of the picture than its part of the triangle.
        let shares: [f32; 3] =
            std::array::from_fn(|i| on(&self.shares[i], x, y).max(0.) * self.corners[i].at.2);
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
}

/// What every point needs to know to be coloured.
struct Scene<'a> {
    case: &'a Case,
    turn: Turn,
    front: Reading<'a>,
    spine: Reading<'a>,
    back: Reading<'a>,
    /// Heights of the case that a pixel takes.
    pixel: f32,
}

impl<'a> Scene<'a> {
    fn new(case: &'a Case, pose: Pose, eye: &Eye) -> Self {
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
        let front = side(Vec3(-x, 0., z), Vec3(x, 0., z));
        let back = side(Vec3(-x, 0., -z), Vec3(x, 0., -z));
        let spine = side(Vec3(-x, 0., -z), Vec3(-x, 0., z));
        Self {
            case,
            turn,
            front: case.front.reading(front.0, front.1),
            spine: case.spine.reading(spine.0, spine.1),
            back: case.back.reading(back.0, back.1),
            pixel: DISTANCE / eye.focal,
        }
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
        Matter {
            colour: self.case.plastic.map(|part| part * shade),
            gloss: 0.75,
            facing,
        }
    }

    fn keep(&self, place: Vec3, facing: Vec3) -> Matter {
        let shape = &self.case.shape;
        let mm = self.mm();
        let (x, z) = (shape.width / 2., shape.depth / 2.);
        let (bend, flat) = (shape.half_fold(), shape.fold);
        // Along the paper, from the middle of the fold: onto the front or the back, and the other way
        // onto the spine.
        let on_fold = place.0 < -x + flat && facing.0 < -1e-3;
        let from_fold = match on_fold {
            // Half of a right angle is the middle.
            true => {
                let turned = facing.2.abs().atan2(-facing.0) / std::f32::consts::FRAC_PI_4 - 1.;
                let along = turned * bend;
                // Past the fold, on the flat of the spine.
                along + (place.2.abs() - (z - flat)).min(0.)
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
        // Both meet in the pixels of the fold.
        let on_spine = 1. - self.past(from_fold);
        let mut paper = [0.; 3];
        if on_spine < 1. {
            let u = from_fold.max(0.) / length;
            let side = match is_front {
                true => self.front.at(u, v),
                false => self.back.at(1. - u, v),
            };
            paper = side.map(|part| part * (1. - on_spine));
        }
        if on_spine > 0. {
            let thick = shape.depth - 2. * flat + 2. * bend;
            let u = 0.5 + place.2.signum() * (0.5 + from_fold.min(0.) / thick);
            for (total, part) in paper.iter_mut().zip(self.spine.at(u, v)) {
                *total += part * on_spine;
            }
        }
        let part = self.past(inside);
        // The plastic stands a little over the paper, which is in its shade along the edge.
        let shade = 1. - 0.3 * (1. - (inside / (0.9 * mm)).clamp(0., 1.));
        // The weld of the film, around the paper.
        let weld = self.line(inside + 0.6 * mm, 0.45 * mm);
        let colour = std::array::from_fn(|channel| {
            let around = plastic.colour[channel] * (1. - 0.25 * weld) + 40. * weld;
            paper[channel] * shade * part + around * (1. - part)
        });
        Matter {
            colour,
            gloss: plastic.gloss + (1. - plastic.gloss) * part,
            facing: ripple(place, facing, part),
        }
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
        Matter {
            colour,
            gloss: 1.,
            facing,
        }
    }

    fn cardboard(&self, place: Vec3, facing: Vec3) -> Matter {
        let shape = &self.case.shape;
        let (u, v) = (place.0 / shape.width, 0.5 - place.1);
        let colour = if facing.2 > 0.7 {
            self.front.at(0.5 + u, v)
        } else if facing.2 < -0.7 {
            self.back.at(0.5 - u, v)
        } else if facing.0 < -0.7 {
            self.spine.at(0.5 + place.2 / shape.depth, v)
        } else {
            self.case.plastic
        };
        Matter {
            colour,
            gloss: 0.3,
            facing,
        }
    }

    /// A millimetre, in heights of the case.
    fn mm(&self) -> f32 {
        // The edges of every plastic case are this many millimetres round.
        match self.case.shape.kind {
            Kind::Jewel => self.case.shape.edge / 0.5,
            _ => self.case.shape.edge / 1.1,
        }
    }

    fn colour(&self, place: Vec3, facing: Vec3) -> [f32; 3] {
        let matter = self.matter(place, facing);
        let facing = self.turn.apply(matter.facing);
        let place = self.turn.apply(place);
        let to_eye = (Vec3(0., 0., DISTANCE) - place).unit();
        let toward = facing.dot(to_eye).max(0.);
        let bounced = facing * (2. * toward) - to_eye;
        // Any smooth surface is a mirror when seen from its side.
        let mirror = 0.065 + 0.6 * (1. - toward).powi(5);
        let shine = room(bounced) * mirror * matter.gloss * 255.;
        let light = AMBIENT + DIRECT * facing.dot(LIGHT).max(0.);
        matter.colour.map(|part| part * light + shine)
    }
}

/// A film is never quite flat, and what it mirrors wavers.
fn ripple(place: Vec3, facing: Vec3, by: f32) -> Vec3 {
    const SIZE: f32 = 0.012;
    let (x, y) = (place.0 + place.2, place.1);
    let across = (x * 9. + y * 14. + 0.7).sin() + 0.5 * (y * 31. - x * 17.).sin();
    let along = (y * 11. - x * 13. + 2.1).sin();
    facing + Vec3(across, along, 0.) * (SIZE * by)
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

/// The surface as it stands on the picture: its points, and the triangles of them that face the eye.
fn surface(shape: &Shape, turn: &Turn, eye: &Eye) -> (Vec<Corner>, Vec<Triangle>) {
    let rings: Vec<Vec<Corner>> = (shape.rings().into_iter())
        .map(|ring| {
            (ring.into_iter())
                .map(|(place, facing)| Corner {
                    place,
                    facing,
                    at: eye.project(turn.apply(place)),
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
    // The flat of the front and of the back.
    for (ring, is_front) in rings
        .first()
        .zip(Some(true))
        .into_iter()
        .chain(rings.last().zip(Some(false)))
    {
        for index in 1..around.saturating_sub(1) {
            let (a, b, c) = (ring[0], ring[index], ring[index + 1]);
            triangles.extend(match is_front {
                true => Triangle::new([a, b, c]),
                false => Triangle::new([a, c, b]),
            });
        }
    }
    (rings.into_iter().flatten().collect(), triangles)
}

/// The case as seen from the front of the picture, over nothing: BGRA, one row after the other.
pub fn draw(case: &Case, pose: Pose, view: View, lens: Lens) -> Vec<u8> {
    let eye = Eye::new(&case.shape, pose.pitch, view, lens);
    let scene = Scene::new(case, pose, &eye);
    let (corners, triangles) = surface(&case.shape, &scene.turn, &eye);
    let outline = outline(&corners);
    let stride = view.width as usize * 4;
    let mut picture = vec![0; stride * view.height as usize];
    let threads = thread::available_parallelism().map_or(1, |count| count.get().min(MAX_THREADS));
    let (scene, triangles, outline) = (&scene, &triangles, &outline);
    // Each thread takes rows from all over the picture, since those at its top and bottom are empty.
    let mut shares: Vec<Vec<(u32, &mut [u8])>> = (0..threads).map(|_| Vec::new()).collect();
    for (y, row) in picture.chunks_exact_mut(stride).enumerate() {
        shares[y % threads].push((y as u32, row));
    }
    thread::scope(|scope| {
        for share in shares {
            scope.spawn(move || {
                let mut found = vec![(0., 0); view.width as usize];
                for (y, row) in share {
                    draw_row(scene, triangles, outline, y as f32 + 0.5, &mut found, row);
                }
            });
        }
    });
    picture
}

fn draw_row(
    scene: &Scene,
    triangles: &[Triangle],
    outline: &[Plane],
    y: f32,
    found: &mut [(f32, u16)],
    row: &mut [u8],
) {
    found.fill((-REACH, u16::MAX));
    for (index, triangle) in triangles.iter().enumerate() {
        if (triangle.top..=triangle.bottom).contains(&y) {
            triangle.claim(index as u16, y, found);
        }
    }
    let wide = found.len() as f32;
    // Most lines of the outline are far from all of the row, inside of them.
    let near: Vec<_> = (outline.iter())
        .filter(|line| on(line, 0., y).min(on(line, wide, y)) < 1.)
        .collect();
    for (x, (pixel, (_, index))) in (row.as_chunks_mut::<4>().0.iter_mut().zip(found)).enumerate() {
        let Some(triangle) = triangles.get(usize::from(*index)) else {
            continue;
        };
        let x = x as f32 + 0.5;
        let inside = (near.iter()).map(|line| on(line, x, y)).fold(1., f32::min);
        let covered = (inside + 0.5).clamp(0., 1.);
        if covered <= 0. {
            continue;
        }
        let (place, facing) = triangle.look(x, y);
        let [b, g, r] = scene.colour(place, facing).map(|part| part as u8);
        *pixel = [b, g, r, (covered * 255.).round() as u8];
    }
}
#[cfg(test)]
mod tests {
    use super::{super::texture::Texture, *};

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
            },
            plastic: [0.; 3],
            clear: 0.,
            front: plain(FRONT),
            spine: plain(SPINE),
            back: plain(BACK),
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
                let picture = draw(&case, at(degrees, 0.), VIEW, Lens::default());
                let middle = pixel(&picture, 60, 60);
                assert_eq!(side(middle), Some(expected), "{kind:?} {degrees}");
                assert_eq!(middle[3], 255);
                assert_eq!(pixel(&picture, 2, 2), [0; 4], "{kind:?} {degrees}");
            }
        }
    }

    #[test]
    fn has_the_spine_on_the_left_of_the_front() {
        let picture = draw(&case(Kind::Keep), at(35., 0.), VIEW, Lens::default());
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
        let picture = draw(&case, Pose::default(), VIEW, Lens::default());
        assert_eq!(side(pixel(&picture, 40, 25)), Some(0));
        assert_eq!(side(pixel(&picture, 80, 25)), Some(1));
        assert_eq!(side(pixel(&picture, 40, 100)), None);
    }

    #[test]
    fn has_plastic_around_the_paper() {
        let picture = draw(&case(Kind::Keep), Pose::default(), VIEW, Lens::default());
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
        let picture = draw(&case(Kind::Keep), Pose::default(), VIEW, lens);
        assert_eq!(side(pixel(&picture, 119, 60)), Some(0));
        assert_eq!(pixel(&picture, 119, 0)[3], 255);
        let far = Lens { across: 3., ..lens };
        let picture = draw(&case(Kind::Keep), Pose::default(), VIEW, far);
        assert!(picture.iter().all(|part| *part == 0));
    }

    #[test]
    fn winds_to_the_same_pose() {
        let wound = |yaw| Pose { yaw, pitch: 0. }.wound().yaw;
        assert!((wound(TAU + 0.5) - 0.5).abs() < 1e-5);
        assert!((wound(-TAU - 0.5) + 0.5).abs() < 1e-5);
        assert_eq!(wound(0.5), 0.5);
    }
}
