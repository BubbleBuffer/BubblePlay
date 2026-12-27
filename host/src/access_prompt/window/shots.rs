//! Test helpers: a window captured with PrintWindow(PW_RENDERFULLCONTENT) into a BMP file, which
//! copies what DWM composes, so a window far outside every monitor can be pictured.

use super::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, GetDC, RedrawWindow, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ, RDW_ALLCHILDREN, RDW_ERASE,
    RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW,
};

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> i32;
}

const PW_RENDERFULLCONTENT: u32 = 0x2;

/// Writes a 32-bit BMP of `window` by asking it to paint itself into a memory bitmap, keeping
/// only `crop` (`[left, top, right, bottom]`, window pixels), which leaves the frame and shadow
/// out of the picture.
pub(super) unsafe fn capture_crop(window: HWND, path: &std::path::Path, crop: Option<[i32; 4]>) {
    let mut rect = RECT::default();
    GetWindowRect(window, &mut rect).expect("window rect");
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    let screen = GetDC(None);
    let dc = CreateCompatibleDC(Some(screen));
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let info = BITMAPINFO {
        bmiHeader: header,
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let bitmap =
        CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).expect("dib section");
    let old = SelectObject(dc, HGDIOBJ(bitmap.0));
    // Repaint everything now and let DWM compose a frame, so its copy is current.
    ignore(RedrawWindow(
        Some(window),
        None,
        None,
        RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW | RDW_FRAME,
    ));
    settle();
    ignore(DwmFlush());
    assert!(
        PrintWindow(window, dc, PW_RENDERFULLCONTENT) != 0,
        "PrintWindow failed"
    );
    let size = (width * height * 4) as usize;
    let pixels = std::slice::from_raw_parts(bits as *const u8, size).to_vec();
    SelectObject(dc, old);
    ignore(DeleteObject(bitmap.into()));
    ignore(DeleteDC(dc));
    ReleaseDC(None, screen);
    let [left, top, right, bottom] = crop.unwrap_or([0, 0, width, height]);
    let (out_width, out_height) = (right - left, bottom - top);
    let out_size = (out_width * out_height * 4) as usize;
    let mut file = Vec::with_capacity(54 + out_size);
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&((54 + out_size) as u32).to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&54u32.to_le_bytes());
    file.extend_from_slice(&40u32.to_le_bytes());
    file.extend_from_slice(&out_width.to_le_bytes());
    file.extend_from_slice(&out_height.to_le_bytes()); // positive: rows are written bottom-up
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&32u16.to_le_bytes());
    file.extend_from_slice(&[0; 24]);
    let rows = pixels
        .chunks(width as usize * 4)
        .skip(top as usize)
        .take(out_height as usize);
    for row in rows.rev() {
        file.extend_from_slice(&row[left as usize * 4..right as usize * 4]);
    }
    std::fs::write(path, file).expect("write bmp");
}

pub(super) unsafe fn settle() {
    let mut msg = MSG::default();
    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
        ignore(TranslateMessage(&msg));
        DispatchMessageW(&msg);
    }
}
