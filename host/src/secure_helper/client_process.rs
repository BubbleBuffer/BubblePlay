//! One handle for every identity check on a pipe client: the process is opened once, right
//! after `GetNamedPipeClientProcessId`, and its session, token SID and image path are all read
//! through that handle, so a PID that is reused between the checks cannot mix two processes.
use super::trust::{self, Handle};
use anyhow::{ensure, Result};
use std::{os::windows::ffi::OsStringExt, path::PathBuf};
use windows::core::PWSTR;
use windows::Win32::{
    Foundation::{HANDLE, WAIT_TIMEOUT},
    Security::{GetTokenInformation, TokenSessionId, TOKEN_QUERY},
    System::Threading::{
        OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, WaitForSingleObject,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    },
};

pub struct ClientProcess {
    pub pid: u32,
    process: Handle,
}

impl ClientProcess {
    pub fn open(pid: u32) -> Result<Self> {
        // SAFETY: plain query-only open; the handle is closed by `Handle`.
        let process = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
        }?;
        Ok(Self {
            pid,
            process: Handle(process),
        })
    }
    fn token(&self) -> Result<Handle> {
        let mut token = HANDLE::default();
        // SAFETY: valid process handle and out-pointer.
        unsafe { OpenProcessToken(self.process.0, TOKEN_QUERY, &mut token) }?;
        Ok(Handle(token))
    }
    pub fn session(&self) -> Result<u32> {
        let token = self.token()?;
        let (mut session, mut n) = (0u32, 0u32);
        // SAFETY: the out-pointer is a live u32 and the length matches.
        unsafe {
            GetTokenInformation(
                token.0,
                TokenSessionId,
                Some((&mut session as *mut u32).cast()),
                4,
                &mut n,
            )
        }?;
        Ok(session)
    }
    pub fn sid(&self) -> Result<String> {
        trust::token_sid(self.token()?.0)
    }
    pub fn image(&self) -> Result<PathBuf> {
        let mut buffer = vec![0u16; 32 * 1024];
        let mut len = buffer.len() as u32;
        // SAFETY: buffer/len describe writable memory.
        unsafe {
            QueryFullProcessImageNameW(
                self.process.0,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut len,
            )
        }?;
        Ok(PathBuf::from(std::ffi::OsString::from_wide(
            &buffer[..len as usize],
        )))
    }
    /// True while the process has not exited.
    pub fn alive(&self) -> bool {
        // SAFETY: valid handle opened with SYNCHRONIZE.
        let status = unsafe { WaitForSingleObject(self.process.0, 0) };
        status == WAIT_TIMEOUT
    }
    /// Session and SID must match the console user, and (for privileged servers) the image must
    /// sit in the protected install; the process must still be alive afterwards.
    pub fn admit(&self, session: u32, sid: &str, require_protected_image: bool) -> Result<()> {
        ensure!(
            self.session()? == session && self.sid()? == sid,
            "client identity mismatch"
        );
        if require_protected_image {
            let image = self.image()?;
            if let Err(error) = trust::protected_client_image(&image) {
                tracing::warn!(client_pid = self.pid, ?image, %error, "refusing unprotected client");
                return Err(error);
            }
        }
        ensure!(self.alive(), "client exited during admission");
        Ok(())
    }
}
