//! Setup says in `%LOCALAPPDATA%\BubblePlay\logs\setup.log` before it asks for administrator rights. The tray's own
//! requests (Admin mode on, agent repair; both only with a protected install) leave the same line.

use std::io::Write;
use std::path::{Path, PathBuf};

pub fn log_request(program: &Path) {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let dir = PathBuf::from(local).join("BubblePlay").join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("setup.log"))
    {
        let _ = writeln!(
            file,
            "{seconds}  Requesting administrator rights: tray starts {}",
            program.display()
        );
    }
}
