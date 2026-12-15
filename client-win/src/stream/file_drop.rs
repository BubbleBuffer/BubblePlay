//! Files dropped on the session window, and files pasted with Ctrl+V: both go to the PC through
//! the file engine, as the web viewer does. A drop is an OLE drop target on the video window; the
//! drop point is mapped over the picture exactly like the pointer, so the PC drops the files where
//! the person let go.

use std::cell::Cell;
use std::ffi::c_void;
use std::path::PathBuf;

use windows::core::{implement, Ref, Result};
use windows::Win32::Foundation::{HANDLE, HWND, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
    RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN;
use windows::Win32::Foundation::{LPARAM, WPARAM};

use super::player::StreamSession;
use crate::input::geometry::{inside, on_chrome, video_content};
use crate::input::protocol;
use crate::net::DropPoint;

/// Whether files dropped at a client point (physical pixels) would be taken.
pub type Ready = Box<dyn Fn(f64, f64) -> bool>;
/// Files dropped at a client point.
pub type Dropped = Box<dyn Fn(Vec<PathBuf>, f64, f64)>;

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    ready: Ready,
    dropped: Dropped,
    /// What is being dragged over the window carries files.
    files: Cell<bool>,
}

impl Target {
    fn client(&self, pt: &POINTL) -> (f64, f64) {
        let mut point = POINT { x: pt.x, y: pt.y };
        // SAFETY: `point` is a local; a failure leaves the screen point, which is only a guess.
        unsafe {
            let _moved = ScreenToClient(self.hwnd, &mut point);
        }
        (f64::from(point.x), f64::from(point.y))
    }

    fn effect(&self, pt: &POINTL, files: bool) -> DROPEFFECT {
        let (x, y) = self.client(pt);
        if files && (self.ready)(x, y) {
            DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        pdataobj: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = pdataobj.as_ref().is_some_and(has_files);
        self.files.set(files);
        if !effect.is_null() {
            // SAFETY: OLE passes a valid effect pointer.
            unsafe { *effect = self.effect(pt, files) };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        if !effect.is_null() {
            // SAFETY: OLE passes a valid effect pointer.
            unsafe { *effect = self.effect(pt, self.files.get()) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let paths = pdataobj.as_ref().map(dropped_paths).unwrap_or_default();
        let (x, y) = self.client(pt);
        let taken = !paths.is_empty() && (self.ready)(x, y);
        if taken {
            (self.dropped)(paths, x, y);
        }
        if !effect.is_null() {
            // SAFETY: OLE passes a valid effect pointer.
            unsafe { *effect = if taken { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        }
        Ok(())
    }
}

fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn has_files(data: &IDataObject) -> bool {
    let format = format();
    // SAFETY: `format` outlives the call.
    unsafe { data.QueryGetData(&format) }.is_ok()
}

/// The paths of a file list (CF_HDROP).
///
/// # Safety
/// `list` must be a valid HDROP for the whole call.
unsafe fn list_paths(list: HDROP) -> Vec<PathBuf> {
    // SAFETY: the caller's guarantee covers every call below.
    unsafe {
        let count = DragQueryFileW(list, u32::MAX, None);
        (0..count)
            .filter_map(|index| {
                let length = DragQueryFileW(list, index, None) as usize;
                let mut text = vec![0u16; length + 1];
                let written = DragQueryFileW(list, index, Some(&mut text)) as usize;
                (written > 0).then(|| PathBuf::from(String::from_utf16_lossy(&text[..written])))
            })
            .collect()
    }
}

fn dropped_paths(data: &IDataObject) -> Vec<PathBuf> {
    let format = format();
    // SAFETY: the medium is released after the paths are copied out.
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else {
            return Vec::new();
        };
        let paths = list_paths(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        paths
    }
}

/// The files on the local clipboard (copied in Explorer), empty when it holds none.
pub fn clipboard_files() -> Vec<PathBuf> {
    // SAFETY: the clipboard is open for the reads and closed again; the list belongs to it.
    unsafe {
        if IsClipboardFormatAvailable(u32::from(CF_HDROP.0)).is_err() || OpenClipboard(None).is_err() {
            return Vec::new();
        }
        let paths = match GetClipboardData(u32::from(CF_HDROP.0)) {
            Ok(HANDLE(list)) if !list.is_null() => list_paths(HDROP(list as *mut c_void)),
            _ => Vec::new(),
        };
        let _closed = CloseClipboard();
        paths
    }
}

/// Whether the local clipboard holds files, without reading them.
pub fn clipboard_has_files() -> bool {
    // SAFETY: only asks.
    unsafe { IsClipboardFormatAvailable(u32::from(CF_HDROP.0)).is_ok() }
}

/// The window's registration as a drop target; dropping it revokes the registration.
pub struct FileDropTarget(HWND);

impl FileDropTarget {
    /// Makes `hwnd` take dropped files. Platform thread only.
    pub fn register(hwnd: HWND, ready: Ready, dropped: Dropped) -> Result<Self> {
        let target: IDropTarget = Target { hwnd, ready, dropped, files: Cell::new(false) }.into();
        // SAFETY: the thread is the window's own; OLE keeps its own reference to the target.
        unsafe {
            OleInitialize(None)?;
            RegisterDragDrop(hwnd, &target)?;
        }
        Ok(Self(hwnd))
    }
}

impl Drop for FileDropTarget {
    fn drop(&mut self) {
        // SAFETY: the window was registered by `register`; a failed revoke leaves nothing to do.
        let _revoked = unsafe { RevokeDragDrop(self.0) };
    }
}

impl StreamSession {
    /// Whether the PC takes files now: the capability, no secure desktop, input ready.
    pub fn files_ready(&self) -> bool {
        self.handles.controls.live().files().ready()
    }

    /// The spot on the PC's screen of a client point (physical pixels), the way the pointer maps
    /// it: over the picture, never over the app's own chrome, bound to the picture shown and the
    /// zoom view it was made with. None when the point is not on the PC's screen or the view is
    /// changing.
    pub fn drop_point(&self, x: f64, y: f64) -> Option<DropPoint> {
        let viewport = self.video_rect?;
        if !inside(viewport, x, y) || on_chrome(self.capture.chrome(), x, y) {
            return None;
        }
        let size = self.input_link.snapshot();
        let picture = video_content(viewport, size.width, size.height)?;
        let (px, py) = protocol::absolute_point(picture, x, y)?;
        let generation = self.presented_generation();
        let viewport_revision = self.handles.controls.drop_view(generation)?;
        (generation > 0).then_some(DropPoint { x: px, y: py, generation, viewport_revision })
    }

    /// Files let go at a client point: dropped there when the host takes drops, otherwise saved
    /// in its Downloads.
    pub fn drop_files(&self, paths: Vec<PathBuf>, x: f64, y: f64) {
        let files = self.handles.controls.live().files();
        files.drop_files(paths, self.drop_point(x, y));
    }

    /// A plain Ctrl+V (the first press, not a repeat) while the remote PC has the keyboard and
    /// the local clipboard holds files: sends them to the PC (it saves and pastes them) and tells
    /// the caller to keep the key from the PC. Any other key press, and Ctrl+V with no files on
    /// the clipboard, is not taken and goes to the PC as always.
    pub fn take_paste(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
        let first_press = msg == WM_KEYDOWN && wparam.0 == 0x56 && lparam.0 & (1 << 30) == 0;
        // SAFETY: only reads the keyboard state of the calling thread.
        let plain = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
        let chord = plain(VK_CONTROL) && !plain(VK_MENU) && !plain(VK_SHIFT);
        if !(first_press && chord && self.captured() && self.files_ready() && clipboard_has_files()) {
            return false;
        }
        let paths = clipboard_files();
        let taken = !paths.is_empty();
        if taken {
            self.paste_files(paths);
        }
        taken
    }

    /// Files taken from the local clipboard by Ctrl+V: the PC saves and pastes them.
    pub fn paste_files(&self, paths: Vec<PathBuf>) {
        self.handles.controls.live().files().paste_files(paths);
    }
}
