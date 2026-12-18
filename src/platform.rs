//! Win32 plumbing: DPI awareness, overlay window placement, the hidden shell
//! window (tray icon + popup menu + global hotkey), single-instance IPC, the
//! autostart registry entry and the shutdown/restart command itself.

use core::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM, ERROR_SUCCESS};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BringWindowToTop, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyMenu, DispatchMessageW, FindWindowW, GetCursorPos,
    GetForegroundWindow, GetMessageW, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowThreadProcessId, ICONINFO, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TrackPopupMenu, TranslateMessage, CREATESTRUCTW, WNDCLASSW, GWL_USERDATA,
    HWND_NOTOPMOST, HWND_TOPMOST, MF_CHECKED, MF_SEPARATOR, MF_STRING, SM_CXSCREEN, SM_CYSCREEN,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_NCCREATE, WM_NULL, WM_RBUTTONUP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{HICON, WINDOW_EX_STYLE, WINDOW_STYLE};

use crate::hotkey::Hotkey;
use crate::logline;

/// Window title of the overlay window; also how we find its HWND.
pub const OVERLAY_TITLE: &str = "MacSlide Overlay";

/// Window class of the hidden shell window (tray + hotkey message pump).
const SHELL_CLASS: &str = "MacSlide.Shell.Window";
const SHELL_TITLE: &str = "MacSlide Shell";

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "MacSlide";

// private window messages (only exchanged between our own processes/threads)
const WM_APP_SHOW: u32 = WM_APP + 10;
const WM_APP_EXIT: u32 = WM_APP + 11;
const WM_TRAY: u32 = WM_APP + 20;

const HOTKEY_ID: i32 = 0x4D53; // "MS"
const TRAY_UID: u32 = 1;

const MENU_OPEN: usize = 1;
const MENU_AUTOSTART: usize = 2;
const MENU_EXIT: usize = 3;

const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

/// Raw Win32 window handle stored as `isize` (`0` means "none") so the rest of
/// the app never has to touch raw pointers.
pub type WindowHandle = isize;

/// State shared between the egui main thread and the shell thread.
pub struct Shared {
    pub show_requested: AtomicBool,
    pub quit_requested: AtomicBool,
    pub ctx: OnceLock<egui::Context>,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            show_requested: AtomicBool::new(false),
            quit_requested: AtomicBool::new(false),
            ctx: OnceLock::new(),
        })
    }

    pub fn request_show(&self) {
        self.show_requested.store(true, Ordering::SeqCst);
        self.wake();
    }

    pub fn request_quit(&self) {
        self.quit_requested.store(true, Ordering::SeqCst);
        self.wake();
    }

    fn wake(&self) {
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn write_wide_buf(s: &str, buf: &mut [u16]) {
    let max = buf.len().saturating_sub(1);
    let mut i = 0;
    for unit in s.encode_utf16().take(max) {
        buf[i] = unit;
        i += 1;
    }
    buf[i] = 0;
}

fn to_hwnd(handle: WindowHandle) -> HWND {
    handle as HWND
}

// ---------------------------------------------------------------------------
// DPI + overlay window placement
// ---------------------------------------------------------------------------

/// Opts the process into per-monitor-v2 DPI awareness before any window is
/// created so monitor metrics and thread coordinates agree.
pub fn set_dpi_aware() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 as _);
    }
}

/// Finds the overlay window owned by this process.
pub fn find_overlay_window() -> WindowHandle {
    let title = wide(OVERLAY_TITLE);
    unsafe { FindWindowW(null(), title.as_ptr()) as WindowHandle }
}

/// Covers the primary monitor with the overlay, puts it above everything
/// (including the taskbar), and gives it keyboard focus. Returns the window
/// that had focus before so [`park_overlay`] can hand it back.
pub fn present_overlay(hwnd: WindowHandle) -> WindowHandle {
    unsafe {
        let hwnd = to_hwnd(hwnd);
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        let previous = GetForegroundWindow();
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        force_foreground(hwnd);
        previous as WindowHandle
    }
}

/// Moves the overlay back off-screen (still "visible" to Win32 so it can keep
/// receiving paint requests while idle) and returns focus to `previous`.
pub fn park_overlay(hwnd: WindowHandle, previous: WindowHandle) {
    unsafe {
        let hwnd = to_hwnd(hwnd);
        if previous != 0 {
            let _ = SetForegroundWindow(to_hwnd(previous));
        }
        let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, -32000, -32000, 8, 8, SWP_NOACTIVATE);
    }
}

fn force_foreground(hwnd: HWND) {
    unsafe {
        let fg = GetForegroundWindow();
        if fg == hwnd {
            return;
        }
        let fg_thread = if fg.is_null() {
            0
        } else {
            GetWindowThreadProcessId(fg, null_mut())
        };
        let this_thread = GetCurrentThreadId();
        let attached =
            fg_thread != 0 && fg_thread != this_thread && AttachThreadInput(this_thread, fg_thread, 1) != 0;
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if attached {
            AttachThreadInput(this_thread, fg_thread, 0);
        }
    }
}

// ---------------------------------------------------------------------------
// Shutdown / restart
// ---------------------------------------------------------------------------

/// Runs Windows' own `shutdown.exe` (`/s` or `/r`, no forced app kill, no
/// delay). Returns once the command was accepted.
pub fn spawn_shutdown(restart: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let exe = std::env::var_os("SystemRoot")
        .map(|root| {
            std::path::PathBuf::from(root)
                .join("System32")
                .join("shutdown.exe")
        })
        .unwrap_or_else(|| std::path::PathBuf::from("shutdown.exe"));
    let flag = if restart { "/r" } else { "/s" };
    let output = Command::new(&exe)
        .args([flag, "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match output {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            let code = out.status.code().unwrap_or(-1);
            Err(format!("Windows refused (code {code}). Try again."))
        }
        Err(err) => Err(format!("Couldn't run shutdown.exe ({err})")),
    }
}

// ---------------------------------------------------------------------------
// Autostart (HKCU Run key)
// ---------------------------------------------------------------------------

pub fn autostart_enabled() -> bool {
    unsafe {
        let sub = wide(RUN_KEY);
        let val = wide(RUN_VALUE);
        let mut buf = [0u16; 512];
        let mut size = (buf.len() * 2) as u32;
        let rc = RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        );
        rc == ERROR_SUCCESS
    }
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    unsafe {
        let sub = wide(RUN_KEY);
        let val = wide(RUN_VALUE);
        if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
            let command = format!("\"{}\" --autostart", exe.display());
            let command_w = wide(&command);
            let rc = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                val.as_ptr(),
                REG_SZ,
                command_w.as_ptr() as *const c_void,
                (command_w.len() * 2) as u32,
            );
            if rc == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("could not write the Run key (code {rc})"))
            }
        } else {
            let rc = RegDeleteKeyValueW(HKEY_CURRENT_USER, sub.as_ptr(), val.as_ptr());
            // 2 = ERROR_FILE_NOT_FOUND, i.e. already absent
            if rc == ERROR_SUCCESS || rc == 2 {
                Ok(())
            } else {
                Err(format!("could not remove the Run value (code {rc})"))
            }
        }
    }
}

/// If another MacSlide instance is running, forwards `--show` / `--exit` to
/// it and returns `true` (the caller should then just exit).
pub fn notify_existing(show: bool, exit: bool) -> bool {
    let class = wide(SHELL_CLASS);
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), null());
        if hwnd.is_null() {
            return false;
        }
        if exit {
            PostMessageW(hwnd, WM_APP_EXIT, 0, 0);
        } else if show {
            PostMessageW(hwnd, WM_APP_SHOW, 0, 0);
        }
        true
    }
}

// ---------------------------------------------------------------------------
// Shell thread: hidden window with tray icon, popup menu and global hotkey
// ---------------------------------------------------------------------------

struct ShellState {
    shared: Arc<Shared>,
    hwnd: HWND,
    hotkey_label: String,
    hotkey_ok: bool,
    icon: HICON,
    taskbar_created_msg: u32,
}

impl Drop for ShellState {
    fn drop(&mut self) {
        unsafe {
            if !self.icon.is_null() {
                DestroyIcon(self.icon);
            }
        }
    }
}

/// Spawns the shell thread. Returns immediately; failures are logged.
pub fn start_shell(shared: Arc<Shared>, hotkey: Hotkey) -> Result<(), String> {
    thread::Builder::new()
        .name("macslide-shell".into())
        .spawn(move || shell_thread(shared, hotkey))
        .map(|_| ())
        .map_err(|e| format!("failed to spawn shell thread: {e}"))
}

fn shell_thread(shared: Arc<Shared>, hotkey: Hotkey) {
    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class_name = wide(SHELL_CLASS);
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(shell_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let state = Box::new(ShellState {
            shared,
            hwnd: null_mut(),
            hotkey_label: hotkey.label.clone(),
            hotkey_ok: false,
            icon: create_tray_icon(),
            taskbar_created_msg: {
                let name = wide("TaskbarCreated");
                RegisterWindowMessageW(name.as_ptr())
            },
        });
        let state_ptr = Box::into_raw(state);

        let title = wide(SHELL_TITLE);
        let hwnd = CreateWindowExW(
            0 as WINDOW_EX_STYLE,
            class_name.as_ptr(),
            title.as_ptr(),
            0 as WINDOW_STYLE,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            state_ptr as *const c_void,
        );
        if hwnd.is_null() {
            logline!("shell window creation failed");
            drop(Box::from_raw(state_ptr));
            return;
        }
        (*state_ptr).hwnd = hwnd;

        let hotkey_ok = RegisterHotKey(hwnd, HOTKEY_ID, hotkey.modifiers, hotkey.vk) != 0;
        (*state_ptr).hotkey_ok = hotkey_ok;
        logline!("hotkey {} registered: {hotkey_ok}", hotkey.label);

        add_tray_icon(&mut *state_ptr);
        logline!("shell ready");

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // window destroyed -> ShellState already freed in WM_DESTROY
    }
}

unsafe fn tray_data(state: &ShellState) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = state.hwnd;
    nid.uID = TRAY_UID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = state.icon;
    let tip = if state.hotkey_ok {
        format!(
            "MacSlide \u{2014} {} opens the power menu",
            state.hotkey_label
        )
    } else {
        "MacSlide power menu".to_string()
    };
    write_wide_buf(&tip, &mut nid.szTip);
    nid
}

unsafe fn add_tray_icon(state: &mut ShellState) {
    let nid = tray_data(state);
    let ok = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
    logline!("tray icon added: {ok}");
}

unsafe fn remove_tray_icon(state: &mut ShellState) {
    let nid = tray_data(state);
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn quit_from_shell(state: &mut ShellState) {
    remove_tray_icon(state);
    state.shared.request_quit();
}

unsafe extern "system" fn shell_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = lparam as *const CREATESTRUCTW;
        if !cs.is_null() {
            SetWindowLongPtrW(hwnd, GWL_USERDATA, (*cs).lpCreateParams as isize);
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut ShellState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_APP_SHOW | WM_HOTKEY => {
            logline!("show requested (msg 0x{msg:04x})");
            state.shared.request_show();
            0
        }
        WM_APP_EXIT => {
            logline!("exit requested via IPC");
            quit_from_shell(state);
            0
        }
        WM_TRAY => {
            let event = (lparam & 0xFFFF) as u32;
            match event {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    logline!("tray icon clicked");
                    state.shared.request_show();
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => show_tray_menu(state),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            remove_tray_icon(state);
            UnregisterHotKey(hwnd, HOTKEY_ID);
            SetWindowLongPtrW(hwnd, GWL_USERDATA, 0);
            drop(Box::from_raw(ptr));
            PostQuitMessage(0);
            0
        }
        _ => {
            if state.taskbar_created_msg != 0 && msg == state.taskbar_created_msg {
                // Explorer restarted: put the tray icon back
                add_tray_icon(state);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

unsafe fn show_tray_menu(state: &mut ShellState) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }

    let open_label = if state.hotkey_ok {
        format!("Open power menu\t{}", state.hotkey_label)
    } else {
        "Open power menu".to_string()
    };
    let open_w = wide(&open_label);
    AppendMenuW(menu, MF_STRING, MENU_OPEN, open_w.as_ptr());

    let autostart_label = wide("Start with Windows");
    let autostart_flags = MF_STRING | if autostart_enabled() { MF_CHECKED } else { 0 };
    AppendMenuW(menu, autostart_flags, MENU_AUTOSTART, autostart_label.as_ptr());

    AppendMenuW(menu, MF_SEPARATOR, 0, null());

    let exit_label = wide("Exit MacSlide");
    AppendMenuW(menu, MF_STRING, MENU_EXIT, exit_label.as_ptr());

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(state.hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        state.hwnd,
        null(),
    );
    PostMessageW(state.hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);

    match cmd as usize {
        MENU_OPEN => state.shared.request_show(),
        MENU_AUTOSTART => {
            let enable = !autostart_enabled();
            match set_autostart(enable) {
                Ok(()) => logline!("autostart set to {enable}"),
                Err(err) => logline!("autostart change failed: {err}"),
            }
        }
        MENU_EXIT => quit_from_shell(state),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Tray icon: a 32x32 azure disc with the power glyph, drawn with signed
// distance fields so no icon file or resource compiler is needed.
// ---------------------------------------------------------------------------

const ICON_SIZE: usize = 32;

/// Returns 32x32 pixels as premultiplied BGRA (the layout `CreateDIBSection`
/// expects).
fn tray_icon_pixels() -> Vec<[u8; 4]> {
    let mut px = vec![[0u8; 4]; ICON_SIZE * ICON_SIZE];
    let c = 15.5f32;
    let radius = 14.6f32;

    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let fx = x as f32;
            let fy = y as f32;
            let dx = fx - c;
            let dy = fy - c;
            let dist = (dx * dx + dy * dy).sqrt();
            let cover = (radius - dist + 0.5).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }

            // background: light azure at the top -> saturated blue at the bottom
            let t = ((fy - (c - radius)) / (2.0 * radius)).clamp(0.0, 1.0);
            let mut r = 88.0 + (14.0 - 88.0) * t;
            let mut g = 172.0 + (104.0 - 172.0) * t;
            let mut b = 255.0 + (248.0 - 255.0) * t;

            // white power glyph, centred slightly below the disc centre
            let gx = fx - c;
            let gy = fy - (c + 1.0);
            let gd = (gx * gx + gy * gy).sqrt();

            // ring with a gap at the top
            let ring = {
                let full = (gd - 6.5).abs() - 1.5;
                let angle_from_top = gx.atan2(-gy).abs();
                let clearance = (angle_from_top - 0.62) * gd;
                full.max(-clearance)
            };
            // rounded vertical stem through the gap
            let stem = {
                let sy = gy.clamp(-9.6, -4.2);
                let ddy = gy - sy;
                (gx * gx + ddy * ddy).sqrt() - 1.5
            };
            let glyph = (0.5 - ring.min(stem)).clamp(0.0, 1.0);

            r += (252.0 - r) * glyph;
            g += (252.0 - g) * glyph;
            b += (255.0 - b) * glyph;

            let a = cover;
            let premul = |v: f32| (v * a).round().clamp(0.0, 255.0) as u8;
            px[y * ICON_SIZE + x] = [premul(b), premul(g), premul(r), (a * 255.0).round() as u8];
        }
    }
    px
}

fn create_tray_icon() -> HICON {
    let pixels = tray_icon_pixels();
    unsafe {
        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = ICON_SIZE as i32;
        bmi.bmiHeader.biHeight = -(ICON_SIZE as i32); // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return null_mut();
        }
        let mut bits: *mut c_void = null_mut();
        let color_bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if color_bmp.is_null() || bits.is_null() {
            DeleteDC(dc);
            return null_mut();
        }
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, ICON_SIZE * ICON_SIZE * 4);
        for (i, pixel) in pixels.iter().enumerate() {
            dst[i * 4..i * 4 + 4].copy_from_slice(pixel);
        }

        let mask_bmp = CreateBitmap(ICON_SIZE as i32, ICON_SIZE as i32, 1, 1, null());
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&info);

        DeleteObject(color_bmp as HGDIOBJ);
        if !mask_bmp.is_null() {
            DeleteObject(mask_bmp as HGDIOBJ);
        }
        DeleteDC(dc);
        icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icon_has_expected_shape() {
        let px = tray_icon_pixels();
        assert_eq!(px.len(), ICON_SIZE * ICON_SIZE);

        // corners are fully transparent (outside the disc)
        for (x, y) in [(0usize, 0usize), (31, 0), (0, 31), (31, 31)] {
            assert_eq!(px[y * ICON_SIZE + x][3], 0, "corner ({x},{y}) must be transparent");
        }
        // disc body is opaque and bluish
        let body = px[27 * ICON_SIZE + 15];
        assert_eq!(body[3], 255);
        assert!(body[0] > body[2], "body should be blue (BGRA)");
        // right side of the ring is white (the glyph)
        let ring = px[16 * ICON_SIZE + 22];
        assert!(ring[0] > 235 && ring[1] > 235 && ring[2] > 235, "ring pixel should be white: {ring:?}");
        // the top gap of the ring (off the stem) stays blue, not white
        let gap = px[10 * ICON_SIZE + 18];
        assert!(gap[2] < 150, "gap above the ring should stay blue (BGRA): {gap:?}");
        // the stem running through the gap is white
        let stem = px[8 * ICON_SIZE + 15];
        assert!(stem[0] > 225 && stem[1] > 225, "stem pixel should be white-ish: {stem:?}");
    }

    #[test]
    fn tray_icon_alpha_is_premultiplied() {
        // every pixel must satisfy channel <= alpha (premultiplied invariant)
        for p in tray_icon_pixels() {
            for c in 0..3 {
                assert!(
                    p[c] as u16 <= p[3] as u16 + 2,
                    "pixel {p:?} is not premultiplied"
                );
            }
        }
    }

    /// Touches the real HKCU Run key, so it is skipped by default. Run it
    /// manually with `cargo test autostart_roundtrip -- --ignored`.
    #[test]
    #[ignore]
    fn autostart_roundtrip() {
        let before = autostart_enabled();
        set_autostart(true).expect("enable autostart");
        assert!(autostart_enabled());
        set_autostart(false).expect("disable autostart");
        assert!(!autostart_enabled());
        if before {
            let _ = set_autostart(true);
        }
    }
}
