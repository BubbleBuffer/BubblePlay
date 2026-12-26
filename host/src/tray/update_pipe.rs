//! The only way for the app to ask the tray for an update step: a named pipe that only the current user can open,
//! served by this tray. Before a command is read, the process on the other end is checked: it must be the
//! installed `bubbleplay_app.exe`, the file next to this tray in the protected Program Files folder. Any other
//! process of the user is disconnected without a byte read, so no file or message of the user's can start an
//! install. Commands: `apply`, `check`, `auto-on`, `auto-off` (one line each).

use std::ffi::c_void;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};

#[cfg(not(feature = "update-test"))]
use bubbleplay_host::admin_agent::trust::{
    is_under_program_files, is_user_install, process_image_path,
};
use bubbleplay_host::devices_pipe::{current_user_sid, pipe_sddl};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    ReadFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
};
#[cfg(not(feature = "update-test"))]
use windows::Win32::System::Pipes::GetNamedPipeClientProcessId;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::CreateMutexW;

const MAX_COMMAND: usize = 32;
/// Held while this PC hosts a session; setup looks for it again after the administrator prompt.
pub const HOST_SESSION_MUTEX: &str = "Local\\BubblePlay.Tray.HostSession";

/// The host-session mutex: exists exactly while a session is active (setup refuses to stop anything then).
#[derive(Default)]
pub struct SessionMutex(Option<HANDLE>);

impl SessionMutex {
    pub fn sync(&mut self, active: bool) {
        match (active, self.0) {
            (true, None) => {
                let name = wide(HOST_SESSION_MUTEX);
                // SAFETY: NUL-terminated name; the handle is closed on release or drop.
                self.0 = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.ok();
            }
            (false, Some(handle)) => {
                // SAFETY: the handle was created by us and is closed once.
                unsafe { CloseHandle(handle).ok() };
                self.0 = None;
            }
            _ => {}
        }
    }
}

impl Drop for SessionMutex {
    fn drop(&mut self) {
        self.sync(false);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeCommand {
    Apply,
    Check,
    AutoCheck(bool),
    AdminMode(bool),
}

/// Parses one command line; anything else is ignored.
pub fn parse_command(text: &str) -> Option<PipeCommand> {
    match text.trim() {
        "apply" => Some(PipeCommand::Apply),
        "check" => Some(PipeCommand::Check),
        "auto-on" => Some(PipeCommand::AutoCheck(true)),
        "auto-off" => Some(PipeCommand::AutoCheck(false)),
        "admin-on" => Some(PipeCommand::AdminMode(true)),
        "admin-off" => Some(PipeCommand::AdminMode(false)),
        _ => None,
    }
}

#[cfg(not(feature = "update-test"))]
/// Whether the process image `client` is the installed app: `bubbleplay_app.exe` beside the tray `own`, and the
/// folder is the protected Program Files one or the user's own install folder (nothing elevated runs from there). Pure, so the table test can try the refusals.
pub fn client_is_installed_app(client: &Path, own: &Path, trusted_folder: bool) -> bool {
    let Some(folder) = own.parent() else {
        return false;
    };
    trusted_folder
        && client
            .to_string_lossy()
            .eq_ignore_ascii_case(&folder.join("bubbleplay_app.exe").to_string_lossy())
}

/// The pipe name for this user. The app builds the same name from the user name.
pub fn pipe_name(user: &str) -> String {
    format!(r"\\.\pipe\bubbleplay-update-v1-{}", user.to_lowercase())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Starts the server thread. Returns the commands it accepts, or `None` (and logs why) when the pipe cannot be
/// created; the tray menu still works without it.
pub fn start() -> Option<Receiver<PipeCommand>> {
    let own = std::env::current_exe().ok()?;
    let user = std::env::var("USERNAME").ok()?;
    let sid = current_user_sid().ok()?;
    let sddl = wide(&pipe_sddl(&sid));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: NUL-terminated SDDL; the descriptor is freed after the pipe exists.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    };
    converted.ok()?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let name = wide(&pipe_name(&user));
    // SAFETY: NUL-terminated name; attributes outlive the call. The first instance flag fails the call when
    // another process already owns the name.
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(PIPE_ACCESS_DUPLEX.0 | FILE_FLAG_FIRST_PIPE_INSTANCE.0),
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            256,
            256,
            0,
            Some(&attributes),
        )
    };
    // SAFETY: allocated by the conversion above; the pipe keeps its own copy.
    unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    if pipe.is_invalid() {
        tracing::warn!(
            "the update pipe could not be created: {}",
            std::io::Error::last_os_error()
        );
        return None;
    }
    let (tx, rx) = channel();
    let handle = pipe.0 as usize;
    std::thread::Builder::new()
        .name("update-pipe".to_owned())
        .spawn(move || serve(HANDLE(handle as *mut c_void), &own, &tx))
        .ok()?;
    Some(rx)
}

fn serve(pipe: HANDLE, own: &Path, tx: &Sender<PipeCommand>) {
    loop {
        // SAFETY: valid server pipe handle, blocking mode, no overlapped I/O. An error with the client already
        // connected is fine; any other error ends the server.
        let connected = unsafe { ConnectNamedPipe(pipe, None) };
        if let Err(error) = connected {
            if error.code() != windows::Win32::Foundation::ERROR_PIPE_CONNECTED.to_hresult() {
                tracing::warn!("the update pipe stopped: {error}");
                // SAFETY: the handle is ours and not used again.
                unsafe { CloseHandle(pipe).ok() };
                return;
            }
        }
        if client_allowed(pipe, own) {
            if let Some(command) = read_command(pipe) {
                if tx.send(command).is_err() {
                    return;
                }
            }
        }
        // SAFETY: valid server pipe handle; the next client connects to the same instance.
        unsafe { DisconnectNamedPipe(pipe).ok() };
    }
}

/// The update end-to-end build takes commands from any process of the same user (the pipe's own access list still
/// admits nobody else): there is no installed app on the runner to send them.
#[cfg(feature = "update-test")]
fn client_allowed(_pipe: HANDLE, _own: &Path) -> bool {
    true
}

#[cfg(not(feature = "update-test"))]
fn client_allowed(pipe: HANDLE, own: &Path) -> bool {
    let mut pid = 0u32;
    // SAFETY: valid pipe handle and out-pointer.
    if unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) }.is_err() {
        return false;
    }
    let Some(image) = process_image_path(pid) else {
        return false;
    };
    let folder = is_under_program_files(own) || is_user_install(own);
    client_is_installed_app(&image, own, folder)
}

fn read_command(pipe: HANDLE) -> Option<PipeCommand> {
    let mut buffer = [0u8; MAX_COMMAND];
    let mut used = 0usize;
    while used < MAX_COMMAND {
        let mut got = 0u32;
        // SAFETY: the slice is writable memory of the stated length.
        let read = unsafe { ReadFile(pipe, Some(&mut buffer[used..]), Some(&mut got), None) };
        if read.is_err() || got == 0 {
            break;
        }
        used += got as usize;
        if buffer[..used].contains(&b'\n') {
            break;
        }
    }
    parse_command(std::str::from_utf8(&buffer[..used]).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "update-test"))]
    #[test]
    fn only_the_installed_app_is_accepted() {
        let own = Path::new(r"C:\Program Files\BubblePlay\bubbleplay_tray.exe");
        let app = Path::new(r"c:\program files\bubbleplay\BUBBLEPLAY_APP.EXE");
        assert!(client_is_installed_app(app, own, true));
        assert!(!client_is_installed_app(app, own, false));
        for other in [
            r"C:\Users\x\AppData\Local\Temp\bubbleplay_app.exe",
            r"C:\Program Files\BubblePlay\other.exe",
            r"C:\Program Files\BubblePlay2\bubbleplay_app.exe",
            r"C:\Windows\System32\cmd.exe",
        ] {
            assert!(
                !client_is_installed_app(Path::new(other), own, true),
                "{other}"
            );
        }
    }

    #[test]
    fn commands_parse_and_garbage_is_ignored() {
        assert_eq!(parse_command("apply\n"), Some(PipeCommand::Apply));
        assert_eq!(
            parse_command("auto-off\r\n"),
            Some(PipeCommand::AutoCheck(false))
        );
        assert_eq!(
            parse_command("admin-on"),
            Some(PipeCommand::AdminMode(true))
        );
        assert_eq!(
            parse_command("admin-off"),
            Some(PipeCommand::AdminMode(false))
        );
        assert_eq!(parse_command("install"), None);
        assert_eq!(parse_command(""), None);
    }
}
