//! The games in a folder of ROMs, as the user would count them: one for each game, not for each file.
//!
//! A `.cue` stands for its tracks and a `.m3u` for its discs, the discs of a game without one are
//! put together, and the games an emulator keeps installed in folders are named by the `PARAM.SFO`
//! of the console. Only names and those small files are read, never the games.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
};

use crate::launcher;

/// Folders inside folders are read down to here: as deep as an emulator keeps its games.
const DEPTH: usize = 8;
/// A list of tracks or a `PARAM.SFO` is far smaller. Anything else by that name is not one.
const MAX_TEXT: u64 = 1024 * 1024;
/// Names a file has in any game, so the one of its folder is the name of the game.
const NAMELESS: [&str; 12] = [
    "boot", "default", "disc", "disk", "eboot", "game", "image", "main", "rom", "start", "track",
    "track01",
];
const DISC_WORDS: [&str; 5] = ["disc", "disk", "disco", "cd", "side"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rom {
    pub title: String,
    /// What the emulator opens: the first disc of a game of many.
    pub path: PathBuf,
    /// Every disc, with `path` first.
    pub discs: Vec<PathBuf>,
}

/// The games in `dir` for an emulator of `system` that reads `extensions`, by title, in its
/// folders too when `deep`. Blocks: run it off the main thread.
pub fn scan(dir: &Path, system: &str, extensions: &[&str], deep: bool) -> io::Result<Vec<Rom>> {
    let mut files = Vec::new();
    walk(dir, if deep { DEPTH } else { 0 }, &mut files)?;
    let mut roms = Vec::new();
    let is_installed = Installed::of(system);
    if let Some(system) = &is_installed {
        roms.extend(files.iter().filter_map(|file| system.game(file)));
    }
    let reads = |path: &Path| {
        let extension = extension(path);
        // There "bin" is the program of a game, in its folder, or any of its files.
        extensions.contains(&extension.as_str()) && !(is_installed.is_some() && extension == "bin")
    };
    let parts = parts(&files, reads);
    let single = files
        .into_iter()
        .filter(|file| reads(file) && !parts.contains(&key(file)));
    roms.extend(together(single));
    roms.sort_by_cached_key(|rom| (rom.title.to_lowercase(), rom.path.clone()));
    Ok(roms)
}

/// As Windows compares paths, to tell the files that already open a game.
pub fn key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Every file under `dir`. A folder that cannot be read is skipped, but for `dir` itself.
fn walk(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)?.flatten() {
        // A link may lead back here.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_file() {
            files.push(entry.path());
        } else if kind.is_dir() && depth > 0 {
            walk(&entry.path(), depth - 1, files).ok();
        }
    }
    Ok(())
}

/// The files that are part of another one of `files`: the tracks of a disc and the discs of a list.
fn parts(files: &[PathBuf], reads: impl Fn(&Path) -> bool) -> HashSet<String> {
    let mut parts = HashSet::new();
    // First the lists of discs, for the tracks of a disc in one are parts too.
    for kind in [&["m3u"][..], &["cue", "gdi", "ccd", "mds"][..]] {
        for file in files
            .iter()
            .filter(|file| kind.contains(&&*extension(file)))
        {
            let inner = listed_in(file);
            // One the emulator does not read gives its place to its first track.
            let stands = reads(file) || parts.contains(&key(file));
            let skipped = usize::from(!stands);
            parts.extend(inner.iter().skip(skipped).map(|file| key(file)));
        }
    }
    parts
}

/// The files a list of tracks or discs names.
fn listed_in(list: &Path) -> Vec<PathBuf> {
    let beside = |name: &str| list.with_file_name("").join(name.replace('/', "\\"));
    let text = || String::from_utf8_lossy(&small(list).unwrap_or_default()).into_owned();
    match extension(list).as_str() {
        "m3u" => (text().lines().map(str::trim))
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(beside)
            .collect(),
        // FILE "Game (Track 1).bin" BINARY
        "cue" => (text().lines().map(str::trim))
            .filter_map(|line| {
                let file = line.strip_prefix("FILE ").or(line.strip_prefix("file "))?;
                let name = match file.trim().strip_prefix('"') {
                    Some(quoted) => quoted.split('"').next()?,
                    None => file.rsplit_once(' ')?.0.trim(),
                };
                Some(beside(name))
            })
            .collect(),
        // 1 0 4 2352 "track 01.bin" 0
        "gdi" => (text().lines())
            .filter_map(|line| {
                if let Some(name) = line.split('"').nth(1) {
                    return Some(beside(name));
                }
                line.split_whitespace().nth(4).map(beside)
            })
            .collect(),
        "ccd" => vec![list.with_extension("img"), list.with_extension("sub")],
        "mds" => vec![list.with_extension("mdf")],
        _ => vec![],
    }
}

/// One game for the discs that only differ in their number.
fn together(files: impl Iterator<Item = PathBuf>) -> Vec<Rom> {
    let mut roms = Vec::new();
    let mut discs: BTreeMap<String, Vec<(u32, PathBuf)>> = BTreeMap::new();
    for file in files {
        let stem = stem(&file);
        match disc_of(&stem) {
            // The rest of the name has the region and the version, which discs of one game share.
            Some((rest, number)) => {
                discs
                    .entry(key(Path::new(&rest)))
                    .or_default()
                    .push((number, file));
            }
            None => roms.push(Rom {
                title: title(&file),
                path: file.clone(),
                discs: vec![file],
            }),
        }
    }
    for mut discs in discs.into_values() {
        discs.sort();
        // The same disc twice, as in two formats, is another copy of the game.
        while !discs.is_empty() {
            let (mut of_one, mut left) = (Vec::new(), Vec::new());
            for (number, file) in discs {
                match of_one.last() {
                    Some((last, _)) if *last == number => left.push((number, file)),
                    _ => of_one.push((number, file)),
                }
            }
            discs = left;
            let files: Vec<PathBuf> = of_one.into_iter().map(|(_, file)| file).collect();
            roms.push(Rom {
                title: title(&files[0]),
                path: files[0].clone(),
                discs: files,
            });
        }
    }
    roms
}

/// "Final Fantasy VII (USA) (Disc 2)" as the name without its disc, and the disc.
fn disc_of(stem: &str) -> Option<(String, u32)> {
    let lower = stem.to_lowercase();
    // Lower case may take another length in other alphabets, and the cuts below would be wrong.
    if lower.len() != stem.len() {
        return None;
    }
    let number = |text: &str| -> Option<u32> {
        let text = text.trim();
        // "1 of 2"
        let first = text.split_whitespace().next()?;
        match first.parse() {
            Ok(number) => Some(number),
            // The sides of a disc are letters.
            Err(_) if first.len() == 1 => {
                first.chars().next()?.to_digit(36).map(|letter| letter - 9)
            }
            Err(_) => None,
        }
    };
    for word in DISC_WORDS {
        let mut from = 0;
        while let Some(at) = lower[from..].find(word).map(|at| at + from) {
            from = at + word.len();
            let opening = lower[..at].chars().next_back();
            let (end, inner) = match opening {
                Some(open @ ('(' | '[')) => {
                    let close = if open == '(' { ')' } else { ']' };
                    let Some(end) = lower[from..].find(close).map(|end| end + from) else {
                        continue;
                    };
                    (end + 1, &lower[from..end])
                }
                // Out of brackets it is only told at the end of the name.
                Some(' ' | '-' | '_') => (lower.len(), &lower[from..]),
                _ => continue,
            };
            let Some(number) = number(inner.trim_start_matches(['-', '_'])) else {
                continue;
            };
            let start = match opening {
                Some('(' | '[') => at - 1,
                _ if inner.split_whitespace().count() > 1 => continue,
                _ => at,
            };
            let rest = format!("{} {}", &stem[..start], &stem[end..]);
            let rest = rest.split_whitespace().collect::<Vec<_>>().join(" ");
            return Some((rest.trim_end_matches([' ', '-', '_']).to_owned(), number));
        }
    }
    None
}

/// The name of the game in a file, as it would be searched for.
fn title(path: &Path) -> String {
    if extension(path) == "pbp"
        && let Some(title) = title_in_pbp(path)
    {
        return title;
    }
    let stem = stem(path);
    let name = disc_of(&stem).map_or(stem, |(rest, _)| rest);
    let is_nameless = NAMELESS.contains(&name.to_lowercase().trim());
    let folder = path
        .parent()
        .filter(|_| is_nameless || extension(path) == "rpx");
    let name = match folder.and_then(named_folder) {
        Some(folder) => folder,
        None => name,
    };
    // Through the same cut of regions and versions as any other file of a game.
    let name = launcher::title_of(Path::new(&format!("{name}.rom")));
    readable(&name)
}

/// The folder of a game, past those every game of a console has inside.
fn named_folder(folder: &Path) -> Option<String> {
    let inner = ["code", "exefs", "sys", "psp_game", "usrdir"];
    (folder.ancestors())
        .filter_map(|folder| Some(folder.file_name()?.to_string_lossy().into_owned()))
        .find(|name| !inner.contains(&name.to_lowercase().as_str()))
}

/// The collections of dumps write "Legend of Zelda, The - Ocarina of Time", for a file cannot have
/// a colon and sorts by its first word.
fn readable(name: &str) -> String {
    let (main, rest) = match name.split_once(" - ") {
        Some((main, rest)) => (main.trim(), Some(rest.trim())),
        None => (name.trim(), None),
    };
    let main = ["The", "A", "An", "Le", "La", "Les", "Die", "Der", "Das"]
        .iter()
        .find_map(|article| {
            let start = main.strip_suffix(article)?.strip_suffix(", ")?;
            Some(format!("{article} {start}"))
        })
        .unwrap_or_else(|| main.to_owned());
    match rest {
        Some(rest) if !rest.is_empty() && !main.is_empty() => format!("{main}: {rest}"),
        _ => main,
    }
}

/// A console whose emulator opens the program of a game in the folder it is installed in.
struct Installed {
    /// The name of that folder is the code of the game, or any.
    code: Option<fn(&str) -> bool>,
    /// What `CATEGORY` says of updates, extra content and saves.
    not_games: &'static [&'static str],
}

impl Installed {
    fn of(system: &str) -> Option<Self> {
        fn letters_and_digits(name: &str, letters: &str, digits: usize) -> bool {
            name.strip_prefix(letters).is_some_and(|rest| {
                rest.len() == digits && rest.chars().all(|c| c.is_ascii_digit())
            })
        }
        Some(match system.to_uppercase().as_str() {
            "PS3" => Self {
                code: None,
                not_games: &["GD", "2D", "PP"],
            },
            "PS4" => Self {
                code: Some(|name| letters_and_digits(name, "CUSA", 5)),
                not_games: &["gp", "ac"],
            },
            "PS5" => Self {
                code: Some(|name| letters_and_digits(name, "PPSA", 5)),
                not_games: &["gp", "ac"],
            },
            "PSVITA" => Self {
                code: Some(|name| {
                    let (letters, digits) = name.split_at_checked(4).unwrap_or_default();
                    letters.chars().all(|c| c.is_ascii_uppercase())
                        && letters_and_digits(name, letters, 5)
                        && !digits.is_empty()
                }),
                not_games: &["gp", "ac"],
            },
            _ => return None,
        })
    }

    fn game(&self, file: &Path) -> Option<Rom> {
        let name = file.file_name()?.to_str()?;
        if !name.eq_ignore_ascii_case("eboot.bin") {
            return None;
        }
        let folder = file.parent()?;
        let folder_name = folder.file_name()?.to_str()?;
        if self.code.is_some_and(|is_code| !is_code(folder_name)) {
            return None;
        }
        // The PlayStation 3 keeps it over the folder of the program, the others in one of its own.
        let about = [
            folder.join("sce_sys").join("param.sfo"),
            folder.parent()?.join("PARAM.SFO"),
        ];
        let about = (about.iter()).find_map(|path| Some(sfo(&small(path)?)));
        let field = |name: &str| about.as_ref()?.get(name).cloned();
        if field("CATEGORY").is_some_and(|kind| self.not_games.contains(&kind.as_str())) {
            return None;
        }
        let title = match field("TITLE") {
            Some(title) => clean(&title),
            // Without it, only a folder that says it is a game is taken for one.
            None if self.code.is_some() => folder_name.to_owned(),
            None => return None,
        };
        Some(Rom {
            title,
            path: file.to_path_buf(),
            discs: vec![file.to_path_buf()],
        })
    }
}

/// The title a `.pbp` of the PSP or the PlayStation has inside.
fn title_in_pbp(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut header = [0u8; 16];
    file.read_exact(&mut header).ok()?;
    if &header[..4] != b"\0PBP" {
        return None;
    }
    let (start, end) = (number(&header, 8)?, number(&header, 12)?);
    let size = end
        .checked_sub(start)
        .filter(|&size| u64::from(size) < MAX_TEXT)?;
    file.seek(SeekFrom::Start(u64::from(start))).ok()?;
    let mut inner = vec![0; size as usize];
    file.read_exact(&mut inner).ok()?;
    let title = clean(sfo(&inner).get("TITLE")?);
    (!title.is_empty()).then_some(title)
}

/// The texts of a `PARAM.SFO`: a table of entries, pointing to a table of names and one of values.
fn sfo(bytes: &[u8]) -> HashMap<String, String> {
    const ENTRIES: usize = 0x14;
    const ENTRY: usize = 16;
    /// Text that ends in a zero.
    const TEXT: u16 = 0x0204;
    let read = || {
        let is_sfo = bytes.get(..4)? == b"\0PSF";
        let (names, values) = (number(bytes, 8)? as usize, number(bytes, 12)? as usize);
        let count = number(bytes, 16)? as usize;
        let entry = |at: usize| {
            let at = ENTRIES + at * ENTRY;
            let short =
                |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
            let name = text(bytes.get(names.checked_add(short(at)? as usize)?..)?);
            if short(at + 2)? != TEXT {
                return None;
            }
            let length = number(bytes, at + 4)? as usize;
            let start = values.checked_add(number(bytes, at + 12)? as usize)?;
            let value = text(bytes.get(start..start.checked_add(length)?)?);
            Some((name, value))
        };
        // One for each entry there is room for, whatever the file says.
        let count = count.min(bytes.len() / ENTRY);
        is_sfo.then(|| (0..count).filter_map(entry).collect())
    };
    read().unwrap_or_default()
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Up to the first zero.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Titles of the store come with trademarks and broken in lines.
fn clean(title: &str) -> String {
    let title = title.replace(['™', '®', '©'], "");
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn small(path: &Path) -> Option<Vec<u8>> {
    if fs::metadata(path).ok()?.len() > MAX_TEXT {
        return None;
    }
    fs::read(path).ok()
}

fn extension(path: &Path) -> String {
    (path.extension())
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn stem(path: &Path) -> String {
    (path.file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
    };

    use super::{disc_of, readable, scan, sfo, title};

    /// A folder of its own for each test, gone with it.
    struct Folder(PathBuf);

    impl Folder {
        fn with(files: &[(&str, &[u8])]) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("uroboros-roms-{}-{number}", std::process::id());
            let root = std::env::temp_dir().join(name);
            for (path, bytes) in files {
                let path = root.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, bytes).unwrap();
            }
            Self(root)
        }

        /// The title, the file opened and how many discs.
        fn scan(&self, system: &str, extensions: &[&str]) -> Vec<(String, String, usize)> {
            (scan(&self.0, system, extensions, true).unwrap().into_iter())
                .map(|rom| {
                    let path = rom.path.strip_prefix(&self.0).unwrap();
                    let path = path.to_string_lossy().replace('\\', "/");
                    (rom.title, path, rom.discs.len())
                })
                .collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn found(title: &str, path: &str, discs: usize) -> (String, String, usize) {
        (title.to_owned(), path.to_owned(), discs)
    }

    /// Every field is text here, as the titles are.
    fn param_sfo(fields: &[(&str, &str)]) -> Vec<u8> {
        let (mut names, mut values, mut entries) = (Vec::new(), Vec::new(), Vec::new());
        for (name, value) in fields {
            entries.extend((names.len() as u16).to_le_bytes());
            entries.extend(0x0204_u16.to_le_bytes());
            entries.extend((value.len() as u32 + 1).to_le_bytes());
            entries.extend((value.len() as u32 + 1).to_le_bytes());
            entries.extend((values.len() as u32).to_le_bytes());
            names.extend(name.bytes().chain([0]));
            values.extend(value.bytes().chain([0]));
        }
        let names_at = 20 + entries.len() as u32;
        let values_at = names_at + names.len() as u32;
        let mut file = b"\0PSF\x01\x01\0\0".to_vec();
        for number in [names_at, values_at, fields.len() as u32] {
            file.extend(number.to_le_bytes());
        }
        [file, entries, names, values].concat()
    }

    #[test]
    fn a_disc_is_one_game_however_many_tracks_it_has() {
        let cue = b"FILE \"Wipeout (Track 1).bin\" BINARY\r\n  TRACK 01\r\nFILE \"Wipeout (Track 2).bin\" BINARY\r\n";
        let folder = Folder::with(&[
            ("Wipeout.cue", cue),
            ("Wipeout (Track 1).bin", b""),
            ("Wipeout (Track 2).bin", b""),
            ("notes.txt", b""),
        ]);
        assert_eq!(
            folder.scan("PS1", &["cue", "bin"]),
            [found("Wipeout", "Wipeout.cue", 1)]
        );
        // PCSX2 does not read a list of tracks: the first one is the game.
        assert_eq!(
            folder.scan("PS2", &["bin"]),
            [found("Wipeout", "Wipeout (Track 1).bin", 1)]
        );
    }

    #[test]
    fn the_discs_of_a_game_are_one_game() {
        let folder = Folder::with(&[
            ("Chrono Cross (USA) (Disc 2).chd", b""),
            ("Chrono Cross (USA) (Disc 1).chd", b""),
            ("Chrono Cross (Europe) (Disc 1).chd", b""),
            ("Grandia/Grandia.m3u", b"Grandia CD1.cue\nGrandia CD2.cue\n"),
            (
                "Grandia/Grandia CD1.cue",
                b"FILE \"Grandia CD1.bin\" BINARY",
            ),
            (
                "Grandia/Grandia CD2.cue",
                b"FILE \"Grandia CD2.bin\" BINARY",
            ),
            ("Grandia/Grandia CD1.bin", b""),
            ("Grandia/Grandia CD2.bin", b""),
        ]);
        assert_eq!(
            folder.scan("PS1", &["chd", "m3u", "cue", "bin"]),
            [
                found("Chrono Cross", "Chrono Cross (Europe) (Disc 1).chd", 1),
                found("Chrono Cross", "Chrono Cross (USA) (Disc 1).chd", 2),
                found("Grandia", "Grandia/Grandia.m3u", 1),
            ]
        );
    }

    #[test]
    fn installed_games_are_named_by_the_console() {
        let game = param_sfo(&[("CATEGORY", "DG"), ("TITLE", "Demon's Souls®")]);
        let data = param_sfo(&[("CATEGORY", "GD"), ("TITLE", "Demon's Souls")]);
        let folder = Folder::with(&[
            ("disc/BLUS30443/PS3_GAME/PARAM.SFO", &game),
            ("disc/BLUS30443/PS3_GAME/USRDIR/EBOOT.BIN", b""),
            ("disc/BLUS30443/PS3_GAME/USRDIR/data.bin", b""),
            ("dev_hdd0/game/BLUS30443/PARAM.SFO", &data),
            ("dev_hdd0/game/BLUS30443/USRDIR/EBOOT.BIN", b""),
            ("dev_flash/EBOOT.BIN", b""),
            ("Journey.iso", b""),
        ]);
        assert_eq!(
            folder.scan("PS3", &["iso"]),
            [
                found(
                    "Demon's Souls",
                    "disc/BLUS30443/PS3_GAME/USRDIR/EBOOT.BIN",
                    1
                ),
                found("Journey", "Journey.iso", 1),
            ]
        );
        let vita = param_sfo(&[("CATEGORY", "gd"), ("TITLE", "Gravity\nRush")]);
        let folder = Folder::with(&[
            ("app/PCSF00024/eboot.bin", b""),
            ("app/PCSF00024/sce_sys/param.sfo", &vita),
            ("app/PCSF00024/data/other.bin", b""),
            ("vs0/app/NPXS10000X/eboot.bin", b""),
        ]);
        assert_eq!(
            folder.scan("PSVITA", &["bin"]),
            [found("Gravity Rush", "app/PCSF00024/eboot.bin", 1)]
        );
    }

    #[test]
    fn a_pbp_has_its_title_inside() {
        let inner = param_sfo(&[("TITLE", "Crisis Core")]);
        let mut pbp = b"\0PBP\0\0\x01\0".to_vec();
        pbp.extend(16_u32.to_le_bytes());
        pbp.extend((16 + inner.len() as u32).to_le_bytes());
        pbp.extend(&inner);
        let folder = Folder::with(&[("ULUS10336/EBOOT.PBP", &pbp), ("Lumines/EBOOT.PBP", b"")]);
        assert_eq!(
            folder.scan("PSP", &["pbp"]),
            [
                found("Crisis Core", "ULUS10336/EBOOT.PBP", 1),
                found("Lumines", "Lumines/EBOOT.PBP", 1),
            ]
        );
    }

    #[test]
    fn a_cut_param_sfo_has_no_fields() {
        let whole = param_sfo(&[("TITLE", "Ico")]);
        assert_eq!(sfo(&whole)["TITLE"], "Ico");
        for length in 0..whole.len() {
            assert!(sfo(&whole[..length]).len() <= 1);
        }
        assert!(
            sfo(b"\0PSF\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff")
                .is_empty()
        );
    }

    #[test]
    fn tells_the_number_of_a_disc() {
        let disc = |stem: &str| disc_of(stem).map(|(rest, number)| format!("{rest}|{number}"));
        assert_eq!(disc("Ys (Japan) (Disc 2)").as_deref(), Some("Ys (Japan)|2"));
        assert_eq!(disc("Ys [CD 1 of 2] v2").as_deref(), Some("Ys v2|1"));
        assert_eq!(disc("Lunar - Disc 3").as_deref(), Some("Lunar|3"));
        assert_eq!(disc("Lunar CD2").as_deref(), Some("Lunar|2"));
        assert_eq!(disc("Zelda (Side B)").as_deref(), Some("Zelda|2"));
        assert_eq!(disc("Sonic CD"), None);
        assert_eq!(disc("Disco Elysium"), None);
        assert_eq!(disc("Seaside 2"), None);
        assert_eq!(disc("Dark Side 2 Adventure"), None);
    }

    #[test]
    fn writes_the_title_as_the_game_has_it() {
        assert_eq!(
            readable("Legend of Zelda, The - Ocarina of Time"),
            "The Legend of Zelda: Ocarina of Time"
        );
        assert_eq!(readable("Spider-Man"), "Spider-Man");
        let title = |path: &str| title(Path::new(path));
        assert_eq!(
            title(r"D:\N64\Mario Kart 64 (USA) (Rev 1).z64"),
            "Mario Kart 64"
        );
        assert_eq!(title(r"D:\DC\Shenmue (Europe)\disc.gdi"), "Shenmue");
        assert_eq!(
            title(r"D:\WiiU\Pikmin 3 [AC3E01]\code\pikmin.rpx"),
            "Pikmin 3"
        );
        assert_eq!(title(r"D:\PS1\Lunar - Disc 1.chd"), "Lunar");
    }
}
