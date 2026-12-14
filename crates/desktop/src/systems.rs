//! The systems a game can be played on, with the icons drawn for them.

use std::path::Path;

use gpui_kit::component::Icon;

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

/// The system a file is a game of, when only one uses its kind. An ISO can be of many.
pub fn of_file(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    Some(match extension.as_str() {
        "nsp" | "xci" => "NS",
        "wud" | "wux" | "wua" => "WIIU",
        "wbfs" => "WII",
        "gcm" => "GC",
        "n64" | "z64" | "v64" => "N64",
        "sfc" | "smc" => "SNES",
        "nes" | "fds" => "NES",
        "gba" => "GBA",
        "gbc" => "GBC",
        "gb" => "GB",
        "gdi" | "cdi" => "DC",
        "gen" | "smd" => "MD",
        "nds" => "DS",
        "3ds" | "cci" | "cia" => "3DS",
        "cso" | "pbp" => "PSP",
        "vpk" => "PSVITA",
        "xex" => "X360",
        _ => return None,
    })
}

/// The one of `SYSTEMS` a stored system stands for, ignoring case.
pub fn find(system: &str) -> Option<&'static System> {
    SYSTEMS
        .iter()
        .find(|known| known.code.eq_ignore_ascii_case(system.trim()))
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

    #[test]
    fn tells_the_system_of_a_file_only_when_one_uses_it() {
        assert_eq!(of_file(Path::new(r"D:\Roms\Ys.NDS")), Some("DS"));
        assert_eq!(of_file(Path::new(r"D:\Roms\Okami.iso")), None);
        for extension in [
            "nsp", "wux", "wbfs", "gcm", "z64", "gba", "3ds", "cso", "vpk", "xex", "sfc", "nes",
            "gbc", "gb", "gdi", "smd",
        ] {
            let file = format!("game.{extension}");
            let system = of_file(Path::new(&file)).expect(extension);
            assert!(find(system).is_some(), "{system} is not offered");
        }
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
