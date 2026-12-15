//! The emulators Uroboros supports, one at a time until each works as it should: the program it is
//! known by, the systems it opens, what it is given, the files it reads and what the user may switch.
//! Knowing which one opens a game is what lets the app treat it as that emulator expects.
//!
//! Each one follows the program itself: PCSX2 from `QtHost::ParseCommandLineOptions` and
//! `VMManager::IsDiscFileName` of its 2.x sources.

use std::path::Path;

use crate::logos::Logo;

/// An emulator Uroboros knows how to start.
pub struct Supported {
    pub name: &'static str,
    pub logo: Logo,
    /// Where it is downloaded from.
    pub site: &'static str,
    /// What its program is called, without ".exe" and in lower case. One ending in `*` takes any
    /// ending, as the builds of one version are named apart.
    programs: &'static [&'static str],
    /// What the user is told to choose.
    pub program_hint: &'static str,
    pub systems: &'static [&'static str],
    /// As in [`crate::launcher::arguments`].
    pub arguments: &'static str,
    pub files: &'static [&'static str],
    /// What the user may switch in its arguments, in words.
    options: &'static [Opt],
    /// What it is always given, whatever the user chose.
    required: &'static [&'static str],
    /// Every option it takes; any other stops it before the game. Those of `with_value` take the
    /// word after them too.
    accepts: &'static [&'static str],
    with_value: &'static [&'static str],
}

/// Every emulator supported, in the order they are offered.
pub static SUPPORTED: &[Supported] = &[Supported {
    name: "PCSX2",
    logo: Logo::Pcsx2,
    site: "https://pcsx2.net/downloads",
    // Version 2 and the nightlies of 1.7, whose arguments these are; 1.6 took others.
    programs: &["pcsx2-qt*"],
    program_hint: "pcsx2-qt.exe, na pasta onde o PCSX2 2.x foi instalado",
    systems: &["PS2"],
    arguments: "-batch -fullscreen -fastboot -- {rom}",
    files: &["iso", "bin", "img", "mdf", "gz", "cso", "zso", "chd"],
    options: PCSX2,
    // Without it PCSX2 shows its own window when the game ends, and the session goes on counting.
    required: &["-batch"],
    accepts: &[
        "-help",
        "-version",
        "-batch",
        "-nogui",
        "-portable",
        "-fastboot",
        "-slowboot",
        "-bios",
        "-fullscreen",
        "-nofullscreen",
        "-earlyconsolelog",
        "-bigpicture",
        "-testconfig",
        "-setupwizard",
        "-debugger",
        "-updatecleanup",
        "-turbo",
        "-unlimited",
        "-raintegration",
    ],
    with_value: &[
        "-datapath",
        "-state",
        "-statefile",
        "-elf",
        "-gameargs",
        "-gamecfg",
        "-disc",
        "-logfile",
    ],
}];

/// The supported emulator `program` is, if it is one.
pub fn supported(program: &Path) -> Option<&'static Supported> {
    let name = stem(program);
    SUPPORTED.iter().find(|emulator| {
        (emulator.programs.iter()).any(|known| match known.strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => name == *known,
        })
    })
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

/// `arguments` with what `program` is always given, before the file.
pub fn with_required(program: &Path, arguments: &str) -> String {
    let required = supported(program).map_or(&[][..], |emulator| emulator.required);
    let mut words = words(arguments);
    let missing: Vec<&str> = (required.iter().copied())
        .filter(|required| !words.contains(required))
        .collect();
    if missing.is_empty() {
        return arguments.to_owned();
    }
    insert(&mut words, missing);
    words.join(" ")
}

/// The options in `arguments` that `program` does not take: it would stop with an error instead of
/// opening the game. Nothing for a program not supported, whose options are not known.
pub fn unknown_options(program: &Path, arguments: &str) -> Vec<String> {
    let Some(emulator) = supported(program) else {
        return Vec::new();
    };
    let mut unknown = Vec::new();
    let mut words = words(arguments).into_iter();
    while let Some(word) = words.next() {
        if word == "--" || word.contains("{rom}") || word.contains("{folder}") {
            break;
        }
        if emulator.with_value.contains(&word) {
            words.next();
        } else if word.starts_with('-') && !emulator.accepts.contains(&word) {
            unknown.push(word.to_owned());
        }
    }
    unknown
}

/// What a program calls itself, when it is supported.
pub fn name_of(program: &Path) -> Option<&'static str> {
    supported(program).map(|emulator| emulator.name)
}

/// What `program` has to be given for the games of `system`.
pub fn arguments_for(program: &Path, system: &str) -> Option<String> {
    (supported(program))
        .filter(|emulator| emulator.opens(system))
        .map(|emulator| emulator.arguments.to_owned())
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

fn stem(program: &Path) -> String {
    (program.file_stem())
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Something the user may choose about how an emulator starts, written in its arguments.
pub struct Opt {
    pub label: &'static str,
    pub about: &'static str,
    pub kind: OptKind,
}

pub enum OptKind {
    /// A switch: `on` when it is on, and `off`, if the emulator has one, when it is not, so that
    /// its own settings do not decide in its place.
    Switch {
        on: &'static str,
        off: Option<&'static str>,
    },
    /// One of some values, after `option`. None of them: the option is left out.
    Choice {
        option: &'static str,
        values: &'static [(&'static str, &'static str)],
    },
}

/// From `QtHost::ParseCommandLineOptions` of PCSX2 2.x, which refuses what it does not know.
static PCSX2: &[Opt] = &[
    Opt {
        label: "Tela cheia",
        about: "O jogo já abre ocupando a tela.",
        kind: OptKind::Switch {
            on: "-fullscreen",
            off: Some("-nofullscreen"),
        },
    },
    Opt {
        label: "Pular a abertura do PS2",
        about: "Vai direto ao jogo, sem a tela do BIOS. Desligue se algum jogo não abrir assim.",
        kind: OptKind::Switch {
            on: "-fastboot",
            off: Some("-slowboot"),
        },
    },
    Opt {
        label: "Esconder a janela do PCSX2",
        about: "Só o jogo aparece, sem a janela do PCSX2 por trás.",
        kind: OptKind::Switch {
            on: "-nogui",
            off: None,
        },
    },
    Opt {
        label: "Big Picture",
        about: "A interface do PCSX2 feita para o controle, como na TV.",
        kind: OptKind::Switch {
            on: "-bigpicture",
            off: None,
        },
    },
    Opt {
        label: "Carregar ao abrir",
        about: "Um estado salvo no PCSX2. Se ele não existir, o PCSX2 avisa e não abre o jogo.",
        kind: OptKind::Choice {
            option: "-state",
            // -1 is the state PCSX2 saves by itself when a game closes.
            values: &[
                ("-1", "Onde parei"),
                ("1", "Estado 1"),
                ("2", "Estado 2"),
                ("3", "Estado 3"),
                ("4", "Estado 4"),
                ("5", "Estado 5"),
                ("6", "Estado 6"),
                ("7", "Estado 7"),
                ("8", "Estado 8"),
                ("9", "Estado 9"),
                ("10", "Estado 10"),
            ],
        },
    },
];

/// What the user may choose about how `program` starts. Nothing for one not supported.
pub fn options_of(program: &Path) -> &'static [Opt] {
    supported(program).map_or(&[], |emulator| emulator.options)
}

impl Opt {
    /// Whether a switch is on in `arguments`.
    pub fn is_on(&self, arguments: &str) -> bool {
        match self.kind {
            OptKind::Switch { on, .. } => words(arguments).contains(&on),
            OptKind::Choice { .. } => self.chosen(arguments).is_some(),
        }
    }

    /// The value of a choice in `arguments`.
    pub fn chosen<'a>(&self, arguments: &'a str) -> Option<&'a str> {
        let OptKind::Choice { option, .. } = self.kind else {
            return None;
        };
        let words = words(arguments);
        let at = words.iter().position(|word| *word == option)?;
        words.get(at + 1).copied()
    }

    /// `arguments` with the switch on or off.
    pub fn switch(&self, arguments: &str, is_on: bool) -> String {
        let OptKind::Switch { on, off } = self.kind else {
            return arguments.to_owned();
        };
        let mut words = words(arguments);
        words.retain(|word| *word != on && Some(*word) != off);
        let word = match is_on {
            true => Some(on),
            false => off,
        };
        insert(&mut words, word.into_iter().collect());
        words.join(" ")
    }

    /// `arguments` with `value` chosen, or none.
    pub fn choose(&self, arguments: &str, value: Option<&str>) -> String {
        let OptKind::Choice { option, .. } = self.kind else {
            return arguments.to_owned();
        };
        let mut words = words(arguments);
        if let Some(at) = words.iter().position(|word| *word == option) {
            let end = (at + 2).min(words.len());
            words.drain(at..end);
        }
        insert(
            &mut words,
            value.map(|value| vec![option, value]).unwrap_or_default(),
        );
        words.join(" ")
    }
}

/// The words of `arguments`, a quoted one with its spaces.
fn words(arguments: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start = None;
    let mut quoted = false;
    for (at, c) in arguments.char_indices() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if let Some(from) = start.take() {
                    words.push(&arguments[from..at]);
                }
                continue;
            }
            _ => {}
        }
        start.get_or_insert(at);
    }
    words.extend(start.map(|from| &arguments[from..]));
    words
}

/// Puts `new` among `words` before the file: before `--`, after which all is its name, or before
/// the word that has it.
fn insert<'a>(words: &mut Vec<&'a str>, new: Vec<&'a str>) {
    let at = (words.iter())
        .position(|word| *word == "--" || word.contains("{rom}") || word.contains("{folder}"))
        .unwrap_or(words.len());
    words.splice(at..at, new);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        SUPPORTED, arguments_for, files_of, name_of, options_of, supported, unknown_options,
        with_required,
    };
    use crate::systems;

    #[test]
    fn knows_a_supported_emulator_by_its_program() {
        let pcsx2 = Path::new(r"C:\Emuladores\PCSX2\pcsx2-qtx64-avx2.exe");
        assert_eq!(name_of(pcsx2), Some("PCSX2"));
        assert_eq!(
            arguments_for(pcsx2, "ps2").as_deref(),
            Some("-batch -fullscreen -fastboot -- {rom}")
        );
        assert_eq!(arguments_for(pcsx2, "PS3"), None, "not one of its systems");
        // 1.6 took other arguments, and no other emulator is supported yet.
        assert!(supported(Path::new(r"C:\PCSX2 1.6\pcsx2.exe")).is_none());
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

    #[test]
    fn switches_the_options_of_pcsx2_before_the_file() {
        let pcsx2 = Path::new(r"C:\PCSX2\pcsx2-qt.exe");
        let [fullscreen, fast, nogui, .., state] = options_of(pcsx2) else {
            panic!("PCSX2 has its options");
        };
        let arguments = "-fullscreen -slowboot -- {rom}";
        assert!(fullscreen.is_on(arguments) && !fast.is_on(arguments));
        let arguments = fast.switch(arguments, true);
        assert_eq!(arguments, "-fullscreen -fastboot -- {rom}");
        // Off is said, so that the settings of PCSX2 do not turn it back on.
        let arguments = fullscreen.switch(&arguments, false);
        assert_eq!(arguments, "-fastboot -nofullscreen -- {rom}");
        let arguments = nogui.switch(&arguments, true);
        let arguments = state.choose(&arguments, Some("-1"));
        assert_eq!(
            arguments,
            "-fastboot -nofullscreen -nogui -state -1 -- {rom}"
        );
        assert_eq!(state.chosen(&arguments), Some("-1"));
        let arguments = state.choose(&arguments, Some("3"));
        assert_eq!(
            state.choose(&arguments, None),
            "-fastboot -nofullscreen -nogui -- {rom}"
        );
        // A quoted path keeps its spaces, and without `--` the option goes before the file.
        let typed = r#"-gamecfg "C:\Meus jogos\x.ini" "{rom}""#;
        assert_eq!(
            nogui.switch(typed, true),
            r#"-gamecfg "C:\Meus jogos\x.ini" -nogui "{rom}""#
        );
        assert!(options_of(Path::new(r"C:\PCSX2 1.6\pcsx2.exe")).is_empty());
    }

    #[test]
    fn pcsx2_always_closes_with_the_game_and_its_unknown_options_are_told() {
        let pcsx2 = Path::new(r"C:\PCSX2\pcsx2-qt.exe");
        assert_eq!(
            with_required(pcsx2, "-fullscreen -- {rom}"),
            "-fullscreen -batch -- {rom}"
        );
        assert_eq!(with_required(pcsx2, "-batch -- {rom}"), "-batch -- {rom}");
        let other = Path::new(r"C:\novo\emu.exe");
        assert_eq!(with_required(other, "-x {rom}"), "-x {rom}");
        // What a value is given is no option, and what follows the file is its name.
        assert_eq!(
            unknown_options(pcsx2, "-windowed -state -1 -nointro -fastboot -- -x.iso"),
            ["-windowed", "-nointro"]
        );
        assert!(unknown_options(other, "-windowed").is_empty());
    }
}
