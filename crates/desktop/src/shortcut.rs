//! Windows shortcuts: those Uroboros puts on the desktop to start a game through it, so that its
//! session is measured, and those the user chose to start a game, read to know what they open.

use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use image::{
    DynamicImage, ExtendedColorType, ImageEncoder as _, RgbaImage,
    codecs::{
        ico::{IcoEncoder, IcoFrame},
        png::PngEncoder,
    },
    imageops::{self, FilterType},
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
        },
        UI::Shell::{
            FOLDERID_Desktop, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
        },
    },
    core::{HSTRING, Interface as _},
};

/// The sizes Windows picks from, for the desktop, lists and the taskbar.
const ICON_SIZES: [u32; 4] = [256, 48, 32, 16];

pub struct Shortcut {
    /// Where the `.lnk` goes.
    pub path: PathBuf,
    pub program: PathBuf,
    pub arguments: String,
    pub description: String,
    pub icon: Option<PathBuf>,
}

/// Writes the shortcut, over one of the same name. Blocks: run it off the main thread.
pub fn create(shortcut: &Shortcut) -> Result<()> {
    let _com = Com::init()?;
    // SAFETY: COM is ready on this thread for as long as `_com` lives, and every string handed
    // over outlives its call.
    unsafe {
        let Shortcut {
            path,
            program,
            arguments,
            description,
            icon,
        } = shortcut;
        let link = link(program, arguments, description, icon.as_deref())?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(path.as_os_str()), true)?;
    }
    Ok(())
}

/// A shortcut not saved anywhere yet.
///
/// # Safety
///
/// COM has to be ready on this thread, as [`Com`] makes it.
pub unsafe fn link(
    program: &Path,
    arguments: &str,
    description: &str,
    icon: Option<&Path>,
) -> Result<IShellLinkW> {
    // SAFETY: as the caller says; every string handed over outlives its call.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(program.as_os_str()))?;
        link.SetArguments(&HSTRING::from(arguments))?;
        if let Some(dir) = program.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        link.SetDescription(&HSTRING::from(description))?;
        if let Some(icon) = icon {
            link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
        }
        Ok(link)
    }
}

/// The program a shortcut opens. `None` for one that opens an address, or that cannot be read.
/// Blocks.
pub fn target(path: &Path) -> Option<PathBuf> {
    let _com = Com::init().ok()?;
    // SAFETY: as in `create`; the buffer is as long as the length passed with it.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)
            .ok()?;
        let mut buffer = [0u16; 1024];
        link.GetPath(&mut buffer, std::ptr::null_mut(), 0).ok()?;
        let length = buffer.iter().position(|&c| c == 0)?;
        let target = PathBuf::from(String::from_utf16_lossy(&buffer[..length]));
        (!target.as_os_str().is_empty()).then_some(target)
    }
}

/// The user's desktop, wherever Windows keeps it, as when OneDrive holds it.
pub fn desktop() -> Option<PathBuf> {
    // SAFETY: the path Windows returns is freed once copied.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok()?;
        let desktop = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.0 as *const _));
        desktop
    }
}

/// The name of the file for a game, without what Windows refuses in one.
pub fn file_name(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_end_matches(['.', ' ']);
    // Windows device names stay reserved even with a file extension.
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
    }) {
        return format!("_{name}");
    }
    if name.is_empty() {
        "Jogo".to_owned()
    } else {
        name.to_owned()
    }
}

/// Writes `image` as an icon, centred on a transparent square so that a cover keeps its shape.
/// Blocks.
pub fn write_icon(image: &DynamicImage, path: &Path) -> Result<()> {
    let largest = ICON_SIZES[0];
    let fitted = image
        .resize(largest, largest, FilterType::Lanczos3)
        .to_rgba8();
    let mut square = RgbaImage::new(largest, largest);
    let x = (largest - fitted.width()) / 2;
    let y = (largest - fitted.height()) / 2;
    imageops::overlay(&mut square, &fitted, i64::from(x), i64::from(y));

    let mut frames = Vec::new();
    for size in ICON_SIZES {
        let frame = imageops::resize(&square, size, size, FilterType::Lanczos3);
        let mut png = Vec::new();
        PngEncoder::new(Cursor::new(&mut png)).write_image(
            frame.as_raw(),
            size,
            size,
            ExtendedColorType::Rgba8,
        )?;
        frames.push(IcoFrame::with_encoded(
            png,
            size,
            size,
            ExtendedColorType::Rgba8,
        )?);
    }
    let mut ico = Vec::new();
    IcoEncoder::new(&mut ico).encode_images(&frames)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, ico).with_context(|| format!("cannot write {}", path.display()))
}

/// COM for the current thread, given back when dropped.
pub struct Com;

impl Com {
    pub fn init() -> Result<Self> {
        // SAFETY: balanced by `CoUninitialize` in `drop`, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: this thread initialised COM in `init`.
        unsafe { CoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, RgbaImage};

    use super::{Shortcut, create, file_name, target, write_icon};

    #[test]
    fn names_the_file_after_the_game() {
        assert_eq!(file_name("Hades"), "Hades");
        assert_eq!(file_name("What? A/B: Part 2..."), "What A B Part 2");
        assert_eq!(file_name("***"), "Jogo");
    }

    #[test]
    fn a_shortcut_opens_what_it_was_made_for() {
        let dir = std::env::temp_dir().join(format!("uroboros-lnk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = std::env::current_exe().unwrap();
        let path = dir.join("Game.lnk");
        create(&Shortcut {
            path: path.clone(),
            program: program.clone(),
            arguments: "--play 42".into(),
            description: "Jogar".into(),
            icon: None,
        })
        .unwrap();
        assert_eq!(
            target(&path).map(|found| found.to_string_lossy().to_lowercase()),
            Some(program.to_string_lossy().to_lowercase())
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn writes_an_icon_windows_reads() {
        let dir = std::env::temp_dir().join(format!("uroboros-icon-{}", std::process::id()));
        let path = dir.join("cover.ico");
        let cover = DynamicImage::ImageRgba8(RgbaImage::new(300, 450));
        write_icon(&cover, &path).unwrap();
        let icon = image::open(&path).unwrap();
        assert_eq!((icon.width(), icon.height()), (256, 256));
        std::fs::remove_dir_all(dir).ok();
    }
}
