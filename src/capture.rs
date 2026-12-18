//! Screen capture of the primary monitor through GDI `BitBlt`.
//!
//! The overlay grabs the composited desktop right before it is shown, blurs
//! it (see [`crate::blur`]) and uses that as its backdrop, which is what makes
//! the "live frosted glass over the desktop" effect work on every Windows
//! version and GPU.

use core::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

pub struct Capture {
    pub width: usize,
    pub height: usize,
    /// Tightly packed RGBA pixels (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

/// Size of the primary monitor in physical pixels. The process must be
/// per-monitor DPI aware for these to be real pixels — `platform::set_dpi_aware`
/// takes care of that before the window is created.
pub fn primary_monitor_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

/// Grabs the primary monitor. Returns `None` when GDI gives up (for example
/// on a secure desktop); callers fall back to a synthetic backdrop.
pub fn capture_screen() -> Option<Capture> {
    unsafe {
        let (w, h) = primary_monitor_size();
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen_dc = GetDC(ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(ptr::null_mut(), screen_dc);
            return None;
        }

        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // negative height = top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        let mut bits: *mut c_void = ptr::null_mut();
        let bmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
            return None;
        }

        let old = SelectObject(mem_dc, bmp);
        let ok = BitBlt(mem_dc, 0, 0, w, h, screen_dc, 0, 0, SRCCOPY | CAPTUREBLT) != 0;

        let mut rgba = Vec::new();
        if ok {
            let count = (w as usize) * (h as usize);
            rgba.reserve_exact(count * 4);
            let src = std::slice::from_raw_parts(bits as *const u8, count * 4);
            for px in src.chunks_exact(4) {
                // The DIB is BGRA and its alpha byte is typically 0 -> force opaque.
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }

        SelectObject(mem_dc, old);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
        ReleaseDC(ptr::null_mut(), screen_dc);

        if ok {
            Some(Capture {
                width: w as usize,
                height: h as usize,
                rgba,
            })
        } else {
            None
        }
    }
}
