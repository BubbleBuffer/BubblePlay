//! Elevated agent repair: only the script of the package an administrator
//! installed may be run, and only after its protection is verified.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use super::run_elevated_and_wait;

/// The tray can repair only the package already installed by an administrator.
pub fn agent_update_script() -> Result<PathBuf> {
    Ok(bubbleplay_host::admin_agent::trust::program_files()
        .context("Program Files missing; run the new release's setup-tray.ps1 again")?
        .join("BubblePlay")
        .join("setup-tray.ps1"))
}

pub fn validate_agent_update_script(script: &Path) -> Result<()> {
    let expected = agent_update_script()?;
    if !script
        .to_string_lossy()
        .eq_ignore_ascii_case(&expected.to_string_lossy())
    {
        bail!(
            "agent repair requires {}; run the new release's setup-tray.ps1 again",
            expected.display()
        );
    }
    bubbleplay_host::secure_helper::trust::protected_install_file(script)
        .context("agent repair files are not protected; run the new release's setup-tray.ps1 again")
}

/// Validate the actual script and source directory before reaching the public
/// elevation primitive. All elevated inputs come from the protected install.
pub fn run_agent_update(script: &Path) -> Result<u32> {
    validate_agent_update_script(script)?;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_System, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let text = unsafe { SHGetKnownFolderPath(&FOLDERID_System, KF_FLAG_DEFAULT, None) }
        .context("resolve Windows System32")?;
    let system = unsafe { text.to_string() };
    unsafe { CoTaskMemFree(Some(text.0.cast())) };
    let powershell = PathBuf::from(system?).join(r"WindowsPowerShell\v1.0\powershell.exe");
    let dir = script.parent().context("setup directory missing")?;
    let params = format!(
        "-NoProfile -ExecutionPolicy Bypass -File \"{}\" -AgentOnly -SourceDir \"{}\"",
        script.display(),
        dir.display()
    );
    run_elevated_and_wait(&powershell, &params, dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_update_refuses_script_outside_protected_program_files_before_elevation() {
        let script = std::env::temp_dir().join("setup-tray.ps1");
        let error = run_agent_update(&script).unwrap_err();
        assert!(error
            .to_string()
            .contains("run the new release's setup-tray.ps1 again"));
    }
}
