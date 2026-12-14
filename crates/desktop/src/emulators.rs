//! The emulators Uroboros knows by their program: the systems each one opens, what it has to be
//! given and the files it reads, so that choosing the program is all there is to set up.
//!
//! What each one takes comes from the definitions of Playnite (https://playnite.link), under the
//! licence in `assets/licences/playnite.txt`.

use std::path::Path;

/// How one program opens the games of some systems.
struct Known {
    name: &'static str,
    /// Names of the program without ".exe", in lower case. One ending in `*` takes any ending.
    programs: &'static [&'static str],
    systems: &'static [&'static str],
    /// As in [`crate::launcher::arguments`].
    arguments: &'static str,
    files: &'static [&'static str],
}

macro_rules! known {
    ($name:literal, [$($program:literal),+], [$($system:literal),+], $arguments:literal, [$($file:literal),+]) => {
        Known {
            name: $name,
            programs: &[$($program),+],
            systems: &[$($system),+],
            arguments: $arguments,
            files: &[$($file),+],
        }
    };
}

/// The first that takes a program and a system is the one.
#[rustfmt::skip]
static KNOWN: &[Known] = &[
    known!("PCSX2", ["pcsx2-qt*"], ["PS2"], "-fullscreen -slowboot -- {rom}", ["iso", "bin", "mdf", "nrg", "img", "gz", "cso", "chd", "m3u"]),
    known!("PCSX2", ["pcsx2*"], ["PS2"], "{rom} --nogui --fullboot --fullscreen", ["iso", "bin", "mdf", "nrg", "img", "gz", "cso", "chd", "m3u"]),
    known!("DuckStation", ["duckstation*"], ["PS1"], "-batch -fullscreen {rom}", ["bin", "img", "chd", "psexe", "m3u", "cue", "pbp", "iso"]),
    known!("ePSXe", ["epsxe"], ["PS1"], "-nogui -slowboot -loadbin {rom}", ["bin", "iso", "img", "pbp", "cue"]),
    known!("RPCS3", ["rpcs3*"], ["PS3"], "{rom}", ["iso"]),
    known!("shadPS4", ["shadps4*"], ["PS4"], "-d -g {rom}", ["bin"]),
    known!("Kyty", ["kyty_emulator"], ["PS5"], "--game {rom} --fullscreen", ["bin", "zar"]),
    known!("PPSSPP", ["ppssppwindows*"], ["PSP"], "{rom} --pause-menu-exit --fullscreen", ["iso", "cso", "pbp", "chd"]),
    known!("Vita3K", ["vita3k*"], ["PSVITA"], "--installed-path {folder} --fullscreen", ["bin"]),
    known!("Dolphin", ["dolphin"], ["GC"], "--exec={rom} --batch", ["iso", "rvz", "gcm", "ciso", "gcz", "tgc", "dol", "elf", "m3u"]),
    known!("Dolphin", ["dolphin"], ["WII"], "--exec={rom} --batch", ["wbfs", "iso", "rvz", "wia", "ciso", "gcz", "wad", "dol", "elf", "m3u"]),
    known!("Cemu", ["cemu*"], ["WIIU"], "-g {rom} -f", ["wud", "wux", "rpx", "wua"]),
    known!("Ryujinx", ["ryujinx*"], ["NS"], "--fullscreen {rom}", ["xci", "nsp"]),
    known!("Eden", ["eden*"], ["NS"], "-f -g {rom}", ["xci", "nsp", "xcz", "nsz", "nro"]),
    known!("Citron", ["citron"], ["NS"], "{rom}", ["xci", "nsp", "nro"]),
    known!("yuzu", ["yuzu"], ["NS"], "{rom}", ["xci", "nsp", "nro"]),
    known!("suyu", ["suyu"], ["NS"], "{rom}", ["xci", "nsp", "nro"]),
    known!("Sudachi", ["sudachi"], ["NS"], "{rom}", ["xci", "nsp", "nro"]),
    known!("Azahar", ["azahar"], ["3DS"], "{rom}", ["3ds", "cci", "zcci", "cxi", "3dsx"]),
    known!("Citra", ["citra-qt", "lime3ds*", "borked3ds"], ["3DS"], "{rom}", ["3ds", "cci", "cxi", "3dsx"]),
    known!("melonDS", ["melonds"], ["DS"], "{rom} -f", ["nds", "zip"]),
    known!("DeSmuME", ["desmume*"], ["DS"], "{rom}", ["nds", "zip", "7z"]),
    known!("RMG", ["rmg"], ["N64"], "--fullscreen --quit-after-emulation {rom}", ["n64", "z64", "v64", "ndd", "zip"]),
    known!("simple64", ["simple64-gui"], ["N64"], "--nogui {rom}", ["n64", "z64", "v64", "zip", "7z"]),
    known!("mupen64plus", ["mupen64plus-gui"], ["N64"], "--nogui {rom}", ["n64", "z64", "v64", "zip", "7z"]),
    known!("Project64", ["project64", "raproject64"], ["N64"], "{rom}", ["n64", "z64", "v64", "zip", "7z"]),
    known!("gopher64", ["gopher64*"], ["N64"], "{rom} -f", ["n64", "z64", "v64", "zip", "7z"]),
    known!("mGBA", ["mgba"], ["GBA"], "{rom}", ["gba", "agb", "zip", "7z"]),
    known!("mGBA", ["mgba"], ["GBC"], "{rom}", ["gbc", "zip", "7z"]),
    known!("mGBA", ["mgba"], ["GB"], "{rom}", ["gb", "dmg", "zip", "7z"]),
    known!("VisualBoyAdvance", ["visualboyadvance*"], ["GBA"], "{rom}", ["gba", "agb", "zip", "7z"]),
    known!("VisualBoyAdvance", ["visualboyadvance*"], ["GBC"], "{rom}", ["gbc", "zip", "7z"]),
    known!("VisualBoyAdvance", ["visualboyadvance*"], ["GB"], "{rom}", ["gb", "dmg", "zip", "7z"]),
    known!("NanoBoyAdvance", ["nanoboyadvance"], ["GBA"], "{rom}", ["gba", "zip"]),
    known!("SameBoy", ["sameboy"], ["GB", "GBC"], "{rom}", ["gb", "gbc"]),
    known!("Mesen", ["mesen"], ["NES"], "/fullscreen {rom}", ["nes", "fds", "unf", "unif", "zip", "7z"]),
    known!("Mesen", ["mesen"], ["SNES"], "/fullscreen {rom}", ["sfc", "smc", "fig", "zip", "7z"]),
    known!("Mesen", ["mesen"], ["GBC"], "/fullscreen {rom}", ["gbc", "zip"]),
    known!("Mesen", ["mesen"], ["GB"], "/fullscreen {rom}", ["gb", "zip"]),
    known!("Nestopia", ["nestopia"], ["NES"], "{rom}", ["nes", "fds", "unf", "zip"]),
    known!("FCEUX", ["fceux*", "qfceux"], ["NES"], "{rom}", ["nes", "fds", "unf", "unif", "zip", "7z"]),
    known!("puNES", ["punes*"], ["NES"], "{rom}", ["nes", "fds", "unf", "unif", "zip"]),
    known!("Snes9x", ["snes9x*"], ["SNES"], "{rom} -fullscreen", ["sfc", "smc", "zip"]),
    known!("bsnes", ["bsnes*"], ["SNES"], "--fullscreen {rom}", ["sfc", "smc", "zip"]),
    known!("BlastEm", ["blastem"], ["MD"], "-fullscreen {rom}", ["md", "bin", "gen", "smd", "zip"]),
    known!("Kega Fusion", ["fusion"], ["MD"], "{rom} -auto -fullscreen", ["md", "bin", "gen", "smd", "zip"]),
    known!("Flycast", ["flycast"], ["DC"], "{rom}", ["gdi", "cdi", "chd", "cue"]),
    known!("redream", ["redream"], ["DC"], "{rom}", ["gdi", "cdi", "chd", "cue"]),
    known!("Ymir", ["ymir*"], ["SAT"], "-d {rom} -f", ["chd", "cue", "ccd", "mdf", "iso"]),
    known!("Yabause", ["yabause*"], ["SAT"], "--iso={rom}", ["cue", "iso", "bin", "mds"]),
    known!("Mednafen", ["mednafen"], ["SAT"], "{rom}", ["chd", "cue", "ccd", "m3u"]),
    known!("Mednafen", ["mednafen"], ["PS1"], "{rom}", ["chd", "cue", "ccd", "mds", "m3u"]),
    known!("xemu", ["xemu"], ["XBOX"], "-dvd_path {rom} -full-screen", ["iso", "xiso"]),
    known!("Cxbx-Reloaded", ["cxbx*"], ["XBOX"], "{rom}", ["xbe"]),
    known!("Xenia", ["xenia*"], ["X360"], "{rom}", ["iso", "xex", "zar"]),
    known!("ares", ["ares"], ["N64"], "--system \"Nintendo 64\" {rom} --fullscreen", ["n64", "z64", "v64", "zip"]),
    known!("ares", ["ares"], ["SNES"], "--system \"Super Famicom\" {rom} --fullscreen", ["sfc", "smc", "zip"]),
    known!("ares", ["ares"], ["NES"], "--system \"Famicom\" {rom} --fullscreen", ["nes", "unf", "unif", "zip"]),
    known!("ares", ["ares"], ["MD"], "--system \"Mega Drive\" {rom} --fullscreen", ["md", "gen", "smd", "bin", "zip"]),
    known!("ares", ["ares"], ["SAT"], "--system \"Saturn\" {rom} --fullscreen", ["cue", "chd"]),
    known!("ares", ["ares"], ["PS1"], "--system \"PlayStation\" {rom} --fullscreen", ["cue", "chd"]),
    known!("ares", ["ares"], ["GBA"], "--system \"Game Boy Advance\" {rom} --fullscreen", ["gba", "zip"]),
    known!("ares", ["ares"], ["GBC"], "--system \"Game Boy Color\" {rom} --fullscreen", ["gbc", "zip"]),
    known!("ares", ["ares"], ["GB"], "--system \"Game Boy\" {rom} --fullscreen", ["gb", "zip"]),
];

const RETROARCH: &str = "retroarch";

/// The emulators inside RetroArch for one system. What is installed differs from one computer to
/// another, so the first of these found is used.
struct Cores {
    system: &'static str,
    cores: &'static [&'static str],
    files: &'static [&'static str],
}

macro_rules! cores {
    ($system:literal, [$($core:literal),+], [$($file:literal),+]) => {
        Cores {
            system: $system,
            cores: &[$($core),+],
            files: &[$($file),+],
        }
    };
}

#[rustfmt::skip]
static CORES: &[Cores] = &[
    cores!("NES", ["mesen", "nestopia", "fceumm", "quicknes", "fixnes", "bnes"], ["nes", "fds", "unf", "unif", "zip", "7z"]),
    cores!("SNES", ["snes9x", "bsnes", "bsnes_hd_beta", "bsnes-jg", "mesen-s", "snes9x2010", "snes9x2005_plus"], ["sfc", "smc", "fig", "zip", "7z"]),
    cores!("GB", ["gambatte", "sameboy", "mgba", "gearboy", "tgbdual", "vbam"], ["gb", "zip", "7z"]),
    cores!("GBC", ["gambatte", "sameboy", "mgba", "gearboy", "tgbdual", "vbam"], ["gbc", "zip", "7z"]),
    cores!("GBA", ["mgba", "vba_next", "gpsp", "vbam", "mednafen_gba"], ["gba", "zip", "7z"]),
    cores!("N64", ["mupen64plus_next", "parallel_n64"], ["n64", "z64", "v64", "zip", "7z"]),
    cores!("DS", ["melondsds", "melonds", "desmume", "noods"], ["nds", "zip", "7z"]),
    cores!("3DS", ["citra", "panda3ds", "citra2018"], ["3ds", "cci", "cxi", "3dsx"]),
    cores!("GC", ["dolphin", "ishiiruka"], ["iso", "rvz", "gcm", "ciso", "gcz", "m3u"]),
    cores!("WII", ["dolphin", "ishiiruka"], ["wbfs", "iso", "rvz", "wia", "ciso", "gcz", "wad"]),
    cores!("MD", ["genesis_plus_gx", "picodrive", "blastem", "genesis_plus_gx_wide"], ["md", "gen", "smd", "bin", "zip", "7z"]),
    cores!("SAT", ["mednafen_saturn", "kronos", "yabasanshiro", "yabause"], ["cue", "chd", "ccd", "m3u"]),
    cores!("DC", ["flycast", "redream"], ["gdi", "cdi", "chd", "cue", "m3u"]),
    cores!("PS1", ["swanstation", "mednafen_psx_hw", "mednafen_psx", "duckstation", "pcsx_rearmed"], ["cue", "chd", "pbp", "m3u", "ccd"]),
    cores!("PS2", ["pcsx2", "play"], ["iso", "chd", "cso", "cue", "m3u"]),
    cores!("PSP", ["ppsspp"], ["iso", "cso", "pbp", "chd"]),
    cores!("XBOX", ["directxbox"], ["iso"]),
];

/// What a program calls itself, when it is known.
pub fn name_of(program: &Path) -> Option<&'static str> {
    if is_retroarch(program) {
        return Some("RetroArch");
    }
    known(program).next().map(|known| known.name)
}

/// The systems `program` opens. Looks for the cores of RetroArch on disk: run it off the main
/// thread.
pub fn systems_of(program: &Path) -> Vec<&'static str> {
    if is_retroarch(program) {
        return (CORES.iter())
            .filter(|cores| core(program, cores).is_some())
            .map(|cores| cores.system)
            .collect();
    }
    let mut systems: Vec<&'static str> = Vec::new();
    for system in known(program).flat_map(|known| known.systems) {
        if !systems.contains(system) {
            systems.push(system);
        }
    }
    systems
}

/// What `program` has to be given for the games of `system`. Blocks as [`systems_of`] does.
pub fn arguments_for(program: &Path, system: &str) -> Option<String> {
    if is_retroarch(program) {
        let core = core(program, cores_of(system)?)?;
        // From the folder of RetroArch, where it is started.
        return Some(format!(r#"-L ".\cores\{core}_libretro.dll" {{rom}}"#));
    }
    (known(program))
        .find(|known| reads(known, system))
        .map(|known| known.arguments.to_owned())
}

/// The kinds of file `program` reads for `system`. Of a program not known, any that some emulator of
/// the system reads.
pub fn files_of(program: &Path, system: &str) -> Vec<&'static str> {
    if is_retroarch(program) {
        return cores_of(system)
            .map(|cores| cores.files.to_vec())
            .unwrap_or_default();
    }
    if let Some(known) = known(program).find(|known| reads(known, system)) {
        return known.files.to_vec();
    }
    let mut files: Vec<&'static str> = (KNOWN.iter())
        .filter(|known| reads(known, system))
        .flat_map(|known| known.files.iter().copied())
        .collect();
    files.sort_unstable();
    files.dedup();
    files
}

fn reads(known: &Known, system: &str) -> bool {
    (known.systems.iter()).any(|known| known.eq_ignore_ascii_case(system))
}

fn cores_of(system: &str) -> Option<&'static Cores> {
    (CORES.iter()).find(|cores| cores.system.eq_ignore_ascii_case(system))
}

fn known(program: &Path) -> impl Iterator<Item = &'static Known> {
    let name = stem(program);
    KNOWN.iter().filter(move |known| {
        (known.programs.iter()).any(|known| match known.strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => name == *known,
        })
    })
}

fn is_retroarch(program: &Path) -> bool {
    stem(program) == RETROARCH
}

fn core(program: &Path, cores: &Cores) -> Option<&'static str> {
    let folder = program.parent()?.join("cores");
    (cores.cores.iter().copied()).find(|core| folder.join(format!("{core}_libretro.dll")).is_file())
}

fn stem(program: &Path) -> String {
    (program.file_stem())
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::{CORES, KNOWN, arguments_for, files_of, name_of, systems_of};
    use crate::systems;

    #[test]
    fn knows_an_emulator_by_its_program() {
        let pcsx2 = Path::new(r"C:\Emuladores\PCSX2\pcsx2-qtx64-avx2.exe");
        assert_eq!(name_of(pcsx2), Some("PCSX2"));
        assert_eq!(systems_of(pcsx2), ["PS2"]);
        assert_eq!(
            arguments_for(pcsx2, "PS2").as_deref(),
            Some("-fullscreen -slowboot -- {rom}")
        );
        let older = Path::new(r"C:\PCSX2 1.6\pcsx2.exe");
        assert!(arguments_for(older, "ps2").unwrap().contains("--nogui"));
        assert_eq!(
            systems_of(Path::new(r"D:\Dolphin-x64\Dolphin.exe")),
            ["GC", "WII"]
        );
        assert_eq!(arguments_for(pcsx2, "PS3"), None, "not one of its systems");
        assert!(systems_of(Path::new(r"C:\Windows\notepad.exe")).is_empty());
    }

    #[test]
    fn an_unknown_emulator_reads_what_others_of_the_system_do() {
        let files = files_of(Path::new(r"C:\novo\emu.exe"), "GBA");
        assert!(files.contains(&"gba") && files.contains(&"zip"));
        assert!(!files.contains(&"iso"));
    }

    #[test]
    fn retroarch_opens_what_its_cores_do() {
        let root = std::env::temp_dir().join(format!("uroboros-cores-{}", std::process::id()));
        fs::create_dir_all(root.join("cores")).unwrap();
        for core in ["mgba", "snes9x2010"] {
            fs::write(root.join(format!("cores/{core}_libretro.dll")), "").unwrap();
        }
        let program = root.join("retroarch.exe");
        let systems = systems_of(&program);
        let arguments = arguments_for(&program, "SNES");
        let missing = arguments_for(&program, "N64");
        fs::remove_dir_all(&root).ok();
        assert_eq!(systems, ["SNES", "GB", "GBC", "GBA"]);
        assert_eq!(
            arguments.as_deref(),
            Some(r#"-L ".\cores\snes9x2010_libretro.dll" {rom}"#)
        );
        assert_eq!(missing, None);
    }

    /// A code with a typo would never be offered.
    #[test]
    fn every_system_is_one_of_ours() {
        let known = KNOWN.iter().flat_map(|known| known.systems);
        for system in known.chain(CORES.iter().map(|cores| &cores.system)) {
            assert!(systems::find(system).is_some(), "{system}");
        }
    }
}
