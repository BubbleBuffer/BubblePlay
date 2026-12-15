//! Admin mode as one switch for both install layouts (the app's Settings switch and the tray menu).
//!
//! A per-user install has no protected part to turn on: Admin mode then re-installs the running version in the
//! protected layout, from the signed release (the same checks as an update; the same version is accepted, an older
//! one never), through the installer's `/ADMINMODE`, with its one administrator prompt. Nothing from the user's
//! own folder is ever run elevated. Turning it off in the protected layout runs the protected setup script, which
//! switches Admin mode off first and then removes the protected part with one prompt.

use super::*;

const SYSTEM_POWERSHELL: &str = "System32\\WindowsPowerShell\\v1.0\\powershell.exe";
const DETACHED_PROCESS: u32 = 0x0000_0008;

/// `tray` sits in `%LOCALAPPDATA%\Programs\BubblePlay`, the folder of a per-user install.
pub(super) fn is_user_install(tray: &Path) -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let folder = PathBuf::from(local).join("Programs").join("BubblePlay");
    tray.parent().is_some_and(|dir| {
        dir.to_string_lossy()
            .eq_ignore_ascii_case(&folder.to_string_lossy())
    })
}

impl Updater {
    fn own_image() -> Option<PathBuf> {
        std::env::current_exe().ok()
    }

    /// The tray menu or the app asked for Admin mode in a per-user install.
    pub fn begin_admin_on(&mut self, session_active: bool) {
        let per_user = Self::own_image().is_some_and(|own| is_user_install(&own));
        if !self.enabled || !per_user || self.pending_admin || self.worker.is_some() {
            return;
        }
        if self.held.is_some() || session_active {
            tracing::warn!("Admin mode waits: an installer or a session is running");
            return;
        }
        self.pending_admin = true;
        self.admin_failed = false;
        self.start_check();
    }

    /// A request for the protected layout's tray (the helper needs the tray's own prompt): taken by the tray loop.
    pub fn take_admin_request(&mut self) -> Option<bool> {
        self.admin_request.take()
    }

    /// `admin-on` / `admin-off` from the app.
    pub(super) fn admin_command(&mut self, on: bool, session_active: bool) {
        let Some(own) = Self::own_image() else {
            return;
        };
        if is_user_install(&own) {
            if on {
                self.begin_admin_on(session_active);
            }
        } else if bubbleplay_host::admin_agent::trust::is_under_program_files(&own) {
            if on {
                self.admin_request = Some(true);
            } else if !session_active {
                leave_protected_layout();
            }
        }
    }

    /// After a check that was started for Admin mode: start the installer with `/ADMINMODE`, or say why not.
    pub(super) fn after_admin_check(&mut self) {
        if !self.pending_admin {
            return;
        }
        if self.status.available().is_some() {
            match self.launch_installer() {
                Ok(()) => return,
                Err(message) => tracing::warn!("Admin mode installer not started: {message}"),
            }
        }
        // No signed release to download (none published yet, offline, refused): the switch goes back to where
        // it was and the installed program is untouched. Running the setup file again with the choice changed
        // switches the mode without any download.
        self.admin_failed = true;
        self.pending_admin = false;
        update_fetch::discard(&self.dir);
        self.status = Status::Idle;
    }

    /// The installer of an Admin mode request ended while this tray lives on (the prompt was declined or setup
    /// failed): nothing changed, so nothing stays on offer.
    pub(super) fn admin_installer_ended(&mut self) {
        if self.pending_admin {
            self.pending_admin = false;
            update_fetch::discard(&self.dir);
            self.status = Status::Idle;
        }
    }

    #[cfg(test)]
    pub(super) fn admin_failed(&self) -> bool {
        self.admin_failed
    }
}

/// Runs the protected setup script for the per-user layout. It quits this tray, asks once, and starts the new one.
fn leave_protected_layout() {
    let Some(root) = bubbleplay_host::admin_agent::trust::program_files() else {
        return;
    };
    let install = root.join("BubblePlay");
    let script = install.join("setup-tray.ps1");
    if let Err(error) = bubbleplay_host::secure_helper::trust::protected_install_file(&script) {
        tracing::warn!(%error, "the protected setup script is not trusted");
        return;
    }
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_default();
    let started = Command::new(system.join(SYSTEM_POWERSHELL))
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .args(["-PerUser", "-SourceDir"])
        .arg(&install)
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn();
    if let Err(error) = started {
        tracing::warn!(%error, "Admin mode off did not start");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_users_own_install_folder_counts_as_a_per_user_install() {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA"));
        let inside = local
            .join("Programs")
            .join("BubblePlay")
            .join("bubbleplay_tray.exe");
        assert!(is_user_install(&inside));
        for outside in [
            local
                .join("Programs")
                .join("BubblePlay2")
                .join("bubbleplay_tray.exe"),
            local
                .join("Programs")
                .join("BubblePlay")
                .join("sub")
                .join("bubbleplay_tray.exe"),
            local.join("Temp").join("bubbleplay_tray.exe"),
        ] {
            assert!(!is_user_install(&outside), "{}", outside.display());
        }
    }
}
