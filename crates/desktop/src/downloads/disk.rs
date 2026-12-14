//! What the disks of this computer have room for.

use std::path::{Path, PathBuf};

use windows::{Win32::Storage::FileSystem::GetDiskFreeSpaceExW, core::HSTRING};

/// Bytes free for this user on the disk of `path`, which may not exist yet.
pub fn free_space(path: &Path) -> Option<u64> {
    let existing: PathBuf = path.ancestors().find(|dir| dir.is_dir())?.to_path_buf();
    let mut free = 0;
    // SAFETY: the name and the number outlive the call.
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(existing.as_os_str()),
            Some(&mut free),
            None,
            None,
        )
        .ok()?;
    }
    Some(free)
}

#[cfg(test)]
mod tests {
    use super::free_space;

    #[test]
    fn measures_the_disk_of_a_folder_not_made_yet() {
        let folder = std::env::temp_dir()
            .join("uroboros-never-made")
            .join("game");
        assert!(free_space(&folder).is_some_and(|free| free > 0));
    }
}
