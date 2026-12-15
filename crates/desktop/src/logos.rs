//! The logos of the services and programs Uroboros works with, as each shows itself: the icon of its
//! own site, or, where the site has none sharp enough, the glyph of Simple Icons (CC0) on its colour.
//! VNDB has only a favicon of 16 pixels, kept as the squares it is made of.

use std::sync::{Arc, LazyLock};

use gpui_kit::{prelude::*, *};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Logo {
    Igdb,
    Vndb,
    Steam,
    Playstation,
    Jast,
    SteamGridDb,
    Rawg,
    DeepL,
    HowLongToBeat,
    Pcsx2,
}

macro_rules! logo {
    ($format:ident, $file:literal) => {{
        static IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
            let bytes = include_bytes!(concat!("../assets/integrations/", $file)).to_vec();
            Arc::new(Image::from_bytes(ImageFormat::$format, bytes))
        });
        IMAGE.clone()
    }};
}

impl Logo {
    fn image(self) -> Arc<Image> {
        match self {
            Self::Igdb => logo!(Svg, "igdb.svg"),
            Self::Vndb => logo!(Svg, "vndb.svg"),
            Self::Steam => logo!(Svg, "steam.svg"),
            Self::Playstation => logo!(Svg, "playstation.svg"),
            Self::Jast => logo!(Png, "jast.png"),
            Self::SteamGridDb => logo!(Png, "steamgriddb.png"),
            Self::Rawg => logo!(Png, "rawg.png"),
            Self::DeepL => logo!(Png, "deepl.png"),
            Self::HowLongToBeat => logo!(Png, "howlongtobeat.png"),
            Self::Pcsx2 => logo!(Webp, "pcsx2.webp"),
        }
    }

    /// A square of `size`, with the rounded corners of an app icon.
    pub fn tile(self, size: Pixels) -> Img {
        img(self.image())
            .flex_none()
            .size(size)
            .rounded(size * 0.22)
            .object_fit(ObjectFit::Cover)
    }
}
