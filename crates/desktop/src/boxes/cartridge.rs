//! Convex mouldings in the cartridge's own frame. Coordinates on a shell are
//! fractions of its width from the left and height from the top, label up.
//! Depth goes from -0.5 at the rear to 0.5 on the label. Keeping one origin
//! preserves continuous scan coordinates and a single axis during inspection.

use super::{
    case::{Case, extrude},
    parts::{Look, Part, Placed, block, inside_size},
    solid::Vec3,
};

pub(super) fn assemble(parts: &mut Vec<Part>, case: &Case, placed: Placed) {
    let (w, h, d) = inside_size(case);
    let mut shell = Shell {
        parts,
        placed,
        w,
        h,
        d,
    };
    match case.system.as_str() {
        "PSVITA" => shell.vita(),
        "NS" | "NS2" => shell.switch(),
        "DS" | "3DS" => shell.ds(case.system == "3DS"),
        system => shell.pak(system),
    }
}

struct Shell<'a> {
    parts: &'a mut Vec<Part>,
    placed: Placed,
    w: f32,
    h: f32,
    d: f32,
}

impl Shell<'_> {
    fn slab(&mut self, look: Look, [l, t, r, b]: [f32; 4], [low, high]: [f32; 2], radius: f32) {
        let size = Vec3((r - l) * self.w, (b - t) * self.h, (high - low) * self.d);
        let centre = Vec3(
            (l + r - 1.) * self.w / 2.,
            (1. - t - b) * self.h / 2.,
            (low + high) * self.d / 2.,
        );
        let bevel = (self.w * radius).min(0.48 * size.0.min(size.1).min(size.2));
        self.parts
            .push(block(look, self.placed, centre, size, bevel));
    }

    fn body(&mut self, rect: [f32; 4]) {
        self.slab(Look::Card, rect, [-0.5, 0.5], 0.006);
    }

    // Duplicate the normal at a hard corner, so broad faces don't pick up
    // the lighting of the chamfer. The polygon is clockwise as seen in front.
    fn profile(&mut self, points: &[(f32, f32)], depth: [f32; 2]) {
        let mut outline = Vec::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            let (u, v) = points[(i + 1) % points.len()];
            let (dx, dy) = ((u - x) * self.w, (v - y) * self.h);
            let len = dx.hypot(dy);
            let normal = (dy / len, dx / len);
            for (a, b) in [(x, y), (u, v)] {
                outline.push((((a - 0.5) * self.w, (0.5 - b) * self.h), normal));
            }
        }
        let rings = extrude(&outline, depth[0] * self.d, depth[1] * self.d, |_, _| 0.);
        self.parts.push(Part {
            look: Look::Card,
            rings,
            placed: self.placed,
        });
    }

    fn crown(&mut self, rise: f32, base: f32) {
        let mut outline = vec![];
        for i in 0..=32 {
            let x = i as f32 / 16. - 1.;
            let slope = 4. * x * rise * self.h / self.w;
            let len = slope.hypot(1.);
            outline.push((
                (x * self.w / 2., (0.5 - rise * x * x) * self.h),
                (slope / len, 1. / len),
            ));
        }
        let y = (0.5 - base) * self.h;
        for (x, v, n) in [
            (0.5, rise, 1.),
            (0.5, base, 1.),
            (-0.5, base, -1.),
            (-0.5, rise, -1.),
        ] {
            let p = (x * self.w, (0.5 - v) * self.h);
            if v == base && n < 0. {
                outline.push(((p.0, y), (0., -1.)));
            }
            outline.push((p, (n, 0.)));
            if v == base && n > 0. {
                outline.push(((p.0, y), (0., -1.)));
            }
        }
        let rings = extrude(&outline, -self.d / 2., self.d / 2., |_, _| 0.004 * self.w);
        self.parts.push(Part {
            look: Look::Card,
            rings,
            placed: self.placed,
        });
    }

    // The Vita card has an arched crown, a bevel on the left foot and two
    // unequal guide channels at the rear. Its ten contacts share one opening.
    fn vita(&mut self) {
        self.crown(0.061, 0.56);
        self.profile(
            &[
                (0.066, 0.51),
                (1., 0.51),
                (1., 1.),
                (0.105, 1.),
                (0.066, 0.96),
            ],
            [-0.15, 0.5],
        );
        // A stepped recess, with a narrower opening on the label face.
        self.slab(Look::Card, [0.039, 0.54, 0.114, 0.635], [-0.15, 0.5], 0.004);
        self.profile(
            &[(0., 0.635), (0.087, 0.635), (0.087, 0.987), (0., 0.9)],
            [-0.15, 0.5],
        );
        self.body([0., 0.61, 0.082, 0.65]);
        self.body([0.954, 0.515, 1., 0.585]);
        self.body([0.96, 0.625, 1., 1.]);
        self.slab(Look::Card, [0.113, 0.51, 0.902, 0.789], [-0.5, 0.], 0.006);
        for x in [0.113, 0.824] {
            self.slab(Look::Rail, [x, 0.63, x + 0.063, 1.], [-0.5, 0.], 0.008);
        }
        self.slab(
            Look::Board,
            [0.17, 0.782, 0.83, 0.982],
            [-0.36, -0.12],
            0.002,
        );
    }

    fn switch(&mut self) {
        self.slab(Look::Card, [0., 0., 1., 0.44], [-0.5, 0.5], 0.055);
        self.slab(Look::Card, [0., 0.28, 0.978, 0.957], [-0.08, 0.5], 0.015);
        self.slab(Look::Card, [0.931, 0.275, 1., 0.94], [0.08, 0.5], 0.008);
        self.profile(
            &[
                (0., 0.899),
                (1., 0.899),
                (1., 0.949),
                (0.935, 1.),
                (0.065, 1.),
                (0., 0.949),
            ],
            [-0.08, 0.5],
        );
        self.body([0., 0.39, 0.087, 0.966]);
        self.body([0.906, 0.305, 1., 0.703]);
        self.body([0.906, 0.818, 1., 0.919]);
        self.slab(
            Look::Board,
            [0.078, 0.404, 0.912, 0.973],
            [-0.256, -0.055],
            0.006,
        );
        // Five protected windows, with a wider outer channel.
        for x in [0.077, 0.295, 0.449, 0.603, 0.757, 0.911] {
            self.slab(
                Look::Rail,
                [x - 0.016, 0.388, x + 0.016, 0.992],
                [-0.5, 0.],
                0.01,
            );
        }
    }

    fn ds(&mut self, three: bool) {
        let r = if three { 0.93 } else { 1. };
        self.slab(Look::Card, [0., 0., r, 0.54], [-0.5, 0.5], 0.031);
        if three {
            self.body([0.88, 0., 1., 0.19]);
        }
        self.profile(
            &[
                (0.035, 0.38),
                (r, 0.38),
                (r, 1.),
                (0.066, 1.),
                (0.035, 0.959),
            ],
            [-0.065, 0.5],
        );
        self.body([0., 0.42, 0.076, 0.55]);
        self.body([0., 0.63, 0.063, 0.92]);
        self.slab(Look::Card, [0.035, 0.48, r, 0.70], [-0.5, 0.], 0.006);
        self.slab(Look::Card, [0.045, 0.68, 0.114, 0.947], [-0.5, 0.], 0.009);
        self.slab(Look::Card, [r - 0.066, 0.64, r, 1.], [-0.5, 0.], 0.006);
        self.slab(
            Look::Board,
            [0.109, 0.68, r - 0.059, 0.963],
            [-0.25, -0.05],
            0.003,
        );
        for i in 0..=17 {
            let x = 0.11 + (r - 0.17) * i as f32 / 17.;
            self.slab(
                Look::Rail,
                [x - 0.0055, 0.69, x + 0.0055, 0.988],
                [-0.5, 0.],
                0.004,
            );
        }
    }

    // The connector is an open slot. Two lips and end stops surround a
    // thinner circuit board, set back from the edge of the housing.
    fn pak(&mut self, system: &str) {
        let (edge, start, board) = match system {
            "NES" => (0.056, 0.814, 0.11),
            "SNES" => (0., 0.835, 0.124),
            "N64" => (0., 0.825, 0.135),
            "MD" => (0.061, 0.805, 0.103),
            "GB" | "GBC" => (0., 0.854, 0.058),
            _ => (0.03, 0.76, 0.058),
        };
        match system {
            "N64" => self.crown(0.149, start),
            "NES" => {
                self.body([0., 0., 1., start]);
                self.body([edge, 0.78, 1. - edge, 0.862]);
            }
            "SNES" => {
                self.body([0., 0.039, 1., start]);
                self.body([0.167, 0., 0.833, 0.18]);
            }
            "MD" => {
                self.slab(Look::Card, [0., 0., 1., 0.5], [-0.5, 0.5], 0.045);
                self.body([edge, 0.39, 1. - edge, start]);
            }
            "GB" => {
                self.body([0., 0., 0.875, 0.197]);
                self.body([0., 0.081, 1., start]);
            }
            "GBC" => {
                self.body([0., 0.035, 1., start]);
                self.slab(Look::Card, [0.012, 0., 0.988, 0.22], [-0.5, 0.5], 0.027);
            }
            _ => {
                self.body([edge, 0.096, 1. - edge, start]);
                self.slab(Look::Card, [0., 0., 1., 0.20], [-0.5, 0.5], 0.036);
            }
        }
        // Ribs catch light at a grazing angle even on a cart with no scan.
        match system {
            "NES" => {
                for i in 0..23 {
                    let y = 0.083 + i as f32 * 0.036;
                    self.slab(
                        Look::Card,
                        [0.168, y, 0.338, y + 0.017],
                        [0.485, 0.53],
                        0.003,
                    );
                }
            }
            "GB" | "GBC" => {
                for x in [0.008, 0.91] {
                    for i in 0..5 {
                        let y = 0.103 + i as f32 * 0.032;
                        self.slab(
                            Look::Card,
                            [x, y, x + 0.082, y + 0.017],
                            [0.484, 0.533],
                            0.003,
                        );
                    }
                }
            }
            "SNES" => {
                for x in [0.159, 0.805] {
                    self.slab(
                        Look::Card,
                        [x, 0.04, x + 0.036, 0.989],
                        [0.481, 0.546],
                        0.009,
                    );
                }
            }
            "N64" => {
                for x in [0.075, 0.87] {
                    self.slab(
                        Look::Card,
                        [x, 0.546, x + 0.055, 0.998],
                        [0.492, 0.522],
                        0.006,
                    );
                }
            }
            _ => {}
        }
        let lip = if matches!(system, "GB" | "GBC" | "GBA") {
            0.26
        } else {
            0.32
        };
        let end = if system == "N64" { 0.064 } else { edge };
        self.slab(
            Look::Card,
            [edge, start - 0.035, 1. - edge, 1.],
            [lip, 0.5],
            0.006,
        );
        self.slab(
            Look::Card,
            [end, start - 0.035, 1. - end, 1.],
            [-0.5, -lip],
            0.006,
        );
        for x in [edge, 1. - board + 0.011] {
            let rear = if system == "N64" { -0.12 } else { -0.5 };
            self.slab(
                Look::Card,
                [x, start - 0.032, x + board - edge - 0.011, 1.],
                [rear, 0.5],
                0.005,
            );
        }
        let half = if lip < 0.3 { 0.065 } else { 0.035 };
        self.slab(
            Look::Board,
            [board, start - 0.012, 1. - board, 0.98],
            [-half, half],
            0.0015,
        );
    }
}
