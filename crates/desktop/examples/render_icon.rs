//! Renders the logo into `assets/icon.ico`, at every size Windows asks for.
//! It is pixel art, sharp only when each of its pixels takes a whole number of those of the screen.
//! So there are two drawings: `logo.svg`, of 16 pixels, and `logo_24.svg` for the sizes between.
//! Run it after changing the logo: `cargo run -p uroboros-desktop --example render_icon`.

use std::{fs, path::Path};

use image::{
    ExtendedColorType,
    codecs::ico::{IcoEncoder, IcoFrame},
};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Tree},
};

const SIZES: [u32; 8] = [16, 20, 24, 32, 48, 64, 128, 256];

fn load(path: &Path) -> Tree {
    let svg = fs::read(path).expect("the logo is readable");
    Tree::from_data(&svg, &Options::default()).expect("the logo is valid")
}

fn main() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let logo = load(&assets.join("logo.svg"));
    let logo_24 = load(&assets.join("logo_24.svg"));
    let frames: Vec<IcoFrame> = SIZES
        .iter()
        .map(|&size| {
            let mut pixmap = Pixmap::new(size, size).expect("size is not zero");
            let (tree, transform) = match size {
                // The one of 24 without the outer two pixels, which are only background.
                20 => (&logo_24, Transform::from_translate(-2., -2.)),
                24 => (&logo_24, Transform::identity()),
                _ => {
                    let scale = size as f32 / logo.size().width();
                    (&logo, Transform::from_scale(scale, scale))
                }
            };
            resvg::render(tree, transform, &mut pixmap.as_mut());
            let pixels: Vec<u8> = pixmap
                .pixels()
                .iter()
                .flat_map(|pixel| {
                    let color = pixel.demultiply();
                    [color.red(), color.green(), color.blue(), color.alpha()]
                })
                .collect();
            IcoFrame::as_png(&pixels, size, size, ExtendedColorType::Rgba8)
                .expect("frame is encodable")
        })
        .collect();
    let file = fs::File::create(assets.join("icon.ico")).expect("icon.ico is writable");
    IcoEncoder::new(file)
        .encode_images(&frames)
        .expect("icon.ico is encodable");
}
