//! Keeps the app up to date from the releases on GitHub.
//!
//! The installer, made by Velopack, puts the app in a folder of its own. From there it looks for a
//! newer release, downloads it while it is in use and installs it when it closes, so an update is
//! never waited for. Run from anywhere else, such as a build on this computer, it does nothing.

use std::{env, sync::mpsc, thread, time::Duration};

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{prelude::*, *};
use tokio::sync::mpsc::unbounded_channel;
use velopack::{UpdateCheck, UpdateManager, VelopackApp, VelopackAsset, sources::GithubSource};

use crate::{config, state::AppState};

const REPOSITORY: &str = "https://github.com/coelhomarcus/uroboros";
pub const RELEASES: &str = "https://github.com/coelhomarcus/uroboros/releases/latest";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The app may stay open for days, so looking only when it starts is not enough.
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Not installed, so there is nothing to update.
    NotInstalled,
    Idle,
    Checking,
    /// How much of it, in percent.
    Downloading(i16),
    UpToDate,
    /// Downloaded, with this version. It is installed when the app closes.
    Ready(String),
    Failed(String),
}

pub struct Updates {
    manager: Option<UpdateManager>,
    phase: Phase,
    downloaded: Option<VelopackAsset>,
    /// The app closes only to open again in the new version.
    reopens: bool,
}

struct GlobalUpdates(Entity<Updates>);

impl Global for GlobalUpdates {}

/// Answers the installer, which runs the app with arguments of its own and waits for it to end.
/// Nothing else may happen before this. True when an update has just been installed.
pub fn startup() -> bool {
    let mut updated = false;
    let mut app = VelopackApp::build()
        // Opened while another Uroboros is, updating from this one would close the first. See
        // `install_pending`.
        .set_auto_apply_on_startup(false)
        .on_restarted(|_| updated = true);
    // Velopack has the hook only on Windows, the only system the app is installed on.
    #[cfg(windows)]
    {
        app = app.on_before_uninstall_fast_callback(|_| forget_autostart());
    }
    app.run();
    drop(app);
    updated
}

/// Installs an update that was downloaded but not installed, as when Windows shuts down with the
/// app open, and opens the app again. Only for when no other Uroboros is open.
pub fn install_pending() {
    let Some(manager) = manager() else { return };
    if let Some(update) = manager.get_update_pending_restart() {
        let args: Vec<String> = env::args().skip(1).collect();
        if let Err(error) = manager.apply_updates_and_restart_with_args(&update, args) {
            eprintln!("cannot install the downloaded update: {error}");
        }
    }
}

/// None when the app was not installed.
fn manager() -> Option<UpdateManager> {
    // A test run has nothing to do with the app the user installed.
    if config::is_overridden() {
        return None;
    }
    UpdateManager::new(GithubSource::new(REPOSITORY, None, false), None, None).ok()
}

pub fn init(cx: &mut App) {
    let manager = manager();
    let is_installed = manager.is_some();
    let updates = cx.new(|_| Updates {
        phase: if is_installed {
            Phase::Idle
        } else {
            Phase::NotInstalled
        },
        manager,
        downloaded: None,
        reopens: false,
    });
    cx.set_global(GlobalUpdates(updates.clone()));
    if !is_installed {
        return;
    }
    forget_autostart();
    let closing = updates.downgrade();
    cx.on_app_quit(move |cx| {
        closing
            .update(cx, |updates, _| updates.install_on_exit())
            .ok();
        async {}
    })
    .detach();
    let updates = updates.downgrade();
    cx.spawn(async move |cx| {
        loop {
            let looked = updates.update(cx, |updates, cx| {
                if !AppState::get(cx).config.manual_updates {
                    updates.check(cx);
                }
            });
            if looked.is_err() {
                return;
            }
            cx.background_executor().timer(CHECK_INTERVAL).await;
        }
    })
    .detach();
}

pub fn phase(cx: &App) -> Phase {
    cx.global::<GlobalUpdates>().0.read(cx).phase.clone()
}

/// Looks for a newer release now, because the user asked.
pub fn check_now(cx: &mut App) {
    let updates = cx.global::<GlobalUpdates>().0.clone();
    updates.update(cx, |updates, cx| updates.check(cx));
}

/// Closes the app to install the update, and opens it again.
pub fn restart(cx: &mut App) {
    let updates = cx.global::<GlobalUpdates>().0.clone();
    updates.update(cx, |updates, _| updates.reopens = true);
    cx.quit();
}

/// For the top of the window, once there is something to install.
pub fn ready_button(cx: &App) -> Option<Button> {
    let Phase::Ready(version) = phase(cx) else {
        return None;
    };
    Some(
        Button::new("install-update")
            .primary()
            .icon(IconName::CircleArrowUp)
            .label("Atualizar")
            .tooltip(format!(
                "O Uroboros {version} já foi baixado. Clique para reiniciar nele."
            ))
            .on_click(|_, _, cx| restart(cx)),
    )
}

impl Updates {
    fn set_phase(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.phase = phase;
        cx.refresh_windows();
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        let is_busy = matches!(
            self.phase,
            Phase::Checking | Phase::Downloading(_) | Phase::Ready(_)
        );
        let Some(manager) = self.manager.clone().filter(|_| !is_busy) else {
            return;
        };
        self.set_phase(Phase::Checking, cx);
        let (progress, mut steps) = unbounded_channel();
        let work = cx
            .background_executor()
            .spawn(async move { fetch(&manager, progress) });
        cx.spawn(async move |this, cx| {
            // Ends with the download, or at once when there is nothing to download.
            while let Some(percent) = steps.recv().await {
                this.update(cx, |this, cx| {
                    this.set_phase(Phase::Downloading(percent), cx);
                })
                .ok();
            }
            let result = work.await;
            this.update(cx, |this, cx| {
                let phase = match result {
                    Ok(Some(update)) => {
                        let version = update.Version.clone();
                        this.downloaded = Some(update);
                        Phase::Ready(version)
                    }
                    Ok(None) => Phase::UpToDate,
                    Err(error) => Phase::Failed(error.to_string()),
                };
                this.set_phase(phase, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Velopack waits for this process to end and then replaces it.
    fn install_on_exit(&mut self) {
        let (Some(manager), Some(update)) = (&self.manager, self.downloaded.take()) else {
            return;
        };
        let installed =
            manager.wait_exit_then_apply_updates(&update, true, self.reopens, Vec::<String>::new());
        if let Err(error) = installed {
            eprintln!("cannot install the update: {error}");
        }
    }
}

/// Older versions could start with Windows, to wait in the notification area for a game to start.
/// The entry they left would now open the window at every sign-in.
fn forget_autostart() {
    #[cfg(windows)]
    forget_autostart_on_windows();
}

#[cfg(windows)]
fn forget_autostart_on_windows() {
    use windows_registry::CURRENT_USER;
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED_KEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const VALUE: &str = "Uroboros";
    for path in [RUN_KEY, APPROVED_KEY] {
        if let Ok(key) = CURRENT_USER.create(path)
            && key.get_value(VALUE).is_ok()
        {
            key.remove_value(VALUE).ok();
        }
    }
}

/// Blocks while it looks for a newer release and downloads it. None when there is none.
fn fetch(
    manager: &UpdateManager,
    progress: tokio::sync::mpsc::UnboundedSender<i16>,
) -> Result<Option<VelopackAsset>> {
    let UpdateCheck::UpdateAvailable(update) = manager.check_for_updates()? else {
        return Ok(None);
    };
    progress.send(0).ok();
    // Velopack only speaks to the channels of the standard library, which cannot be awaited.
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for percent in receiver {
            progress.send(percent).ok();
        }
    });
    manager.download_updates(&update, Some(sender))?;
    Ok(Some(update.TargetFullRelease))
}
