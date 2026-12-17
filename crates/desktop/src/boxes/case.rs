//! What a game was sold in: the plastic case of its system, the jewel case of a CD or a box of
//! cardboard, and the scans of what is printed on it.

use std::{f32::consts::FRAC_PI_2, sync::Arc};

use gpui_kit::RenderImage;

use super::{solid::Vec3, texture::Texture};

/// The scans of a box.
#[derive(Clone)]
pub struct Recipe {
    pub front: Arc<RenderImage>,
    pub spine: Option<Arc<RenderImage>>,
    pub back: Option<Arc<RenderImage>>,
    /// What it was sold for. A code of `systems::SYSTEMS`.
    pub system: Option<String>,
}

impl PartialEq for Recipe {
    fn eq(&self, other: &Self) -> bool {
        let images = |recipe: &Self| {
            let others = [&recipe.spine, &recipe.back];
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
}

/// A case with what is printed on it, one unit tall.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub shape: Shape,
    pub plastic: [f32; 3],
    /// How much light goes through the plastic: 0 for one that is black.
    pub clear: f32,
    pub front: Texture,
    /// On the left of the front.
    pub spine: Texture,
    pub back: Texture,
}

const KEEP: Shape = Shape {
    kind: Kind::Keep,
    width: 135.,
    height: 190.,
    depth: 14.5,
    margin: 3.2,
    lip: 2.6,
    corner: 3.,
    heel: 1.4,
    edge: 1.1,
    fold: 2.2,
    hinge: 0.,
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
const DS: Shape = Shape {
    width: 135.,
    height: 122.,
    depth: 18.,
    margin: 3.,
    ..BLU_RAY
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
};
/// As tall as a DVD, and as wide and deep as its scans say.
const CARDBOARD: Shape = Shape {
    kind: Kind::Cardboard,
    width: 135.,
    height: 190.,
    depth: 30.,
    margin: 0.,
    lip: 0.,
    corner: 0.5,
    heel: 0.5,
    edge: 0.6,
    fold: 0.6,
    hinge: 0.,
};

/// The case the games of a system came in, its colour and how clear it is. `None` for those that
/// came in cardboard.
fn case_of(system: Option<&str>) -> Option<(Shape, u32, f32)> {
    let system = system.map(|system| system.trim().to_uppercase());
    Some(match system.as_deref() {
        None | Some("PC" | "PS2" | "GC" | "XBOX") => (KEEP, 0x232529, 0.),
        Some("X360") => (KEEP, 0x6fae2e, 0.5),
        Some("WII") => (KEEP, 0xeceef0, 0.1),
        Some("WIIU") => (KEEP, 0x2aa5dc, 0.5),
        Some("PS5") => (BLU_RAY, 0x2f62c4, 0.6),
        Some("PS4") => (BLU_RAY, 0x0d4bb0, 0.6),
        Some("PS3") => (BLU_RAY, 0xb4bdc6, 0.8),
        Some("XONE" | "XSX") => (BLU_RAY, 0x1a8a1a, 0.5),
        Some("NS") => (SWITCH, 0xc6cbd1, 0.8),
        Some("NS2") => (SWITCH, 0xc7141f, 0.5),
        Some("PSP") => (PSP, 0xc9ced4, 0.8),
        Some("PSVITA") => (VITA, 0x1b62c0, 0.6),
        Some("DS") => (DS, 0x232529, 0.),
        Some("3DS") => (DS, 0xe4e7ea, 0.2),
        Some("PS1" | "DC" | "SAT") => (JEWEL, 0x1d1e21, 0.),
        _ => return None,
    })
}

impl Shape {
    /// What half of a fold adds to each side of the paper, for it goes around and not across.
    pub fn half_fold(&self) -> f32 {
        self.fold * FRAC_PI_2 / 2.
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
        }
    }

    /// The surface, as rings that go around the case from its front to its back. Each point is a
    /// place and the way it faces, and a ring starts where it ends.
    pub fn rings(&self) -> Vec<Vec<(Vec3, Vec3)>> {
        const CORNER_STEPS: usize = 6;
        const EDGE_STEPS: usize = 5;
        let (x, y, z) = (self.width / 2., self.height / 2., self.depth / 2.);
        // From the corner at the top of the side that opens, as a clock goes.
        let corners = [
            (x, y, self.corner, 0.),
            (x, -y, self.corner, 1.),
            (-x, -y, self.heel, 2.),
            (-x, y, self.heel, 3.),
        ];
        let outline: Vec<_> = (corners.into_iter())
            .flat_map(|(cx, cy, radius, quarter)| {
                let middle = (cx - cx.signum() * radius, cy - cy.signum() * radius);
                (0..=CORNER_STEPS).map(move |step| {
                    let turned = (quarter + step as f32 / CORNER_STEPS as f32) * FRAC_PI_2;
                    let (out_x, out_y) = turned.sin_cos();
                    let at = (middle.0 + out_x * radius, middle.1 + out_y * radius);
                    (at, (out_x, out_y))
                })
            })
            .collect();
        let ring = |side: f32, step: usize| {
            let (up, out) = (step as f32 / EDGE_STEPS as f32 * FRAC_PI_2).sin_cos();
            (outline.iter())
                .map(|((px, py), (out_x, out_y))| {
                    // The fold is rounder, and becomes the other edges along the corners.
                    let by_spine = (-out_x).max(0.).powi(2);
                    let radius = self.edge + (self.fold - self.edge) * by_spine;
                    let inward = radius * (1. - out);
                    let place = Vec3(
                        px - out_x * inward,
                        py - out_y * inward,
                        side * (z - radius * (1. - up)),
                    );
                    (place, Vec3(out_x * out, out_y * out, side * up))
                })
                .collect()
        };
        let front = (0..=EDGE_STEPS).rev().map(|step| ring(1., step));
        let back = (0..=EDGE_STEPS).map(|step| ring(-1., step));
        front.chain(back).collect()
    }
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
    let (shape, plastic, clear) = (case_of(recipe.system.as_deref()))
        .filter(|(shape, ..)| fits(shape, wide, thick))
        .unwrap_or_else(|| {
            let height = CARDBOARD.height;
            let depth = thick.map_or(CARDBOARD.depth, |thick| thick * height);
            let shape = Shape {
                width: wide * height,
                depth,
                ..CARDBOARD
            };
            let [b, g, r] = front.tone().map(|part| part as u32);
            (shape, r << 16 | g << 8 | b, 0.)
        });
    let [_, r, g, b] = plastic.to_be_bytes();
    Case {
        shape: shape.scaled(1. / shape.height),
        plastic: [b, g, r].map(f32::from),
        clear,
        spine: spine.unwrap_or_else(|| front.margin()),
        back: back.unwrap_or_else(|| front.plain()),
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
    let is_slim = thick.is_none_or(|thick| thick < shape.depth / height * 1.6);
    (1. / STRETCH..=STRETCH).contains(&stretched) && is_slim
}

fn texture(image: &RenderImage) -> Texture {
    let size = image.size(0);
    let pixels = image.as_bytes(0).unwrap_or_default();
    Texture::new(size.width.0 as u32, size.height.0 as u32, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_the_case_by_the_scans() {
        let (blu_ray, ..) = case_of(Some("ps4")).unwrap();
        // Bloodborne.
        assert!(fits(&blu_ray, 1531. / 1904., Some(55. / 640.)));
        let (keep, ..) = case_of(Some("PC")).unwrap();
        assert!(fits(&keep, 0.705, None));
        // A large box, as tall for its width but much thicker.
        assert!(!fits(&keep, 0.705, Some(0.2)));
        assert!(!fits(&keep, 0.82, None));
        let (jewel, ..) = case_of(Some("PS1")).unwrap();
        assert!(fits(&jewel, 1., Some(0.06)));
        assert!(case_of(Some("N64")).is_none());
    }

    #[test]
    fn is_round_all_around() {
        for shape in [KEEP, BLU_RAY, SWITCH, JEWEL, CARDBOARD] {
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
