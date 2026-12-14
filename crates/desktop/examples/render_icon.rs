//! Renders `assets/logo.svg` into `assets/icon.ico`, at every size Windows asks for.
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

fn main() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let svg = fs::read(assets.join("logo.svg")).expect("logo.svg is readable");
    let tree = Tree::from_data(&svg, &Options::default()).expect("logo.svg is valid");
    let frames: Vec<IcoFrame> = SIZES
        .iter()
        .map(|&size| {
            let mut pixmap = Pixmap::new(size, size).expect("size is not zero");
            let scale = size as f32 / tree.size().width();
            resvg::render(
                &tree,
                Transform::from_scale(scale, scale),
                &mut pixmap.as_mut(),
            );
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
