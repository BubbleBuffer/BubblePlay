//! Start-up guards for the installed programs: refuse to run from a half-finished install, and
//! keep a missing DLL from being searched in the user's PATH or the current directory.
use anyhow::{bail, Result};
use std::path::Path;

/// Written into the install folder when an install or update starts and removed only after
/// every step, agent included, succeeded. Mirrors host/scripts/setup-tray.ps1.
pub const INCOMPLETE_MARKER: &str = "install-incomplete.json";

/// Fails while the marker exists in the folder of `exe` or in its parent (helpers live in
/// `agent\`). Re-running setup completes the install and clears the marker.
pub fn refuse_if_incomplete(exe: &Path) -> Result<()> {
    for dir in exe.parent().into_iter().flat_map(Path::ancestors).take(2) {
        if dir.join(INCOMPLETE_MARKER).exists() {
            bail!(
                "the BubblePlay install in {} is incomplete (an install or update did not finish); run the setup again",
                dir.display()
            );
        }
    }
    Ok(())
}

/// Exit code of a program that has no window before it is running: an `Err` (an incomplete
/// install, for one) is written to its log, with the same text the secure helper logs, instead
/// of ending the process without a trace.
pub fn exit_code_logging(result: Result<i32>, name: &'static str, logs: &Path) -> i32 {
    result.unwrap_or_else(|error| {
        let _guard = crate::logging::global().is_none().then(|| {
            crate::logging::init(crate::logging::LogConfig::new(name, logs.to_path_buf()))
        });
        tracing::error!(error = %format!("{error:#}"), "{name} did not start");
        crate::logging::flush();
        1
    })
}

/// First thing in `main` of the elevated programs: later LoadLibrary calls search only the
/// application folder, System32 and explicitly added folders.
pub fn restrict_dll_search() {
    use windows::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
    };
    // SAFETY: plain process-wide setting without pointers.
    if let Err(error) = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) } {
        eprintln!("could not restrict the DLL search path: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_in_the_install_folder_or_its_parent_blocks_start() {
        let root = std::env::temp_dir().join(format!("bp-install-guard-{}", std::process::id()));
        let agent = root.join("agent");
        std::fs::create_dir_all(&agent).unwrap();
        let exe = agent.join("helper.exe");
        assert!(refuse_if_incomplete(&exe).is_ok());
        std::fs::write(root.join(INCOMPLETE_MARKER), "{}").unwrap();
        assert!(refuse_if_incomplete(&exe).is_err());
        assert!(refuse_if_incomplete(&root.join("tray.exe")).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
