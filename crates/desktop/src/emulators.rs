//! The emulators Uroboros supports, one at a time until each works as it should: the program it is
//! known by, the systems it opens, what it is given and the files it reads. Each one opens its
//! games as Hydra Launcher does, with nothing for the user to switch.

use std::path::Path;

use crate::{logos::Logo, pcsx2};

/// An emulator Uroboros knows how to start.
pub struct Supported {
    pub name: &'static str,
    pub logo: Logo,
    /// Where it is downloaded from.
    pub site: &'static str,
    /// Whether a program is this emulator, by its name.
    is_program: fn(&Path) -> bool,
    pub systems: &'static [&'static str],
    /// As in [`crate::launcher::arguments`].
    pub arguments: &'static str,
    pub files: &'static [&'static str],
}

/// Every emulator supported, in the order they are offered.
pub static SUPPORTED: &[Supported] = &[Supported {
    name: "PCSX2",
    logo: Logo::Pcsx2,
    site: "https://pcsx2.net/downloads",
    is_program: pcsx2::is_program,
    systems: &["PS2"],
    arguments: pcsx2::ARGUMENTS,
    files: &pcsx2::ROM_FILES,
}];

/// The supported emulator `program` is, if it is one.
pub fn supported(program: &Path) -> Option<&'static Supported> {
    SUPPORTED
        .iter()
        .find(|emulator| (emulator.is_program)(program))
}

/// The supported emulators that open the games of `system`.
pub fn for_system(system: &str) -> impl Iterator<Item = &'static Supported> {
    let system = system.trim().to_owned();
    (SUPPORTED.iter()).filter(move |emulator| emulator.opens(&system))
}

impl Supported {
    pub fn opens(&self, system: &str) -> bool {
        (self.systems.iter()).any(|known| known.eq_ignore_ascii_case(system.trim()))
    }
}

/// What a program calls itself, when it is supported.
pub fn name_of(program: &Path) -> Option<&'static str> {
    supported(program).map(|emulator| emulator.name)
}

/// The kinds of file `program` reads for `system`. Of a program not supported, any that a supported
/// emulator of the system reads.
pub fn files_of(program: &Path, system: &str) -> Vec<&'static str> {
    if let Some(emulator) = supported(program).filter(|emulator| emulator.opens(system)) {
        return emulator.files.to_vec();
    }
    let mut files: Vec<&'static str> = (for_system(system))
        .flat_map(|emulator| emulator.files.iter().copied())
        .collect();
    files.sort_unstable();
    files.dedup();
    files
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{SUPPORTED, files_of, name_of, supported};
    use crate::systems;

    #[test]
    fn knows_a_supported_emulator_by_its_program() {
        let pcsx2 = Path::new(r"C:\Emuladores\PCSX2\pcsx2-qtx64-avx2.exe");
        assert_eq!(name_of(pcsx2), Some("PCSX2"));
        let found = supported(pcsx2).unwrap();
        assert_eq!(found.arguments, "-batch -fullscreen -- {rom}");
        assert!(found.opens("ps2") && !found.opens("PS3"));
        assert!(supported(Path::new(r"C:\PCSX2\pcsx2-qt.exe")).is_some());
        // No other emulator is supported yet.
        assert!(supported(Path::new(r"D:\Dolphin-x64\Dolphin.exe")).is_none());
    }

    #[test]
    fn a_program_not_supported_reads_what_the_supported_ones_of_its_system_do() {
        assert!(files_of(Path::new(r"C:\novo\emu.exe"), "PS2").contains(&"chd"));
        assert!(files_of(Path::new(r"C:\novo\emu.exe"), "GBA").is_empty());
    }

    #[test]
    fn every_system_of_a_supported_emulator_is_known() {
        for emulator in SUPPORTED {
            for system in emulator.systems {
                assert!(systems::find(system).is_some(), "{system}");
            }
        }
    }
}
