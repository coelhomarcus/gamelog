//! What a game was sold in: the plastic case of its system, the jewel case of a CD or a box of
//! cardboard, and the scans of what is printed on it.

use std::{f32::consts::FRAC_PI_2, sync::Arc};

use gpui_kit::RenderImage;

use super::{solid::Vec3, texture::Texture};

/// The scans of a box, and the photographs of what came in it.
#[derive(Clone)]
pub struct Recipe {
    pub front: Arc<RenderImage>,
    pub spine: Option<Arc<RenderImage>>,
    pub back: Option<Arc<RenderImage>>,
    pub disc: Option<Arc<RenderImage>>,
    pub cart_front: Option<Arc<RenderImage>>,
    pub cart_back: Option<Arc<RenderImage>>,
    /// What it was sold for. A code of `systems::SYSTEMS`.
    pub system: Option<String>,
}

impl PartialEq for Recipe {
    fn eq(&self, other: &Self) -> bool {
        let images = |recipe: &Self| {
            let others = [
                &recipe.spine,
                &recipe.back,
                &recipe.disc,
                &recipe.cart_front,
                &recipe.cart_back,
            ];
            let others = others.map(|side| side.as_ref().map(|image| image.id));
            (recipe.front.id, others)
        };
        images(self) == images(other) && self.system == other.system
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Two shells of plastic with a hinge, and one sheet of paper around them under a film.
    Keep,
    /// The clear case of a CD: the booklet shows beside the hinge, and the back folds into two spines.
    Jewel,
    /// Printed on the box itself, up to its edges.
    Cardboard,
}

/// Where the spine is printed: on the left of the front, as on a shelf of books, or on its top, as
/// on the boxes of the Super Nintendo, which lie down and are read from above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spine {
    Left,
    Top,
}

/// The size and the make of a case, in millimetres until [`build`] turns them into heights of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub kind: Kind,
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    /// Plastic around the paper: over and under it, and on the side that opens.
    pub margin: f32,
    pub lip: f32,
    /// Of the corners as seen from the front: those that open, and those by the spine.
    pub corner: f32,
    pub heel: f32,
    /// Of the edges all around, and of the two where the paper folds into the spine.
    pub edge: f32,
    pub fold: f32,
    /// Between the spine and the booklet of a jewel case.
    pub hinge: f32,
    pub spine: Spine,
}

/// What came in a box, in millimetres until [`build`] turns them into heights of the case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Inside {
    /// A disc this wide, and whether the side of its data is black, as that of the PlayStation.
    Disc { diameter: f32, black: bool },
    /// A PSP disc stays in its curved plastic shell.
    Umd { mm: f32 },
    /// A cartridge or a card, lying as the box does, and the colour of its plastic.
    Card {
        width: f32,
        height: f32,
        depth: f32,
        plastic: u32,
    },
}

impl Inside {
    /// As wide, tall and thick as it is, lying in the box.
    pub fn size(&self) -> (f32, f32, f32) {
        match *self {
            Self::Umd { mm } => (64. * mm, 65. * mm, 4.2 * mm),
            Self::Disc { diameter, .. } => (diameter, diameter, diameter / 100.),
            Self::Card {
                width,
                height,
                depth,
                ..
            } => (width, height, depth),
        }
    }

    fn scaled(self, by: f32) -> Self {
        match self {
            Self::Umd { mm } => Self::Umd { mm: mm * by },
            Self::Disc { diameter, black } => Self::Disc {
                diameter: diameter * by,
                black,
            },
            Self::Card {
                width,
                height,
                depth,
                plastic,
            } => Self::Card {
                width: width * by,
                height: height * by,
                depth: depth * by,
                plastic,
            },
        }
    }
}

/// What the games of a system came on. The sizes are those of the real ones; the colour of a cartridge
/// is that of most of them, for one nobody photographed.
fn inside_of(system: Option<&str>) -> Inside {
    let card = |width, height, depth, plastic| Inside::Card {
        width,
        height,
        depth,
        plastic,
    };
    let system = system.map(|system| system.trim().to_uppercase());
    match system.as_deref() {
        Some("PS1") => Inside::Disc {
            diameter: 120.,
            black: true,
        },
        // The small disc of the GameCube.
        Some("GC") => Inside::Disc {
            diameter: 80.,
            black: false,
        },
        Some("NES") => card(120., 133., 19., 0x8d9094),
        // Lying down, as their boxes.
        Some("SNES") => card(120., 86., 20., 0xb9bbbd),
        Some("N64") => card(116., 75., 19., 0x95969b),
        Some("GB") => card(57., 65., 8., 0x9ea1a4),
        Some("GBC") => card(57., 65., 8., 0x626567),
        Some("GBA") => card(57., 35., 8., 0x55595f),
        Some("MD") => card(108., 70., 21., 0x16171a),
        Some("NS") => card(21., 31., 3.3, 0x2c2e31),
        Some("NS2") => card(21., 31., 3.3, 0xc6372d),
        Some("DS") => card(33., 35., 3.8, 0x535157),
        Some("3DS") => card(35., 35., 3.8, 0xd3d6d9),
        Some("PSVITA") => card(22., 30., 2.3, 0x1e1f22),
        // The shell of a UMD, with its disc inside.
        Some("PSP") => Inside::Umd { mm: 1. },
        _ => Inside::Disc {
            diameter: 120.,
            black: false,
        },
    }
}

/// A colour of `0xRRGGBB` in the BGR of the textures.
fn bgr(colour: u32) -> [f32; 3] {
    let [_, r, g, b] = colour.to_be_bytes();
    [b, g, r].map(f32::from)
}

/// A case with what is printed on it, one unit tall.
pub struct Case {
    pub(super) model: std::sync::OnceLock<Vec<super::parts::Mesh>>,
    /// The mould and tray layout are independent of the format of the cover scan.
    pub system: String,
    pub shape: Shape,
    pub plastic: [f32; 3],
    /// How much light goes through the plastic: 0 for one that is black.
    pub clear: f32,
    pub front: Texture,
    /// On the left of the front.
    pub spine: Texture,
    pub back: Texture,
    /// What covers the top, the bottom and the right of a box of cardboard: the colours of those
    /// edges of its front.
    pub rims: [[f32; 3]; 3],
    /// The colour of the front, for paper that has nothing printed on it, as the back of a booklet.
    pub paper: [f32; 3],
    pub inside: Inside,
    /// The photographs of what came in it, cut out of what was around them: the label of a disc, or
    /// the front and the back of a cartridge. None for one nobody photographed, which is left plain.
    pub label: Option<Texture>,
    pub label_back: Option<Texture>,
    /// Of a cartridge: that of its photograph, else that of most.
    pub inside_plastic: [f32; 3],
}

const KEEP: Shape = Shape {
    kind: Kind::Keep,
    width: 135.,
    height: 190.,
    depth: 14.5,
    margin: 3.2,
    lip: 2.6,
    corner: 3.,
    // As round as the fold, or the flat of the front would be set in past it there.
    heel: 2.2,
    edge: 1.1,
    fold: 2.2,
    hinge: 0.,
    spine: Spine::Left,
};
const BLU_RAY: Shape = Shape {
    height: 171.5,
    depth: 13.8,
    margin: 5.2,
    lip: 3.4,
    corner: 5.,
    ..KEEP
};
const SWITCH: Shape = Shape {
    width: 105.,
    height: 170.,
    depth: 11.,
    margin: 4.2,
    lip: 2.6,
    corner: 4.,
    ..KEEP
};
const PSP: Shape = Shape {
    width: 104.5,
    height: 177.5,
    ..BLU_RAY
};
const VITA: Shape = Shape {
    width: 105.,
    height: 135.5,
    margin: 4.,
    ..BLU_RAY
};
/// Of the DS and of the 3DS, wider than tall, with room for the booklet beside the card.
const DS: Shape = Shape {
    width: 136.,
    height: 124.,
    depth: 14.,
    margin: 3.,
    ..BLU_RAY
};
/// The case of the Mega Drive and the Genesis: black plastic with the paper under a clear sleeve, as
/// tall as a box of the NES and twice as deep as a DVD.
const MEGA_DRIVE: Shape = Shape {
    width: 133.,
    height: 188.,
    depth: 27.,
    margin: 3.,
    corner: 2.5,
    ..KEEP
};
/// The tall case of the Saturn in America and in Europe, opened as a book, its size from the
/// proportions of its scans.
const SATURN: Shape = Shape {
    width: 142.,
    height: 245.,
    depth: 19.,
    margin: 3.,
    corner: 2.5,
    ..KEEP
};
const JEWEL: Shape = Shape {
    kind: Kind::Jewel,
    width: 142.,
    height: 125.,
    depth: 10.4,
    margin: 2.2,
    lip: 2.,
    corner: 1.,
    heel: 1.,
    edge: 0.5,
    fold: 0.5,
    hinge: 19.5,
    spine: Spine::Left,
};
/// As tall as a DVD, and as wide and deep as its scans say: for a box of a system without a size of
/// its own, or that does not have it.
const CARDBOARD: Shape = Shape {
    kind: Kind::Cardboard,
    width: 135.,
    height: 190.,
    depth: 30.,
    margin: 0.,
    lip: 0.,
    corner: 0.6,
    heel: 0.6,
    edge: 0.6,
    fold: 0.6,
    hinge: 0.,
    spine: Spine::Left,
};
// The boxes of cardboard as they were sold in America and in Europe, measured from the sleeves that
// collectors keep them in and checked against the proportions of their scans.
const NES: Shape = Shape {
    width: 127.,
    height: 177.,
    depth: 25.,
    ..CARDBOARD
};
/// Lying down, with its spine along the top.
const SNES: Shape = Shape {
    width: 184.,
    height: 129.,
    depth: 30.,
    spine: Spine::Top,
    ..CARDBOARD
};
/// Lying down as that of the Super Nintendo, but with its spine on the short side.
const N64: Shape = Shape {
    width: 184.,
    height: 134.,
    depth: 33.,
    ..CARDBOARD
};
/// Of the Game Boy, the Game Boy Color and the Game Boy Advance, all three square.
const GAME_BOY: Shape = Shape {
    width: 125.,
    height: 125.,
    depth: 23.,
    ..CARDBOARD
};

/// The cases the games of a system came in, with their colour and how clear they are, the most
/// common first: a box takes the first that its scans fit. A box of cardboard takes the colour of its
/// front instead. None for a system whose boxes had no one size.
fn cases_of(system: Option<&str>) -> &'static [(Shape, u32, f32)] {
    let system = system.map(|system| system.trim().to_uppercase());
    match system.as_deref() {
        Some("NES") => &[(NES, 0, 0.)],
        Some("SNES") => &[(SNES, 0, 0.)],
        Some("N64") => &[(N64, 0, 0.)],
        Some("GB" | "GBC" | "GBA") => &[(GAME_BOY, 0, 0.)],
        Some("MD") => &[(MEGA_DRIVE, 0x141517, 0.)],
        Some("XBOX") => &[(KEEP, 0x468939, 0.35)],
        None | Some("PC" | "PS2" | "GC") => &[(KEEP, 0x232529, 0.)],
        Some("X360") => &[(KEEP, 0x6fae2e, 0.5)],
        Some("WII") => &[(KEEP, 0xeceef0, 0.1)],
        Some("WIIU") => &[(KEEP, 0x2aa5dc, 0.5)],
        Some("PS5") => &[(BLU_RAY, 0x2f62c4, 0.6)],
        Some("PS4") => &[(BLU_RAY, 0x0d4bb0, 0.6)],
        Some("PS3") => &[(BLU_RAY, 0xb4bdc6, 0.8)],
        Some("XONE" | "XSX") => &[(BLU_RAY, 0x1a8a1a, 0.5)],
        // Clear shell on the original, translucent red on its successor.
        Some("NS") => &[(SWITCH, 0xbfc4c9, 0.8)],
        Some("NS2") => &[(SWITCH, 0xc7141f, 0.5)],
        Some("PSP") => &[(PSP, 0xc9ced4, 0.8)],
        Some("PSVITA") => &[(VITA, 0x2a5fb4, 0.6)],
        Some("DS") => &[(DS, 0x232529, 0.)],
        Some("3DS") => &[(DS, 0xe8eaec, 0.15)],
        Some("PS1" | "DC") => &[(JEWEL, 0x1d1e21, 0.)],
        // In Japan, the case of a CD; in America and in Europe, a tall one of black plastic.
        Some("SAT") => &[(JEWEL, 0x1d1e21, 0.), (SATURN, 0x141517, 0.)],
        _ => &[],
    }
}

impl Shape {
    /// What half of a fold adds to each side of the paper, for it goes around and not across.
    pub fn half_fold(&self) -> f32 {
        self.fold * FRAC_PI_2 / 2.
    }

    /// How long the spine is: as tall as the case, or as wide when it is on the top.
    fn spine_length(&self) -> f32 {
        match self.spine {
            Spine::Left => self.height,
            Spine::Top => self.width,
        }
    }

    /// The room for the front, as wide and tall.
    fn front(&self) -> (f32, f32) {
        let width = match self.kind {
            Kind::Keep => self.width - self.fold - self.lip + self.half_fold(),
            Kind::Jewel => self.width - self.hinge - self.lip,
            Kind::Cardboard => self.width,
        };
        (width, self.height - 2. * self.margin)
    }

    fn scaled(self, by: f32) -> Self {
        Self {
            kind: self.kind,
            width: self.width * by,
            height: self.height * by,
            depth: self.depth * by,
            margin: self.margin * by,
            lip: self.lip * by,
            corner: self.corner * by,
            heel: self.heel * by,
            edge: self.edge * by,
            fold: self.fold * by,
            hinge: self.hinge * by,
            spine: self.spine,
        }
    }

    /// The surface, as rings that go around the case from its front to its back. Each point is a
    /// place and the way it faces, and a ring starts where it ends.
    pub fn rings(&self) -> Vec<Vec<(Vec3, Vec3)>> {
        let z = self.depth / 2.;
        self.slab(-z, z, true, true)
    }

    /// Of the case between two depths, as one of its two halves: a side that is not round is the
    /// inside, where the halves meet, with sharp edges.
    pub fn slab(&self, low: f32, high: f32, round_low: bool, round_high: bool) -> Vec<Vec<Ring>> {
        self.slab_with_steps(low, high, round_low, round_high, 6)
    }

    pub(super) fn outline(&self, steps: usize) -> Vec<Edge> {
        let (x, y) = (self.width / 2., self.height / 2.);
        // From the corner at the top of the side that opens, as a clock goes.
        let corners = [
            (x, y, self.corner, 0.),
            (x, -y, self.corner, 1.),
            (-x, -y, self.heel, 2.),
            (-x, y, self.heel, 3.),
        ];
        (corners.into_iter())
            .flat_map(|(cx, cy, radius, quarter)| {
                let middle = (cx - cx.signum() * radius, cy - cy.signum() * radius);
                (0..=steps).map(move |step| {
                    let turned = (quarter + step as f32 / steps as f32) * FRAC_PI_2;
                    let (out_x, out_y) = turned.sin_cos();
                    let at = (middle.0 + out_x * radius, middle.1 + out_y * radius);
                    (at, (out_x, out_y))
                })
            })
            .collect()
    }

    pub fn slab_with_steps(
        &self,
        low: f32,
        high: f32,
        round_low: bool,
        round_high: bool,
        steps: usize,
    ) -> Vec<Vec<Ring>> {
        let outline = self.outline(steps);
        let radius = |is_round: bool, out_x: f32| {
            // The fold is rounder all along the corners by the spine, and becomes the other edges
            // along the top and the bottom. Changing along a corner, the flat of the side set in from
            // it would not be convex there, and some of its triangles would face the wrong way.
            let radius = match out_x < -1e-3 {
                true => self.fold,
                false => self.edge,
            };
            // Where the halves meet, sharp: round by less than a pixel, it would only shimmer.
            if is_round { radius } else { 0. }
        };
        extrude(&outline, low, high, |side, out_x| match side > 0. {
            true => radius(round_high, out_x),
            false => radius(round_low, out_x),
        })
    }
}

/// A point of a surface and the way it faces.
pub type Ring = (Vec3, Vec3);

/// A point of an outline, across and up, and the way it faces.
pub type Edge = ((f32, f32), (f32, f32));

/// The surface of a flat solid with this outline, seen from its front as a clock goes, between two
/// depths: rings from its front around its edge to its back. `radius` says how round the edge is,
/// on the front (1) or the back (-1), and how much a point faces the left.
pub fn extrude(
    outline: &[Edge],
    low: f32,
    high: f32,
    radius: impl Fn(f32, f32) -> f32,
) -> Vec<Vec<Ring>> {
    const EDGE_STEPS: usize = 5;
    let ring = |side: f32, step: usize| {
        let (up, out) = (step as f32 / EDGE_STEPS as f32 * FRAC_PI_2).sin_cos();
        let face = match side > 0. {
            true => high,
            false => low,
        };
        (outline.iter())
            .map(|((px, py), (out_x, out_y))| {
                let radius = radius(side, *out_x);
                let inward = radius * (1. - out);
                let place = Vec3(
                    px - out_x * inward,
                    py - out_y * inward,
                    face - side * radius * (1. - up),
                );
                (place, Vec3(out_x * out, out_y * out, side * up))
            })
            .collect()
    };
    let front = (0..=EDGE_STEPS).rev().map(|step| ring(1., step));
    let back = (0..=EDGE_STEPS).map(|step| ring(-1., step));
    front.chain(back).collect()
}

/// Takes a few tens of milliseconds, so never on the main thread.
pub fn build(recipe: &Recipe) -> Case {
    let front = texture(&recipe.front);
    let back = recipe.back.as_deref().map(texture);
    // Some are kept lying down, as they are read.
    let spine = (recipe.spine.as_deref()).map(|image| texture(image).standing());
    let aspect = |texture: &Texture| texture.width as f32 / texture.height as f32;
    let wide = aspect(&front);
    let thick = (spine.as_ref().map(aspect)).filter(|thick| (0.02..=0.5).contains(thick));
    let tone = || {
        let [b, g, r] = front.tone().map(|part| part as u32);
        r << 16 | g << 8 | b
    };
    let (shape, plastic, clear) = (cases_of(recipe.system.as_deref()).iter().copied())
        .find(|(shape, ..)| fits(shape, wide, thick))
        .map(|(shape, plastic, clear)| match shape.kind {
            // Nothing is printed on its top, its bottom and its right but the colour of its front.
            Kind::Cardboard => (shape, tone(), clear),
            Kind::Keep | Kind::Jewel => (shape, plastic, clear),
        })
        .unwrap_or_else(|| {
            let height = CARDBOARD.height;
            let depth = thick.map_or(CARDBOARD.depth, |thick| thick * height);
            let shape = Shape {
                width: wide * height,
                depth,
                ..CARDBOARD
            };
            (shape, tone(), 0.)
        });
    let inside = inside_of(recipe.system.as_deref());
    let cut_out = |image: &Option<Arc<RenderImage>>| {
        let image = image.as_deref()?;
        let size = image.size(0);
        let pixels = image.as_bytes(0)?;
        Texture::cut_out(size.width.0 as u32, size.height.0 as u32, pixels)
    };
    let (label, label_back, inside_plastic) = match inside {
        Inside::Disc { .. } => (cut_out(&recipe.disc), None, [0.; 3]),
        Inside::Card { .. } | Inside::Umd { .. } => {
            let (plastic, label) = if let Inside::Card { plastic, .. } = inside {
                (plastic, cut_out(&recipe.cart_front))
            } else {
                // LaunchBox catalogues a UMD in its shell as a disc.
                (
                    0xe2e4e5,
                    cut_out(&recipe.cart_front).or_else(|| cut_out(&recipe.disc)),
                )
            };
            let back = cut_out(&recipe.cart_back);
            let tone = label
                .as_ref()
                .and_then(Texture::edge_tone)
                .or_else(|| back.as_ref().and_then(Texture::edge_tone));
            (label, back, tone.unwrap_or(bgr(plastic)))
        }
    };
    Case {
        model: Default::default(),
        system: recipe
            .system
            .as_deref()
            .unwrap_or_default()
            .trim()
            .to_ascii_uppercase(),
        shape: shape.scaled(1. / shape.height),
        plastic: bgr(plastic),
        clear,
        spine: spine.unwrap_or_else(|| front.margin()),
        back: back.unwrap_or_else(|| front.plain()),
        rims: front.rims(),
        paper: front.tone(),
        inside: inside.scaled(1. / shape.height),
        label,
        label_back,
        inside_plastic,
        front,
    }
}

/// Whether scans of these proportions are of what goes in a case. Many games of the PC came in large
/// boxes, and some of every system did.
fn fits(shape: &Shape, wide: f32, thick: Option<f32>) -> bool {
    /// How much a scan may be stretched to fill its place.
    const STRETCH: f32 = 1.1;
    let (width, height) = shape.front();
    let stretched = wide / (width / height);
    let is_slim = thick.is_none_or(|thick| thick < shape.depth / shape.spine_length() * 1.6);
    (1. / STRETCH..=STRETCH).contains(&stretched) && is_slim
}

fn texture(image: &RenderImage) -> Texture {
    let size = image.size(0);
    let pixels = image.as_bytes(0).unwrap_or_default();
    Texture::new(size.width.0 as u32, size.height.0 as u32, pixels)
}

#[cfg(test)]
pub(super) fn sample(system: &str) -> (Shape, Inside) {
    let (shape, ..) = cases_of(Some(system))[0];
    let scale = 1. / shape.height;
    (shape.scaled(scale), inside_of(Some(system)).scaled(scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_the_case_by_the_scans() {
        let case_of = |system| cases_of(Some(system))[0];
        let (blu_ray, ..) = case_of("ps4");
        // Bloodborne.
        assert!(fits(&blu_ray, 1531. / 1904., Some(55. / 640.)));
        let (keep, ..) = case_of("PC");
        assert!(fits(&keep, 0.705, None));
        // A large box, as tall for its width but much thicker.
        assert!(!fits(&keep, 0.705, Some(0.2)));
        assert!(!fits(&keep, 0.82, None));
        let (jewel, ..) = case_of("PS1");
        assert!(fits(&jewel, 1., Some(0.06)));
        assert!(cases_of(Some("VB")).is_empty());
        assert_eq!(cases_of(None)[0].0, KEEP);
    }

    /// The proportions of real scans of each: the front, and the spine as it was scanned standing.
    #[test]
    fn fits_the_scans_of_every_system() {
        for (system, wide, thick) in [
            ("NES", 0.73, 0.137),
            ("SNES", 1.433, 0.151),
            ("SNES", 1.368, 0.151),
            ("N64", 1.367, 0.248),
            ("GB", 1., 0.176),
            ("GBC", 1., 0.181),
            ("GBA", 1., 0.174),
            ("MD", 0.718, 0.172),
            ("DS", 1.118, 0.129),
            ("3DS", 1.121, 0.1),
            ("PSP", 0.583, 0.081),
            ("PSVITA", 0.789, 0.09),
            ("NS", 0.615, 0.061),
            ("PS1", 1.013, 0.046),
            ("DC", 1.007, 0.063),
            ("PS2", 0.708, 0.079),
            ("SAT", 0.593, 0.088),
            ("SAT", 1.01, 0.06),
        ] {
            let cases = cases_of(Some(system));
            let fit = cases
                .iter()
                .any(|(shape, ..)| fits(shape, wide, Some(thick)));
            assert!(fit, "{system} {wide}");
        }
    }

    #[test]
    fn lies_down_or_stands_as_it_was_sold() {
        let shape = |system| cases_of(Some(system))[0].0;
        for system in ["SNES", "N64", "DS", "3DS"] {
            assert!(shape(system).width > shape(system).height, "{system}");
        }
        for system in ["NES", "MD", "PS2", "PSP", "NS"] {
            assert!(shape(system).width < shape(system).height, "{system}");
        }
        assert_eq!(shape("SNES").spine, Spine::Top);
        assert_eq!(shape("N64").spine, Spine::Left);
        assert_eq!(shape("MD").kind, Kind::Keep);
        for system in ["NES", "SNES", "N64", "GB", "GBC", "GBA"] {
            assert_eq!(shape(system).kind, Kind::Cardboard, "{system}");
        }
    }

    /// A box lying down is wider than the case of its system would be for a front standing up.
    #[test]
    fn keeps_a_box_that_does_not_match_its_system_as_its_scans_say() {
        // A Japanese box of the Nintendo 64, standing.
        let (n64, ..) = cases_of(Some("N64"))[0];
        assert!(!fits(&n64, 0.72, None));
        // A spine of a box of the Super Nintendo much thicker than one.
        let (snes, ..) = cases_of(Some("SNES"))[0];
        assert!(!fits(&snes, 1.43, Some(0.4)));
    }

    /// Each corner at least as round as the edges that meet in it: else the flat of the front, set
    /// in from the edge, would cross itself, and show its back through the front.
    #[test]
    fn keeps_the_flat_of_its_sides_whole() {
        for shape in [
            KEEP, BLU_RAY, SWITCH, DS, MEGA_DRIVE, SATURN, JEWEL, CARDBOARD, NES, SNES, N64,
            GAME_BOY,
        ] {
            let z = shape.depth / 2.;
            for rings in [
                shape.rings(),
                shape.slab(-z, 0., true, false),
                shape.slab(0., z, false, true),
            ] {
                for flat in [&rings[0], &rings[rings.len() - 1]] {
                    let points: Vec<_> = flat.iter().map(|(place, _)| (place.0, place.1)).collect();
                    for index in 0..points.len() {
                        let [a, b, c] = [0, 1, 2].map(|step| points[(index + step) % points.len()]);
                        // As a clock goes, it only ever turns right, or goes straight on.
                        let turn = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0);
                        // Points of a corner as round as its edge are all in one place.
                        let noise = 1e-6 * shape.width * shape.height;
                        assert!(turn <= noise, "{shape:?} {index} {turn}");
                    }
                }
            }
        }
    }

    #[test]
    fn is_round_all_around() {
        for shape in [
            KEEP, BLU_RAY, SWITCH, DS, MEGA_DRIVE, SATURN, JEWEL, CARDBOARD, NES, SNES, N64,
            GAME_BOY,
        ] {
            let rings = shape.rings();
            let (x, y, z) = (shape.width / 2., shape.height / 2., shape.depth / 2.);
            for (place, facing) in rings.iter().flatten() {
                assert!(place.0.abs() <= x + 1e-3 && place.1.abs() <= y + 1e-3);
                assert!(place.2.abs() <= z + 1e-3);
                assert!((facing.dot(*facing) - 1.).abs() < 1e-3);
                assert!(facing.dot(*place) > 0.);
            }
        }
    }
}
