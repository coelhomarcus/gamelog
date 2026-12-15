//! Installing a game that came as an installer, as Hydra does: the folders where installers put
//! games are read before it starts and again once it closes, and the game is what appeared or
//! changed there. Only the user starts an installer.

use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use windows::{
    Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
    core::HSTRING,
};

use super::unpack::{self, Outcome};
use crate::format;

/// What `GetDriveTypeW` answers for a disk of this computer, as opposed to a network or a CD.
const DRIVE_FIXED: u32 = 3;

/// The folders in each place, with when each last changed.
#[derive(Debug, Default, Clone)]
pub struct Snapshot(HashMap<PathBuf, Option<SystemTime>>);

/// Where installers put games: the folders of programs, `Games` on every disk of this computer
/// (where repacks suggest), and the folder of the downloads. Blocks.
pub fn places(downloads: &Path) -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
        .iter()
        .filter_map(env::var_os)
        .map(PathBuf::from)
        .collect();
    places.extend(env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Programs")));
    // SAFETY: takes nothing and only reads which letters are in use.
    let in_use = unsafe { GetLogicalDrives() };
    for letter in (0..26_u8).filter(|bit| in_use & (1 << bit) != 0) {
        let root = format!("{}:\\", char::from(b'A' + letter));
        // SAFETY: the string outlives the call, which only reads it.
        if unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) } == DRIVE_FIXED {
            places.push(PathBuf::from(root).join("Games"));
        }
    }
    places.push(downloads.to_path_buf());
    let mut seen = HashSet::new();
    places.retain(|place| seen.insert(format::fold(&place.to_string_lossy())));
    places
}

/// The folders in `places` as they are now. Blocks.
pub fn snapshot(places: &[PathBuf]) -> Snapshot {
    let mut folders = HashMap::new();
    for place in places {
        let Ok(entries) = fs::read_dir(place) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() {
                folders.insert(entry.path(), metadata.modified().ok());
            }
        }
    }
    Snapshot(folders)
}

/// The folders that appeared or changed from `before` to `after`.
pub fn changed(before: &Snapshot, after: &Snapshot) -> Vec<PathBuf> {
    let mut changed: Vec<PathBuf> = (after.0.iter())
        .filter(|(folder, modified)| before.0.get(*folder) != Some(*modified))
        .map(|(folder, _)| folder.clone())
        .collect();
    changed.sort();
    changed
}

/// What starts `game` among the folders an installer changed, and the folder it is in. Those named
/// like the game go first: an installer may also touch the folders of others. `apart` is the
/// folder of the download, whose programs install and do not play. Blocks.
pub fn found(changed: &[PathBuf], game: &str, apart: &Path) -> Option<(Outcome, PathBuf)> {
    let words: Vec<String> = (format::fold(game).split(|c: char| !c.is_alphanumeric()))
        .filter(|word| word.chars().count() >= 3)
        .map(str::to_owned)
        .collect();
    let is_named_like = |folder: &&PathBuf| {
        let name = folder
            .file_name()
            .map(|name| format::fold(&name.to_string_lossy()));
        name.is_some_and(|name| words.iter().any(|word| name.contains(word.as_str())))
    };
    let candidates: Vec<&PathBuf> = (changed.iter())
        .filter(|folder| !folder.starts_with(apart) && !apart.starts_with(folder))
        .collect();
    let named: Vec<&PathBuf> = candidates.iter().copied().filter(is_named_like).collect();
    let looked = if named.is_empty() { candidates } else { named };
    let mut programs: Vec<(PathBuf, PathBuf)> = Vec::new();
    for folder in looked {
        let found = match unpack::outcome_of_folder(folder) {
            Outcome::Program(program) => vec![program],
            Outcome::Choice(choices) => choices,
            _ => Vec::new(),
        };
        programs.extend(found.into_iter().map(|program| (program, folder.clone())));
    }
    match programs.len() {
        0 => None,
        1 => programs
            .pop()
            .map(|(program, folder)| (Outcome::Program(program), folder)),
        _ => {
            let folder = (programs.first()).map(|(_, folder)| folder.clone())?;
            let in_one = programs.iter().all(|(_, other)| *other == folder);
            let mut choices: Vec<PathBuf> = programs.into_iter().map(|(path, _)| path).collect();
            choices.sort();
            // From many folders, the place that holds them is what "Abrir pasta" shows.
            let folder = if in_one {
                folder
            } else {
                folder.parent().map_or(folder.clone(), Path::to_path_buf)
            };
            Some((Outcome::Choice(choices), folder))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let dir =
                env::temp_dir().join(format!("uroboros-install-{name}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn program(&self, path: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "program").unwrap();
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn finds_the_game_an_installer_put_in_a_new_folder() {
        let place = Place::new("new");
        place.program("Old Game/old.exe");
        let downloads = place.0.join("Persona 4 Golden");
        place.program("Persona 4 Golden/setup.exe");
        let places = vec![place.0.clone()];
        let before = snapshot(&places);
        place.program("Other Tool/tool.exe");
        place.program("P4G/P4G.exe");
        place.program("Persona 4 Golden Deluxe/P4G.exe");
        place.program("Persona 4 Golden Deluxe/unins000.exe");
        let changed = changed(&before, &snapshot(&places));
        assert!(!changed.contains(&place.0.join("Old Game")));
        let (outcome, folder) = found(&changed, "Persona 4 Golden", &downloads).unwrap();
        let deluxe = place.0.join("Persona 4 Golden Deluxe");
        assert_eq!(outcome, Outcome::Program(deluxe.join("P4G.exe")));
        assert_eq!(folder, deluxe);
    }

    #[test]
    fn asks_when_the_installer_left_many_programs_and_says_nothing_when_none() {
        let place = Place::new("many");
        let places = vec![place.0.clone()];
        let before = snapshot(&places);
        place.program("Yumi/Yumi.exe");
        place.program("Yumi/Yumi Editor.exe");
        let changed = changed(&before, &snapshot(&places));
        let (outcome, folder) =
            found(&changed, "Something Else", Path::new(r"Z:\nowhere")).unwrap();
        assert!(matches!(outcome, Outcome::Choice(choices) if choices.len() == 2));
        assert_eq!(folder, place.0.join("Yumi"));
        assert!(found(&[], "Yumi", Path::new(r"Z:\nowhere")).is_none());
    }
}
