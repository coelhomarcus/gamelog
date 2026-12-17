//! What is printed on a side, in the BGRA of GPUI.

/// Points read for one pixel along each direction of a side that is seen at an angle.
const MAX_SAMPLES: u32 = 4;

/// An image, and the same one at half its size, at half of that and so on: one drawn much smaller
/// than it is would shimmer as it turned.
#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    levels: Vec<Level>,
}

#[derive(Debug, Clone, PartialEq)]
struct Level {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 4]>,
}

/// How to read a texture drawn at a given size.
#[derive(Debug, Clone)]
pub struct Reading<'a> {
    level: &'a Level,
    /// The points read for a pixel, as steps from its middle, in parts of the side.
    steps: Vec<(f32, f32)>,
}

impl Texture {
    /// Opaque: what is see-through in an image is black in print.
    pub fn new(width: u32, height: u32, bytes: &[u8]) -> Self {
        let mut pixels: Vec<_> = (bytes.as_chunks::<4>().0.iter())
            .map(|[b, g, r, a]| {
                let over = |part: u8| (u16::from(part) * u16::from(*a) / 255) as u8;
                [over(*b), over(*g), over(*r), 255]
            })
            .collect();
        pixels.resize((width * height) as usize, [0, 0, 0, 255]);
        Self::from_pixels(width, height, pixels)
    }

    /// A photograph of something on its own, as a disc or a cartridge: what is see-through around it
    /// is cut off, and what is left keeps how much it lets through, its colour taken by it already.
    /// None when nothing is left.
    pub fn cut_out(width: u32, height: u32, bytes: &[u8]) -> Option<Self> {
        /// Of 255: less is a shadow or a speck around it.
        const SOLID: u8 = 24;
        let pixels = bytes.as_chunks::<4>().0;
        if width == 0 || pixels.len() < (width * height) as usize {
            return None;
        }
        let at = |x: u32, y: u32| pixels[(y * width + x) as usize];
        let rows: Vec<u32> = (0..height)
            .filter(|&y| (0..width).any(|x| at(x, y)[3] > SOLID))
            .collect();
        let columns: Vec<u32> = (0..width)
            .filter(|&x| rows.iter().any(|&y| at(x, y)[3] > SOLID))
            .collect();
        let (&top, &bottom) = (rows.first()?, rows.last()?);
        let (&left, &right) = (columns.first()?, columns.last()?);
        let (wide, tall) = (right - left + 1, bottom - top + 1);
        let kept = (top..=bottom)
            .flat_map(|y| (left..=right).map(move |x| (x, y)))
            .map(|(x, y)| {
                let [b, g, r, a] = at(x, y);
                let over = |part: u8| (u16::from(part) * u16::from(a) / 255) as u8;
                [over(b), over(g), over(r), a]
            })
            .collect();
        Some(Self::from_pixels(wide, tall, kept))
    }

    /// The colour of what is solid along its edges: of a cartridge, its plastic, around its label.
    pub fn edge_tone(&self) -> Option<[f32; 3]> {
        let level = &self.levels[0];
        let band = (self.width.min(self.height) / 16).max(1);
        let mut sum = [0.; 3];
        let mut count = 0.;
        for y in 0..self.height {
            for x in 0..self.width {
                let is_edge =
                    x < band || y < band || x >= self.width - band || y >= self.height - band;
                let pixel = level.pixels[(y * self.width + x) as usize];
                if is_edge && pixel[3] > 230 {
                    for (total, part) in sum.iter_mut().zip(pixel) {
                        *total += f32::from(part);
                    }
                    count += 1.;
                }
            }
        }
        (count > 0.).then(|| sum.map(|total| total / count))
    }

    pub fn from_pixels(width: u32, height: u32, pixels: Vec<[u8; 4]>) -> Self {
        // One pixel stands for an image that came empty.
        let mut level = match pixels.len() as u32 == width * height && !pixels.is_empty() {
            true => Level {
                width,
                height,
                pixels,
            },
            false => Level {
                width: 1,
                height: 1,
                pixels: vec![[0, 0, 0, 255]],
            },
        };
        let (width, height) = (level.width, level.height);
        let mut levels = Vec::new();
        while level.width > 8 && level.height > 8 {
            let half = level.halved();
            levels.push(level);
            level = half;
        }
        levels.push(level);
        Self {
            width,
            height,
            levels,
        }
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        self.levels[0].pixels[(y * self.width + x) as usize]
    }

    /// On its feet, when it was kept lying down with its top on the left.
    pub fn standing(self) -> Self {
        if self.width <= self.height {
            return self;
        }
        let (width, height) = (self.height, self.width);
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| self.pixel(y, width - 1 - x))
            .collect();
        Self::from_pixels(width, height, pixels)
    }

    /// The colours along its left side, from top to bottom: what a spine nobody scanned is covered
    /// with, so that the front goes on around the fold.
    pub fn margin(&self) -> Self {
        let wide = (self.width / 40).max(1);
        let reach = (self.height / 40).max(1);
        let rows: Vec<[u32; 3]> = (0..self.height)
            .map(|y| {
                let mut sum = [0; 3];
                for x in 0..wide {
                    let pixel = self.pixel(x, y);
                    for (total, part) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(part);
                    }
                }
                sum.map(|total| total / wide)
            })
            .collect();
        let pixels = (0..self.height)
            .map(|y| {
                let near = &rows
                    [y.saturating_sub(reach) as usize..(y + reach + 1).min(self.height) as usize];
                let part = |channel: usize| {
                    let total: u32 = near.iter().map(|row| row[channel]).sum();
                    (total / near.len() as u32) as u8
                };
                [part(0), part(1), part(2), 255]
            })
            .collect();
        Self::from_pixels(1, self.height, pixels)
    }

    /// Of one colour, that of its left side: what a back nobody scanned is covered with.
    pub fn plain(&self) -> Self {
        let [b, g, r] = self.tone().map(|part| part as u8);
        Self::from_pixels(1, 1, vec![[b, g, r, 255]])
    }

    /// The colour of all of its left side, for what has nothing printed on it.
    pub fn tone(&self) -> [f32; 3] {
        let margin = self.margin();
        let mut sum = [0.; 3];
        for pixel in &margin.levels[0].pixels {
            for (total, part) in sum.iter_mut().zip(pixel) {
                *total += f32::from(*part);
            }
        }
        sum.map(|total| total / margin.height as f32)
    }

    /// The colours along its top, its bottom and its right side: what the sides of a box of
    /// cardboard that have nothing printed on them are covered with, so that the front goes on.
    pub fn rims(&self) -> [[f32; 3]; 3] {
        let (wide, tall) = (self.width, self.height);
        let (across, down) = ((wide / 40).max(1), (tall / 40).max(1));
        [
            self.average(0..wide, 0..down),
            self.average(0..wide, tall - down..tall),
            self.average(wide - across..wide, 0..tall),
        ]
    }

    fn average(&self, xs: std::ops::Range<u32>, ys: std::ops::Range<u32>) -> [f32; 3] {
        let mut sum = [0.; 3];
        let count = (xs.len() * ys.len()).max(1) as f32;
        for y in ys {
            for x in xs.clone() {
                for (total, part) in sum.iter_mut().zip(self.pixel(x, y)) {
                    *total += f32::from(part);
                }
            }
        }
        sum.map(|total| total / count)
    }

    /// For a side that takes this many pixels of the picture, across and down.
    pub fn reading(&self, across: f32, down: f32) -> Reading<'_> {
        let shown = (across.max(1.), down.max(1.));
        let times = (self.width as f32 / shown.0).min(self.height as f32 / shown.1);
        let level = (times.max(1.).log2() as usize).min(self.levels.len() - 1);
        let level = &self.levels[level];
        let steps = |size: u32, shown: f32| {
            let count = ((size as f32 / shown).round() as u32).clamp(1, MAX_SAMPLES);
            (0..count).map(move |step| ((step as f32 + 0.5) / count as f32 - 0.5) / shown)
        };
        Reading {
            level,
            steps: steps(level.height, shown.1)
                .flat_map(|dv| steps(level.width, shown.0).map(move |du| (du, dv)))
                .collect(),
        }
    }
}

impl Level {
    fn halved(&self) -> Self {
        let (width, height) = (self.width / 2, self.height / 2);
        let pixel = |x: u32, y: u32| self.pixels[(y * self.width + x) as usize];
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x * 2, y * 2)))
            .map(|(x, y)| {
                let four = [
                    pixel(x, y),
                    pixel(x + 1, y),
                    pixel(x, y + 1),
                    pixel(x + 1, y + 1),
                ];
                std::array::from_fn(|channel| {
                    let sum: u16 = four.iter().map(|pixel| u16::from(pixel[channel])).sum();
                    ((sum + 2) / 4) as u8
                })
            })
            .collect();
        Self {
            width,
            height,
            pixels,
        }
    }

    /// The colour at a point, from 0 to 1 each way, between those of the pixels around it, and how
    /// solid it is.
    fn at(&self, u: f32, v: f32) -> [f32; 4] {
        let place = |part: f32, size: u32| {
            let last = (size - 1) as f32;
            let place = (part * size as f32 - 0.5).clamp(0., last);
            let first = place as u32;
            let next = (first + 1).min(size - 1);
            (first, next, place - first as f32)
        };
        let (left, right, across) = place(u, self.width);
        let (top, bottom, down) = place(v, self.height);
        let pixel = |x: u32, y: u32| self.pixels[(y * self.width + x) as usize];
        let (a, b) = (pixel(left, top), pixel(right, top));
        let (c, d) = (pixel(left, bottom), pixel(right, bottom));
        let weights = [
            (1. - across) * (1. - down),
            across * (1. - down),
            (1. - across) * down,
            across * down,
        ];
        std::array::from_fn(|channel| {
            f32::from(a[channel]) * weights[0]
                + f32::from(b[channel]) * weights[1]
                + f32::from(c[channel]) * weights[2]
                + f32::from(d[channel]) * weights[3]
        })
    }
}

impl Reading<'_> {
    pub fn at(&self, u: f32, v: f32) -> [f32; 3] {
        let [b, g, r, _] = self.solid_at(u, v);
        [b, g, r]
    }

    /// The colour, with what is behind it already taken out, and how solid it is from 0 to 255.
    pub fn solid_at(&self, u: f32, v: f32) -> [f32; 4] {
        let mut colour = [0.; 4];
        for (du, dv) in &self.steps {
            for (total, part) in colour.iter_mut().zip(self.level.at(u + du, v + dv)) {
                *total += part;
            }
        }
        colour.map(|total| total / self.steps.len() as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [0, 0, 200, 255];
    const BLUE: [u8; 4] = [200, 0, 0, 255];

    #[test]
    fn stands_up_with_its_left_at_the_top() {
        let lying = Texture::from_pixels(2, 1, vec![RED, BLUE]);
        let standing = lying.standing();
        assert_eq!((standing.width, standing.height), (1, 2));
        assert_eq!(standing.pixel(0, 0), RED);
        assert_eq!(standing.pixel(0, 1), BLUE);
    }

    #[test]
    fn reads_a_smaller_copy_when_drawn_small() {
        let pixels = (0..64 * 64).map(|at| [RED, BLUE][at % 2]).collect();
        let texture = Texture::from_pixels(64, 64, pixels);
        assert_eq!(texture.reading(64., 64.).at(0.5 / 64., 0.5), [0., 0., 200.]);
        let blended = texture.reading(16., 16.).at(0.5, 0.5);
        assert!((blended[0] - 100.).abs() < 2. && (blended[2] - 100.).abs() < 2.);
    }

    #[test]
    fn goes_on_with_the_colours_of_its_left_side() {
        let pixels = (0..80 * 80)
            .map(|at| match (at % 80 < 4, at < 80 * 40) {
                (false, _) => [0, 255, 0, 255],
                (true, true) => RED,
                (true, false) => BLUE,
            })
            .collect();
        let margin = Texture::from_pixels(80, 80, pixels).margin();
        assert_eq!((margin.width, margin.height), (1, 80));
        assert_eq!(margin.pixel(0, 0), RED);
        assert_eq!(margin.pixel(0, 79), BLUE);
    }

    #[test]
    fn takes_the_colours_of_its_edges() {
        // Red at the top, blue at the bottom, green on the right.
        let pixels = (0..40 * 40)
            .map(|at| match (at % 40, at / 40) {
                (39, _) => [0, 200, 0, 255],
                (_, 0) => RED,
                (_, 39) => BLUE,
                _ => [0; 4],
            })
            .collect();
        let [top, bottom, right] = Texture::from_pixels(40, 40, pixels).rims();
        assert!(top[2] > 190. && top[0] < 10., "{top:?}");
        assert!(bottom[0] > 190. && bottom[2] < 10., "{bottom:?}");
        assert!(right[1] > 190., "{right:?}");
    }

    #[test]
    fn cuts_out_what_is_around_a_photograph() {
        // A blue square in the middle of nothing, half see-through on its right.
        let mut bytes = vec![0; 6 * 6 * 4];
        for y in 2..4 {
            for x in 1..4 {
                let start = (y * 6 + x) * 4;
                let alpha = if x == 3 { 128 } else { 255 };
                bytes[start..start + 4].copy_from_slice(&[200, 0, 0, alpha]);
            }
        }
        let cut = Texture::cut_out(6, 6, &bytes).unwrap();
        assert_eq!((cut.width, cut.height), (3, 2));
        assert_eq!(cut.pixel(0, 0), [200, 0, 0, 255]);
        assert_eq!(cut.pixel(2, 1), [100, 0, 0, 128]);
        assert_eq!(cut.edge_tone(), Some([200., 0., 0.]));
        assert!(Texture::cut_out(6, 6, &[0; 6 * 6 * 4]).is_none());
        assert!(Texture::cut_out(6, 6, &[255; 4]).is_none());
    }

    #[test]
    fn survives_an_empty_image() {
        let texture = Texture::new(0, 0, &[]);
        assert_eq!(texture.reading(10., 10.).at(0.5, 0.5), [0.; 3]);
    }
}
