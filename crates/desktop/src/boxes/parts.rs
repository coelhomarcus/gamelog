//! A box opened: the pieces it comes apart in, where each one goes as it opens, and what came in it.
//! Each piece is solid and round outside, so that [`super::solid`] draws it as it draws a closed box,
//! and what is in front of what is told pixel by pixel.

use std::f32::consts::{PI, TAU};

use super::{
    case::{Case, Inside, Kind, Ring, Shape, Spine, extrude},
    solid::Vec3,
};

/// How far the lid of a case goes around: almost flat, as a case left open on a table.
const LID_TURN: f32 = PI * 0.97;
/// Of a cartridge or a disc, what comes out of a box of cardboard.
const OUT: f32 = 0.62;
/// The lid of a jewel case, in millimetres.
const JEWEL_LID: f32 = 2.4;
/// Between what lies in a case and the case, in millimetres, so that neither shows through the other.
const GAP: f32 = 0.3;
/// Distance of the pins from the outside edge of a jewel case, in millimetres.
const PIN: f32 = 2.;
const TEETH: usize = 12;

/// What a piece is, which says how it is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The whole box, closed, or one of cardboard, which does not come apart.
    Whole,
    /// The half of a case that stays, with its back, and the half that opens, with its front.
    Base,
    Lid,
    Spine,
    Rib,
    Clip,
    Tooth,
    Pin,
    Disc,
    Card,
    Rail,
    Board,
    Rim,
}

impl Look {
    pub fn is_media(self) -> bool {
        matches!(self, Self::Disc | Self::Card | Self::Board | Self::Rail)
    }
}

/// The three local axes and the origin in case coordinates. Work out the rotation
/// once per piece, as lighting uses this transform at every visible pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    axes: [Vec3; 3],
    pub shift: Vec3,
}

impl Placed {
    pub const STILL: Self = Self::moved(Vec3(0., 0., 0.));

    const fn moved(shift: Vec3) -> Self {
        Self {
            axes: [Vec3(1., 0., 0.), Vec3(0., 1., 0.), Vec3(0., 0., 1.)],
            shift,
        }
    }

    fn hinge((x, z): (f32, f32), angle: f32, shift: Vec3) -> Self {
        let (sin, cos) = angle.sin_cos();
        let mut placed = Self {
            axes: [Vec3(cos, 0., sin), Vec3(0., 1., 0.), Vec3(-sin, 0., cos)],
            shift,
        };
        let pivot = Vec3(x, 0., z);
        placed.shift = shift + pivot - placed.way(pivot);
        placed
    }

    pub fn rotated(rotation: super::solid::Rotation, shift: Vec3) -> Self {
        let axes = Self::STILL.axes.map(|Vec3(x, y, z)| {
            let v = rotation.transform_vector3d(euclid::vec3(x, y, z));
            Vec3(v.x, v.y, v.z)
        });
        Self { axes, shift }
    }

    pub fn point(&self, point: Vec3) -> Vec3 {
        self.way(point) + self.shift
    }

    pub fn way(&self, Vec3(x, y, z): Vec3) -> Vec3 {
        self.axes[0] * x + self.axes[1] * y + self.axes[2] * z
    }
}

pub struct Part {
    pub look: Look,
    /// In the units of the case: a half of it where it would be closed, and what came in it around
    /// its own middle, its front up.
    pub rings: Vec<Vec<Ring>>,
    pub placed: Placed,
}

/// What came in a box, as large as it is, but never larger than a box of cardboard it comes out of.
pub fn inside_size(case: &Case) -> (f32, f32, f32) {
    let (width, height, depth) = case.inside.size();
    // Both sizes of optical disc use the same thickness.
    let depth = if case.system == "GC" {
        1.2 / mm_per_unit(&case.shape)
    } else {
        depth
    };
    let shape = &case.shape;
    let fits = match shape.kind {
        Kind::Cardboard => {
            let across = match shape.spine {
                Spine::Left => width / (shape.width * 0.92),
                Spine::Top => height / 0.92,
            };
            let thick = depth / (shape.depth * 0.8);
            1. / across.max(thick).max(1.)
        }
        Kind::Keep | Kind::Jewel => 1.,
    };
    (width * fits, height * fits, depth * fits)
}

/// Coordinates on the inside of the panel, measured from its centre. Leave
/// room for the memory card holder above the GameCube and PS2 discs.
pub fn seat(case: &Case) -> (f32, f32) {
    let shape = &case.shape;
    if shape.kind == Kind::Cardboard {
        return (0., 0.);
    }
    let mm = 1. / mm_per_unit(shape);
    if shape.kind == Kind::Jewel {
        return ((shape.hinge - shape.lip) / 2., 0.);
    }
    let y = match case.system.as_str() {
        "GC" => -17.,
        "PS2" => -21.,
        "NS" | "NS2" => -52.,
        "DS" => -16.,
        "PSVITA" => 10.,
        _ => 0.,
    };
    (0., y * mm)
}

/// Keep cases are hollow. Leave room inside both panels for a thick
/// cartridge, including while the lid swings into place.
pub fn tray(shape: &Shape) -> f32 {
    let mm = 1. / mm_per_unit(shape);
    match shape.kind {
        Kind::Keep => -shape.depth / 2. + 1.9 * mm,
        Kind::Jewel => shape.depth / 2. - JEWEL_LID * mm,
        Kind::Cardboard => 0.,
    }
}

pub fn left_tray(case: &Case) -> bool {
    case.shape.kind == Kind::Keep && case.system == "XONE"
}

pub fn media_yaw(case: &Case, open: f32) -> f32 {
    if left_tray(case) {
        PI - open * LID_TURN
    } else {
        0.
    }
}

/// How many millimetres a unit of the case is: it is one tall.
fn mm_per_unit(shape: &Shape) -> f32 {
    match shape.kind {
        Kind::Jewel => 0.5 / shape.edge,
        Kind::Cardboard => 0.6 / shape.edge,
        Kind::Keep => 1.1 / shape.edge,
    }
}

/// How far what came in a box of cardboard went out of it, and which way: up out of its top, or to
/// the right, out of the side of one lying down.
pub fn slid(case: &Case, open: f32) -> Vec3 {
    let shape = &case.shape;
    let (width, height, _) = inside_size(case);
    match shape.spine {
        Spine::Left => Vec3(0., ((0.5 - height / 2.) + OUT * height) * open, 0.),
        Spine::Top => Vec3(((shape.width - width) / 2. + OUT * width) * open, 0., 0.),
    }
}

/// The pieces of a box opened this much, from 0 for closed to 1.
pub fn assemble(case: &Case, open: f32) -> Vec<Part> {
    let shape = &case.shape;
    let open = open.clamp(0., 1.);
    let whole = || Part {
        look: Look::Whole,
        rings: shape.rings(),
        placed: Placed::moved(Vec3(0., 0., 0.)),
    };
    if open <= 0. {
        return vec![whole()];
    }
    let mm = 1. / mm_per_unit(shape);
    let (_, _, thick) = inside_size(case);
    let z = shape.depth / 2.;
    let meet = tray(shape);
    let inner_lid = if shape.kind == Kind::Keep {
        -meet
    } else {
        meet
    };
    match shape.kind {
        Kind::Cardboard => {
            // It stays in the middle of the picture as it comes out.
            let out = slid(case, open);
            let back = out * -0.5;
            let mut parts = vec![whole()];
            parts[0].placed = Placed::moved(back);
            add_media(&mut parts, case, Placed::moved(out + back));
            parts
        }
        Kind::Keep | Kind::Jewel => {
            let angle = open * LID_TURN;
            let keep = shape.kind == Kind::Keep;
            let x = -shape.width / 2.;
            let half = angle / 2.;
            // Each fold takes half the turn. The outer corners of the two covers stay
            // on the ends of the strip, whose length never changes.
            let shift = Vec3(
                -x * (1. - angle.cos()) / 2. + if keep { z * half.sin() } else { 0. },
                0.,
                0.,
            );
            let base = Placed::moved(shift);
            let spine = Placed::hinge((-z, 0.), PI / 2. + half, shift + Vec3(x + z, 0., -z));
            let pin = x + PIN * mm;
            let lid = if keep {
                Placed::hinge((x, z), angle, spine.point(Vec3(z, 0., 0.)) - Vec3(x, 0., z))
            } else {
                Placed::hinge((pin, meet), angle, shift)
            };
            let (across, up) = seat(case);
            let left = left_tray(case);
            let support = if left { lid } else { base };
            let sign = if left { -1. } else { 1. };
            let centre = Vec3(across, up, sign * (meet + GAP * mm + thick / 2.));
            let lying = Placed::hinge((0., 0.), -media_yaw(case, open), support.point(centre));
            let mut parts = vec![
                Part {
                    look: Look::Base,
                    rings: shape.slab(-z, meet, true, false),
                    placed: base,
                },
                Part {
                    look: Look::Lid,
                    rings: shape.slab(inner_lid, z, false, true),
                    placed: lid,
                },
            ];
            add_media(&mut parts, case, lying);
            if keep {
                let wall = 1.6 * mm;
                parts.push(block(
                    Look::Spine,
                    spine,
                    Vec3(0., 0., -wall / 2.),
                    Vec3(shape.depth, 1., wall),
                    0.35 * mm,
                ));
                // The perimeter walls meet when closed, but leave the spine free.
                for (panel, level) in [(base, meet), (lid, inner_lid)] {
                    for side in [-1., 1.] {
                        parts.push(block(
                            Look::Rim,
                            panel,
                            Vec3(0., side * (0.5 - 1.45 * mm), level / 2.),
                            Vec3(shape.width - 4. * mm, 1.45 * mm, level.abs()),
                            0.38 * mm,
                        ));
                    }
                    parts.push(block(
                        Look::Rim,
                        panel,
                        Vec3(-x - 1.45 * mm, 0., level / 2.),
                        Vec3(1.45 * mm, 1. - 4. * mm, level.abs()),
                        0.38 * mm,
                    ));
                }
                for side in [-1., 1.] {
                    // The moulded ribs straddle the living hinges, under the paper.
                    parts.push(block(
                        Look::Rib,
                        spine,
                        Vec3(side * (z - 0.65 * mm), 0., -wall),
                        Vec3(2.6 * mm, 1. - 3. * mm, 2.4 * mm),
                        1.1 * mm,
                    ));
                }
            }
            for side in [-1., 1.] {
                if !keep {
                    parts.push(block(
                        Look::Pin,
                        base,
                        Vec3(pin, side * (0.5 - 2. * mm), meet),
                        Vec3(3.6 * mm, 3. * mm, 3.6 * mm),
                        1.4 * mm,
                    ));
                }
                // One end is welded to the lid, the other stands clear of the booklet.
                let root = Vec3(
                    x + shape.hinge + 3. * mm,
                    side * (0.5 - 16. * mm),
                    if left { meet } else { inner_lid },
                );
                let mut clip = block(
                    Look::Clip,
                    if left { base } else { lid },
                    Vec3(7. * mm, 0., 0.),
                    Vec3(14. * mm, 7. * mm, 1.2 * mm),
                    0.55 * mm,
                );
                let tilt = Placed::hinge((0., 0.), -0.145 * sign, root);
                for (point, normal) in clip.rings.iter_mut().flatten() {
                    *point = tilt.point(*point);
                    *normal = tilt.way(*normal);
                }
                parts.push(clip);
            }
            if keep {
                let (w, h, _) = inside_size(case);
                if !matches!(case.inside, Inside::Disc { .. }) {
                    let rise = thick + GAP * mm;
                    for side in [-1., 1.] {
                        for row in [-1., 1.] {
                            parts.push(block(
                                Look::Clip,
                                base,
                                Vec3(
                                    across + side * (w / 2. + 1.1 * mm),
                                    up + row * h * 0.29,
                                    meet + rise / 2.,
                                ),
                                Vec3(2. * mm, h * 0.21, rise),
                                0.45 * mm,
                            ));
                        }
                        parts.push(block(
                            Look::Rim,
                            base,
                            Vec3(across, up + side * (h / 2. + 1.2 * mm), meet + rise * 0.33),
                            Vec3(w * 0.64, 2. * mm, rise * 0.66),
                            0.44 * mm,
                        ));
                    }
                }
                // Empty auxiliary slots for a memory card, or a GBA pak above the DS card.
                let slot = match case.system.as_str() {
                    "GC" => Some((45., 65., 31.)),
                    "PS2" => Some((44., 66., 32.)),
                    "DS" => Some((58., 34., 22.)),
                    _ => None,
                };
                if let Some((width, y, h)) = slot {
                    for side in [-1., 1.] {
                        parts.push(block(
                            Look::Clip,
                            base,
                            Vec3(
                                side * (width / 2. - 2.5) * mm,
                                (y - h / 2. + 4.) * mm,
                                meet + 4. * mm,
                            ),
                            Vec3(7.5, 6., 1.6) * mm,
                            0.5 * mm,
                        ));
                        parts.push(block(
                            Look::Clip,
                            base,
                            Vec3(side * width / 2., y, 0.) * mm + Vec3(0., 0., meet + 2. * mm),
                            Vec3(2.6, h, 4.) * mm,
                            0.6 * mm,
                        ));
                    }
                    parts.push(block(
                        Look::Rim,
                        base,
                        Vec3(0., (y + h / 2.) * mm, meet + 2. * mm),
                        Vec3(width + 2., 2.6, 4.) * mm,
                        0.6 * mm,
                    ));
                }
            }
            if matches!(case.inside, Inside::Disc { .. }) {
                for i in 0..TEETH {
                    let angle = TAU * i as f32 / TEETH as f32;
                    let (sin, cos) = angle.sin_cos();
                    let height = thick + 1.4 * mm;
                    let mut tooth = block(
                        Look::Tooth,
                        support,
                        Vec3(0., 0., 0.),
                        Vec3(4.6 * mm, 1.95 * mm, height),
                        0.66 * mm,
                    );
                    let centre = Vec3(across, up, sign * (meet + height / 2.));
                    for (point, normal) in tooth.rings.iter_mut().flatten() {
                        let rotate = |Vec3(x, y, z)| Vec3(x * cos - y * sin, x * sin + y * cos, z);
                        *point = centre + rotate(*point + Vec3(5. * mm, 0., 0.));
                        *normal = rotate(*normal);
                    }
                    parts.push(tooth);
                }
            }
            parts
        }
    }
}

/// A small convex moulding. Its corner is at least as round as the bevel of each face.
pub(super) fn block(look: Look, placed: Placed, centre: Vec3, size: Vec3, bevel: f32) -> Part {
    let shape = Shape {
        kind: Kind::Keep,
        width: size.0,
        height: size.1,
        depth: size.2,
        margin: 0.,
        lip: 0.,
        corner: bevel,
        heel: bevel,
        edge: bevel,
        fold: bevel,
        hinge: 0.,
        spine: Spine::Left,
    };
    // A bevel this small takes at most a few pixels, even zoomed in.
    let mut rings = shape.slab_with_steps(-size.2 / 2., size.2 / 2., true, true, 2);
    for (point, _) in rings.iter_mut().flatten() {
        *point = *point + centre;
    }
    Part {
        look,
        rings,
        placed,
    }
}

fn add_media(parts: &mut Vec<Part>, case: &Case, placed: Placed) {
    if matches!(case.inside, Inside::Card { .. }) {
        super::cartridge::assemble(parts, case, placed);
    } else {
        parts.push(Part {
            look: if matches!(case.inside, Inside::Disc { .. }) {
                Look::Disc
            } else {
                Look::Card
            },
            rings: inside_rings(case),
            placed,
        });
    }
}

/// Lift a disc or a card off its seat. In a sleeve the remaining length
/// must first slide past the open end.
pub fn release(case: &Case) -> Vec3 {
    if case.shape.kind != Kind::Cardboard {
        return Vec3(0., 0., 0.14);
    }
    let (width, height, _) = inside_size(case);
    match case.shape.spine {
        Spine::Left => Vec3(0., (1. - OUT) * height + 0.025, 0.),
        Spine::Top => Vec3((1. - OUT) * width + 0.025, 0., 0.),
    }
}

/// The surface of what came in a box, around its middle.
fn inside_rings(case: &Case) -> Vec<Vec<Ring>> {
    let (width, height, depth) = inside_size(case);
    let half = depth / 2.;
    match case.inside {
        Inside::Disc { .. } => {
            const AROUND: usize = 96;
            let radius = width / 2.;
            // As a clock goes, seen from its front.
            let outline: Vec<_> = (0..AROUND)
                .map(|step| {
                    let (sin, cos) = (-(step as f32) / AROUND as f32 * TAU).sin_cos();
                    ((cos * radius, sin * radius), (cos, sin))
                })
                .collect();
            extrude(&outline, -half, half, |_, _| half * 0.8)
        }
        Inside::Umd { .. } => {
            // Semicircular crown, straight sides and a much flatter arc at the foot.
            // The latter meets the sides through two small tangent fillets.
            let r = width / 2.;
            let foot = 2.5 * r;
            let fillet = 0.12 * r;
            let angle = ((r - fillet) / (foot - fillet)).asin();
            let mut outline = Vec::new();
            let mut arc = |x: f32, y: f32, radius: f32, start: f32, end: f32, steps: usize| {
                for step in 0..=steps {
                    let (nx, ny) = (start + (end - start) * step as f32 / steps as f32).sin_cos();
                    outline.push(((x + nx * radius, y + ny * radius), (nx, ny)));
                }
            };
            let bottom = foot - height / 2.;
            let side = bottom - (foot - fillet) * angle.cos();
            arc(0., height / 2. - r, r, -PI / 2., PI / 2., 48);
            arc(r - fillet, side, fillet, PI / 2., PI - angle, 8);
            arc(0., bottom, foot, PI - angle, PI + angle, 24);
            arc(fillet - r, side, fillet, PI + angle, 1.5 * PI, 8);
            extrude(&outline, -half, half, |_, _| half * 0.5)
        }
        Inside::Card { .. } => unreachable!("cartridges have their own shells"),
    }
}

/// How far the pieces reach from the upright line through the middle of the picture, and up or down
/// from it: what the picture has to hold however they are turned.
pub fn extent(parts: &[Part]) -> (f32, f32) {
    let points = (parts.iter())
        .flat_map(|part| (part.rings.iter().flatten()).map(|(place, _)| part.placed.point(*place)));
    points.fold((0., 0.), |(reach, tall), point| {
        (reach.max(point.0.hypot(point.2)), tall.max(point.1.abs()))
    })
}

#[cfg(test)]
mod tests {
    use super::{super::texture::Texture, *};

    fn case(shape: Shape, inside: Inside) -> Case {
        let plain = || Texture::from_pixels(1, 1, vec![[90, 90, 90, 255]]);
        Case {
            system: String::new(),
            shape,
            plastic: [0.; 3],
            clear: 0.,
            front: plain(),
            spine: plain(),
            back: plain(),
            rims: [[0.; 3]; 3],
            paper: [0.; 3],
            inside,
            label: None,
            label_back: None,
            inside_plastic: [0.; 3],
        }
    }

    fn keep() -> Shape {
        Shape {
            kind: Kind::Keep,
            width: 0.71,
            height: 1.,
            depth: 0.076,
            margin: 0.017,
            lip: 0.014,
            corner: 0.016,
            heel: 0.007,
            edge: 0.0058,
            fold: 0.012,
            hinge: 0.,
            spine: Spine::Left,
        }
    }

    const DISC: Inside = Inside::Disc {
        diameter: 0.63,
        black: false,
    };

    /// The farthest a piece goes each way across, up and deep.
    fn bounds(part: &Part) -> [(f32, f32); 3] {
        let mut bounds = [(f32::MAX, f32::MIN); 3];
        for (place, _) in part.rings.iter().flatten() {
            let point = part.placed.point(*place);
            for (bound, at) in bounds.iter_mut().zip([point.0, point.1, point.2]) {
                *bound = (bound.0.min(at), bound.1.max(at));
            }
        }
        bounds
    }

    #[test]
    fn turns_around_its_hinge() {
        let placed = Placed::hinge((-1., 0.), PI / 2., Vec3(0., 0., 0.));
        // A quarter of a turn takes the side that opens toward the eye.
        let moved = placed.point(Vec3(1., 0.3, 0.));
        assert!((moved.0 + 1.).abs() < 1e-5 && (moved.2 - 2.).abs() < 1e-5 && moved.1 == 0.3);
        let way = placed.way(Vec3(0., 0., -1.));
        assert!((way.0 - 1.).abs() < 1e-5 && way.2.abs() < 1e-5);
    }

    #[test]
    fn is_one_piece_until_it_opens() {
        let case = case(keep(), DISC);
        let closed = assemble(&case, 0.);
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].look, Look::Whole);
        let looks: Vec<_> = assemble(&case, 0.5).iter().map(|part| part.look).collect();
        assert_eq!(looks[..4], [Look::Base, Look::Lid, Look::Disc, Look::Spine]);
        assert_eq!(
            looks.iter().filter(|&&look| look == Look::Tooth).count(),
            TEETH
        );
    }

    #[test]
    fn both_hinges_stay_on_the_ends_of_the_spine() {
        let case = case(keep(), DISC);
        let x = -case.shape.width / 2.;
        let z = case.shape.depth / 2.;
        for step in 1..=100 {
            let parts = assemble(&case, step as f32 / 100.);
            let placed = |look| parts.iter().find(|p| p.look == look).unwrap().placed;
            let strip = placed(Look::Spine);
            let base = placed(Look::Base);
            let lid = placed(Look::Lid);
            for (part, end) in [(base, -z), (lid, z)] {
                let error = part.point(Vec3(x, 0., end)) - strip.point(Vec3(end, 0., 0.));
                assert!(error.dot(error) < 1e-12, "{step} {end}");
            }
        }
    }

    #[test]
    fn lays_the_halves_side_by_side_with_the_disc_in_the_one_that_stays() {
        let case = case(keep(), DISC);
        let parts = assemble(&case, 1.);
        let [base, lid, disc] = [&parts[0], &parts[1], &parts[2]].map(bounds);
        // The lid on the left of the base, the two about the middle of the picture.
        assert!(lid[0].1 <= base[0].0 + 0.01, "{lid:?} {base:?}");
        assert!((lid[0].0 + base[0].1).abs() < 0.05, "{lid:?} {base:?}");
        // The disc within the base, lying on it.
        assert!(disc[0].0 >= base[0].0 && disc[0].1 <= base[0].1);
        assert!(disc[2].0 > base[2].1 - 0.001, "{disc:?} {base:?}");
        let (reach, _) = extent(&parts);
        let (closed, _) = extent(&assemble(&case, 0.));
        assert!(reach > closed * 1.8);
    }

    #[test]
    fn slides_a_cartridge_out_of_the_end_that_opens() {
        let card = Inside::Card {
            width: 120.,
            height: 86.,
            depth: 20.,
            plastic: 0,
        }
        .size();
        let lying = Shape {
            kind: Kind::Cardboard,
            width: 1.43,
            depth: 0.23,
            spine: Spine::Top,
            ..keep()
        };
        let inside = Inside::Card {
            width: card.0 / 129.,
            height: card.1 / 129.,
            depth: card.2 / 129.,
            plastic: 0,
        };
        let boxed = case(lying, inside);
        let out = slid(&boxed, 1.);
        assert!(out.0 > 0. && out.1 == 0.);
        let parts = assemble(&boxed, 1.);
        let [boxed, cart] = [&parts[0], &parts[1]].map(bounds);
        // Out of its right side, and still in it.
        assert!(cart[0].1 > boxed[0].1 && cart[0].0 < boxed[0].1);
        let standing = case(
            Shape {
                kind: Kind::Cardboard,
                ..keep()
            },
            inside,
        );
        let out = slid(&standing, 1.);
        assert!(out.1 > 0. && out.0 == 0.);
    }

    #[test]
    fn fits_what_came_in_a_box_too_small_for_it() {
        let small = Shape {
            kind: Kind::Cardboard,
            width: 0.5,
            ..keep()
        };
        let (width, height, depth) = inside_size(&case(small, DISC));
        assert!(width <= 0.5 * 0.92 + 1e-5 && (width - height).abs() < 1e-5);
        assert!(depth < 0.01);
    }

    #[test]
    fn puts_a_card_in_the_middle_and_a_disc_on_its_hub() {
        for (width, height) in [(0.12, 0.18), (0.57, 0.72)] {
            let card = Inside::Card {
                width,
                height,
                depth: 0.02,
                plastic: 0,
            };
            assert_eq!(seat(&case(keep(), card)), (0., 0.));
        }
        let (across, _) = seat(&case(keep(), DISC));
        assert!(across + 0.63 / 2. <= keep().width / 2.);
    }
}
