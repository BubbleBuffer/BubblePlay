//! Whose processes may use the Devices pipe: the user's SID for the DACL, and which program is served.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};

use windows::core::PWSTR;
use windows::Win32::Foundation::{LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Pipes::GetNamedPipeClientProcessId;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::os_error;
use crate::admin_agent::trust::{is_under_program_files, is_user_install, process_image_path};

/// This process's image, in the form [`process_image_path`] gives for a client.
pub(super) fn own_image() -> Option<PathBuf> {
    process_image_path(std::process::id())
}

/// The program an installed host serves: `bubbleplay_app.exe` in its own folder. `None` for a host
/// run from any other folder (a development build, the end-to-end tests), where the app is elsewhere.
pub fn installed_client() -> Option<PathBuf> {
    let own = own_image()?;
    (is_under_program_files(&own) || is_user_install(&own))
        .then(|| own.with_file_name("bubbleplay_app.exe"))
}

/// Whether the process at the other end of `pipe` runs `program`; any process may when it is `None`.
/// A refusal is logged.
pub(super) fn is_allowed(pipe: HANDLE, program: Option<&Path>) -> bool {
    let Some(program) = program else {
        return true;
    };
    let mut pid = 0u32;
    // SAFETY: connected pipe handle of the caller; valid out-pointer.
    if unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) }.is_err() {
        return false;
    }
    let allowed = process_image_path(pid).is_some_and(|image| {
        image
            .to_string_lossy()
            .eq_ignore_ascii_case(&program.to_string_lossy())
    });
    if !allowed {
        tracing::warn!("Devices pipe refused a program that is not the installed app");
    }
    allowed
}

pub(super) fn sid_string(sid: PSID) -> io::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: valid SID; text freed with LocalFree.
    unsafe { ConvertSidToStringSidW(sid, &mut text) }.map_err(os_error)?;
    // SAFETY: NUL-terminated string from the API.
    let result = unsafe { text.to_string() }
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "SID is not UTF-16"));
    // SAFETY: allocated by ConvertSidToStringSidW.
    let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    result
}

/// The string SID of the user this process runs as.
pub fn current_user_sid() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: out-pointer valid; handle owned below.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.map_err(os_error)?;
    // SAFETY: fresh token handle.
    let token = unsafe { OwnedHandle::from_raw_handle(token.0 as _) };
    // u64 elements keep TOKEN_USER aligned.
    let mut buffer = vec![0u64; 64];
    let mut returned = 0u32;
    // SAFETY: buffer is writable for its byte length.
    unsafe {
        GetTokenInformation(
            HANDLE(token.as_raw_handle() as _),
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            (buffer.len() * 8) as u32,
            &mut returned,
        )
    }
    .map_err(os_error)?;
    // SAFETY: GetTokenInformation filled an aligned TOKEN_USER at the start.
    let user = unsafe { &*(buffer.as_ptr() as *const TOKEN_USER) };
    sid_string(user.User.Sid)
}
