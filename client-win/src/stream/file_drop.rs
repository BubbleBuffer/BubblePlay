//! Files dropped on the session window, and files pasted with Ctrl+V: both go to the PC through
//! the file engine, as the web viewer does. A drop is an OLE drop target on the video window; the
//! drop point is mapped over the picture exactly like the pointer, so the PC drops the files where
//! the person let go.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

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
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

use super::paste_image::{clipboard_has_image, clipboard_image, ClipboardImage};
use super::paste_text::{clipboard_text, send_text};
use super::player::StreamSession;
use crate::input::geometry::{inside, on_chrome, video_content};
use crate::input::paste::Paste;
use crate::input::{protocol, Mode};
use crate::model::files::{DragMode, DragVeil};
use crate::net::{DropPoint, FileHub, InputLink, RemoteClipboard};

/// What is dragged over the window: how many items (folders too) and a MIME hint for each.
pub struct Drag {
    pub count: u32,
    pub types: Vec<String>,
}

/// Files are over a client point (physical pixels): whether they would be taken there.
pub type Over = Box<dyn Fn(&Drag, f64, f64) -> bool>;
/// Files were let go at a client point: whether they were taken.
pub type Dropped = Box<dyn Fn(Vec<PathBuf>, f64, f64) -> bool>;

/// How a drag over the window ended.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DragEnd {
    /// It left the window.
    Left,
    /// It is ending in a drop that is about to be handled: the veil goes, the view stays.
    Dropping,
    /// The drop was sent: the PC checks the view once, on the offer, and keeps the point.
    Dropped,
}

/// What the window does with files dragged over it. Platform thread only.
pub struct DropHooks {
    pub over: Over,
    pub leave: Box<dyn Fn(DragEnd)>,
    pub dropped: Dropped,
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    hooks: DropHooks,
    /// What is being dragged over the window, when it is files.
    drag: RefCell<Option<Drag>>,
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

    fn effect(&self, pt: &POINTL) -> DROPEFFECT {
        let (x, y) = self.client(pt);
        match self.drag.borrow().as_ref() {
            Some(drag) if (self.hooks.over)(drag, x, y) => DROPEFFECT_COPY,
            _ => DROPEFFECT_NONE,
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
        let paths = pdataobj.as_ref().map(dropped_paths).unwrap_or_default();
        *self.drag.borrow_mut() = (!paths.is_empty()).then(|| drag_of(&paths));
        if !effect.is_null() {
            // SAFETY: OLE passes a valid effect pointer.
            unsafe { *effect = self.effect(pt) };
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
            unsafe { *effect = self.effect(pt) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        *self.drag.borrow_mut() = None;
        (self.hooks.leave)(DragEnd::Left);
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
        *self.drag.borrow_mut() = None;
        (self.hooks.leave)(DragEnd::Dropping);
        let taken = !paths.is_empty() && (self.hooks.dropped)(paths, x, y);
        (self.hooks.leave)(DragEnd::Dropped);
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
            Ok(HANDLE(list)) if !list.is_null() => list_paths(HDROP(list)),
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
    pub fn register(hwnd: HWND, hooks: DropHooks) -> Result<Self> {
        let target: IDropTarget = Target { hwnd, hooks, drag: RefCell::new(None) }.into();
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

/// A MIME hint for a dragged file, as a browser would give it; folders and the unknown get none.
fn mime_of(path: &std::path::Path) -> &'static str {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        _ => "",
    }
}

/// What a drag of these paths shows: every item is counted, folders included.
fn drag_of(paths: &[PathBuf]) -> Drag {
    let types = paths
        .iter()
        .map(|path| if path.is_dir() { "" } else { mime_of(path) }.to_owned())
        .collect();
    Drag { count: paths.len() as u32, types }
}

/// Where files let go at a client point end up.
pub enum DropSpot {
    /// The PC's Downloads: outside the picture, in Game mode, or when the host takes no drops.
    Save,
    Drop(DropPoint),
    /// Over the picture while it is changing (no frame yet, a new monitor, a view settling).
    NotReady,
}

impl StreamSession {
    /// The spot on the PC's screen of a client point (physical pixels), the way the pointer maps
    /// it: over the picture, never over the app's own chrome, bound to the picture shown and the
    /// zoom view it was made with.
    pub fn drop_spot(&self, x: f64, y: f64) -> DropSpot {
        let Some(viewport) = self.video_rect else { return DropSpot::Save };
        if !inside(viewport, x, y)
            || on_chrome(self.capture.chrome(), x, y)
            || self.handles.input.desired_mode() == Mode::Game
        {
            return DropSpot::Save;
        }
        let size = self.input_link.snapshot();
        let Some((px, py)) = video_content(viewport, size.width, size.height)
            .and_then(|picture| protocol::absolute_point(picture, x, y))
        else {
            return DropSpot::NotReady;
        };
        let generation = self.presented_generation();
        match self.handles.controls.drop_view(generation) {
            Some(viewport_revision) if generation > 0 => {
                DropSpot::Drop(DropPoint { x: px, y: py, generation, viewport_revision })
            }
            _ => DropSpot::NotReady,
        }
    }

    /// The numbers behind a drop at a client point, for the log: the cursor, the video area and
    /// the picture in the window, the view of the frame on screen and the one asked for, and the
    /// point sent.
    pub fn drop_report(&self, x: f64, y: f64) -> serde_json::Value {
        let size = self.input_link.snapshot();
        let generation = self.presented_generation();
        let rect = |r: Option<crate::surface::Rect>| r.map(|r| serde_json::json!([r.x, r.y, r.w, r.h]));
        let picture = self
            .video_rect
            .and_then(|viewport| video_content(viewport, size.width, size.height))
            .map(|p| serde_json::json!([p.x, p.y, p.w, p.h]));
        let point = match self.drop_spot(x, y) {
            DropSpot::Drop(at) => serde_json::json!([at.x, at.y, at.generation, at.viewport_revision]),
            _ => serde_json::Value::Null,
        };
        serde_json::json!({
            "cursor": [x, y],
            "videoRect": rect(self.video_rect),
            "picture": picture,
            "inputSize": [size.width, size.height],
            "generation": generation,
            "view": self.handles.controls.view_report(generation),
            "point": point,
        })
    }

    /// Files are dragged over a client point: shows the veil the web viewer shows and tells the
    /// host where, and whether a drop would be taken. Without file transfer nothing shows.
    pub fn drag_over(&self, drag: &Drag, x: f64, y: f64) -> bool {
        let files = self.handles.controls.live().files();
        if !files.ready() {
            files.set_drag(None);
            files.hover(None);
            return false;
        }
        let (mode, spot) = match self.drop_spot(x, y) {
            DropSpot::Drop(at) if files.drop_capable() => (DragMode::Drop, Some(at)),
            DropSpot::NotReady => (DragMode::Blocked, None),
            _ => (DragMode::Save, None),
        };
        files.hover(spot.map(|at| (at, drag.types.as_slice())));
        // The view stands still while files are over it, so the spot shown is the spot dropped on.
        self.input_link.cursor_feed().hold_drag(true);
        let veil = DragVeil { mode, count: drag.count, x: x as f32, y: y as f32 };
        files.set_drag(Some(veil));
        mode != DragMode::Blocked
    }

    /// The drag left or ended: the veil goes and the host is told to stop showing the spot.
    pub fn drag_end(&self, end: DragEnd) {
        match end {
            DragEnd::Left | DragEnd::Dropped => self.input_link.cursor_feed().hold_drag(false),
            DragEnd::Dropping => {}
        }
        let files = self.handles.controls.live().files();
        files.set_drag(None);
        files.hover(None);
    }

    /// Files let go at a client point: dropped there when the host takes drops, otherwise saved
    /// in its Downloads. Folders are left out. Returns whether they were taken.
    pub fn drop_files(&self, paths: Vec<PathBuf>, x: f64, y: f64) -> bool {
        let files = self.handles.controls.live().files();
        if !files.ready() {
            return false;
        }
        match self.drop_spot(x, y) {
            DropSpot::Save => files.drop_files(paths, None),
            DropSpot::Drop(at) => files.drop_files(paths, Some(at)),
            DropSpot::NotReady => {
                files.reject_drop(paths, "drop-not-ready");
                return false;
            }
        }
        true
    }
}

/// Ctrl+V: when this computer's clipboard was copied after the PC's last copy, its files go to the
/// PC (it saves and pastes them), else its image (named like the web viewer names one), else its
/// text. Otherwise the key goes to the PC, which pastes its own clipboard; so does an image the
/// PC itself sent. Called at the key press, so it only looks and starts the work.
pub fn paste_taker(link: InputLink, files: FileHub, clipboard: RemoteClipboard) -> Paste {
    let copied = clipboard.clone();
    let take = Arc::new(move || {
        if !clipboard.local_is_newest() {
            return false;
        }
        if clipboard_has_files() || clipboard_has_image() {
            return files.ready() && take_files_or_image(&files, &clipboard);
        }
        match (clipboard.text_paste_flags(), clipboard_text()) {
            (Some(fresh), Some(text)) => send_text(&link, &text, fresh),
            _ => false,
        }
    });
    Paste {
        take,
        copy_sent: Arc::new(move || copied.copy_sent()),
    }
}

fn take_files_or_image(files: &FileHub, clipboard: &RemoteClipboard) -> bool {
    if clipboard_has_files() {
        let paths = clipboard_files();
        let taken = !paths.is_empty();
        if taken {
            files.paste_files(paths);
        }
        return taken;
    }
    let Some(image) = clipboard_image() else {
        return false;
    };
    if matches!(&image, ClipboardImage::Png(png) if clipboard.is_pcs_image(png)) {
        return false;
    }
    let files = files.clone();
    std::thread::spawn(move || {
        if let Some(png) = image.into_png() {
            files.paste_image(&png);
        }
    });
    true
}
