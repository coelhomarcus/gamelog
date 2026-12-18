//! The colour that stands out in a picture, to tint the page it leads.
//!
//! Not the average, which is mud for most art, but the hue that the most vivid pixels share: dark,
//! washed out and nearly white ones count for little or nothing. The colour that comes out is brought
//! to one lightness and a moderate saturation, so that whatever the art, it reads the same over the
//! dark glass of the themes.

/// Hues are counted in bins this wide, in degrees.
const BIN: f32 = 15.;
const BINS: usize = (360. / BIN) as usize;
/// Pixels darker or lighter than this, or greyer, say nothing of the colour of the art.
const DARKEST: f32 = 0.1;
const LIGHTEST: f32 = 0.92;
const GREYEST: f32 = 0.18;
/// Of the weight a picture could have, the least its leading hue needs to count: below it the art
/// is grey, black or white, and the page keeps the colours of the theme.
const LEAST_SHARE: f32 = 0.04;
/// What the colour is brought to.
const SATURATION: (f32, f32) = (0.35, 0.7);
const LIGHTNESS: f32 = 0.62;

/// The colour of a picture in GPUI's order of channels, blue first, four bytes a pixel.
pub(super) fn of_bgra(pixels: &[u8]) -> Option<u32> {
    let mut bins = [(0f32, [0f32; 3]); BINS];
    let mut count = 0usize;
    for pixel in pixels.as_chunks::<4>().0 {
        let [blue, green, red, alpha] = [pixel[0], pixel[1], pixel[2], pixel[3]];
        if alpha < 128 {
            continue;
        }
        count += 1;
        let rgb = [red, green, blue].map(|channel| f32::from(channel) / 255.);
        let (hue, saturation, lightness) = hsl(rgb);
        if !(DARKEST..=LIGHTEST).contains(&lightness) || saturation < GREYEST {
            continue;
        }
        // Vivid colours of middle lightness weigh the most.
        let weight = saturation * (1. - (2. * lightness - 1.).abs());
        let bin = &mut bins[((hue / BIN) as usize).min(BINS - 1)];
        bin.0 += weight;
        for (sum, channel) in bin.1.iter_mut().zip(rgb) {
            *sum += channel * weight;
        }
    }
    // A hue split over the edge of two bins still wins: each bin counts with its neighbours, and the
    // colour is that of the three together.
    let around = |index: usize| [(index + BINS - 1) % BINS, index, (index + 1) % BINS];
    let lead = (0..BINS).max_by(|&a, &b| {
        let weigh = |index| around(index).iter().map(|&n| bins[n].0).sum::<f32>();
        weigh(a).total_cmp(&weigh(b))
    })?;
    let (weight, sums) = around(lead)
        .iter()
        .fold((0., [0.; 3]), |(weight, sums), &n| {
            let (more, add) = bins[n];
            (weight + more, [0, 1, 2].map(|c| sums[c] + add[c]))
        });
    if count == 0 || weight < count as f32 * LEAST_SHARE {
        return None;
    }
    let (hue, saturation, _) = hsl(sums.map(|sum| sum / weight));
    let saturation = saturation.clamp(SATURATION.0, SATURATION.1);
    let [red, green, blue] = rgb(hue, saturation, LIGHTNESS).map(|c| (c * 255.).round() as u32);
    Some((red << 16) | (green << 8) | blue)
}

/// Hue in degrees, saturation and lightness from 0 to 1.
fn hsl([red, green, blue]: [f32; 3]) -> (f32, f32, f32) {
    let high = red.max(green).max(blue);
    let low = red.min(green).min(blue);
    let lightness = (high + low) / 2.;
    let chroma = high - low;
    if chroma <= f32::EPSILON {
        return (0., 0., lightness);
    }
    let saturation = chroma / (1. - (2. * lightness - 1.).abs());
    let hue = if high == red {
        ((green - blue) / chroma).rem_euclid(6.)
    } else if high == green {
        (blue - red) / chroma + 2.
    } else {
        (red - green) / chroma + 4.
    };
    (hue * 60., saturation.min(1.), lightness)
}

fn rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let chroma = (1. - (2. * lightness - 1.).abs()) * saturation;
    let side = chroma * (1. - ((hue / 60.).rem_euclid(2.) - 1.).abs());
    let [red, green, blue] = match (hue / 60.) as u32 {
        0 => [chroma, side, 0.],
        1 => [side, chroma, 0.],
        2 => [0., chroma, side],
        3 => [0., side, chroma],
        4 => [side, 0., chroma],
        _ => [chroma, 0., side],
    };
    let low = lightness - chroma / 2.;
    [red + low, green + low, blue + low]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of `pixels` pixels of each colour, given as red, green and blue.
    fn picture(parts: &[(u32, [u8; 3])]) -> Vec<u8> {
        parts
            .iter()
            .flat_map(|&(pixels, [red, green, blue])| {
                std::iter::repeat_n([blue, green, red, 255], pixels as usize)
            })
            .flatten()
            .collect()
    }

    fn hue_of(colour: u32) -> f32 {
        let rgb = [16, 8, 0].map(|shift| ((colour >> shift) & 255) as f32 / 255.);
        hsl(rgb).0
    }

    #[test]
    fn finds_the_vivid_colour_among_dark_and_grey_pixels() {
        // Mostly black and grey, with a red that is what the eye sees.
        let art = picture(&[
            (600, [5, 5, 5]),
            (300, [128, 128, 128]),
            (100, [200, 30, 40]),
        ]);
        let colour = of_bgra(&art).unwrap();
        let hue = hue_of(colour);
        assert!(!(15.0..=345.0).contains(&hue), "hue {hue} is not red");
    }

    #[test]
    fn brings_every_colour_to_the_same_lightness() {
        for tone in [[10, 40, 160], [255, 240, 120], [20, 90, 30]] {
            let colour = of_bgra(&picture(&[(10, tone)])).unwrap();
            let rgb = [16, 8, 0].map(|shift| ((colour >> shift) & 255) as f32 / 255.);
            let (_, saturation, lightness) = hsl(rgb);
            assert!((lightness - LIGHTNESS).abs() < 0.01, "{colour:06x}");
            assert!(saturation <= SATURATION.1 + 0.01, "{colour:06x}");
        }
    }

    #[test]
    fn grey_or_empty_art_has_no_colour() {
        assert_eq!(
            of_bgra(&picture(&[(100, [90, 90, 92]), (100, [250, 250, 250])])),
            None
        );
        assert_eq!(
            of_bgra(&picture(&[(1000, [0, 0, 0]), (5, [255, 0, 0])])),
            None
        );
        assert_eq!(of_bgra(&[]), None);
        // Transparent pixels are not looked at.
        assert_eq!(of_bgra(&[0, 0, 255, 0]), None);
    }

    #[test]
    fn hue_survives_the_round_trip() {
        for hue in [0., 50., 130., 200., 290., 350.] {
            let (back, _, _) = hsl(rgb(hue, 0.6, 0.5));
            assert!((back - hue).abs() < 0.5, "{hue} came back as {back}");
        }
    }
}
