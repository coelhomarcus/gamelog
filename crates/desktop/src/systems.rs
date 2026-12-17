//! The systems a game can be played on, with the icons drawn for them.

use gpui_kit::{SharedString, assets::IconName, component::Icon};

pub struct System {
    /// What is stored and what badges show. It matches what the account syncs write.
    pub code: &'static str,
    /// What the picker shows.
    pub name: &'static str,
    /// A 16x16 drawing. GPUI keeps only its opacity and paints it in the colour of the text, so
    /// the dark parts of a console are drawn translucent.
    svg: &'static [u8],
}

impl System {
    pub fn icon(&self) -> Icon {
        Icon::empty().data(self.svg)
    }
}

macro_rules! system {
    ($code:literal, $name:literal, $file:literal) => {
        System {
            code: $code,
            name: $name,
            svg: include_bytes!(concat!("../assets/systems/", $file, ".svg")),
        }
    };
}

/// Systems offered when registering a game.
pub static SYSTEMS: [System; 29] = [
    system!("PC", "PC", "pc"),
    system!("PS5", "PlayStation 5", "ps5"),
    system!("PS4", "PlayStation 4", "ps4"),
    system!("PS3", "PlayStation 3", "ps3"),
    system!("PS2", "PlayStation 2", "ps2"),
    system!("PS1", "PlayStation", "ps1"),
    system!("PSVITA", "PlayStation Vita", "psvita"),
    system!("PSP", "PlayStation Portable", "psp"),
    system!("NS2", "Nintendo Switch 2", "ns2"),
    system!("NS", "Nintendo Switch", "ns"),
    system!("WIIU", "Wii U", "wiiu"),
    system!("WII", "Wii", "wii"),
    system!("3DS", "Nintendo 3DS", "3ds"),
    system!("DS", "Nintendo DS", "ds"),
    system!("GC", "GameCube", "gc"),
    system!("N64", "Nintendo 64", "n64"),
    system!("SNES", "Super Nintendo", "snes"),
    system!("NES", "Nintendo (NES)", "nes"),
    system!("GBA", "Game Boy Advance", "gba"),
    system!("GBC", "Game Boy Color", "gbc"),
    system!("GB", "Game Boy", "gb"),
    system!("XSX", "Xbox Series X|S", "xsx"),
    system!("XONE", "Xbox One", "xone"),
    system!("X360", "Xbox 360", "x360"),
    system!("XBOX", "Xbox", "xbox"),
    system!("DC", "Dreamcast", "dc"),
    system!("SAT", "Sega Saturn", "sat"),
    system!("MD", "Mega Drive", "md"),
    system!("MOBILE", "Celular", "mobile"),
];

/// The one of `SYSTEMS` a stored system stands for, ignoring case.
pub fn find(system: &str) -> Option<&'static System> {
    SYSTEMS
        .iter()
        .find(|known| known.code.eq_ignore_ascii_case(system.trim()))
}

pub fn label(code: &SharedString) -> SharedString {
    find(code).map_or_else(|| code.clone(), |system| system.name.into())
}

pub fn icon(code: &str) -> Icon {
    find(code).map_or_else(|| Icon::new(IconName::Gamepad2), System::icon)
}

pub fn order(code: &str) -> usize {
    SYSTEMS
        .iter()
        .position(|system| system.code.eq_ignore_ascii_case(code.trim()))
        .unwrap_or(SYSTEMS.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use resvg::{
        tiny_skia::{Pixmap, Transform},
        usvg::{Options, Tree},
    };

    #[test]
    fn finds_a_system_by_its_code() {
        assert_eq!(find(" ps5 ").map(|system| system.code), Some("PS5"));
        assert!(find("Atari").is_none());
    }

    /// A broken SVG would only show as an empty space in the app.
    #[test]
    fn every_icon_draws_something_of_its_own() {
        let mut drawn: Vec<(&str, Vec<u8>)> = Vec::new();
        for system in &SYSTEMS {
            let tree = Tree::from_data(system.svg, &Options::default()).expect(system.code);
            assert_eq!(tree.size().width(), 16., "{}", system.code);
            assert_eq!(tree.size().height(), 16., "{}", system.code);
            let mut pixmap = Pixmap::new(16, 16).unwrap();
            resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
            let pixels = pixmap.take();
            assert!(pixels.iter().any(|byte| *byte > 0), "{}", system.code);
            if let Some((twin, _)) = drawn.iter().find(|(_, other)| *other == pixels) {
                panic!("{} and {twin} have the same icon", system.code);
            }
            drawn.push((system.code, pixels));
        }
    }
}
