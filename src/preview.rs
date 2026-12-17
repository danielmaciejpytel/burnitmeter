//! Development only: draws the interface with fixed data and saves pictures, so it can be
//! compared with the original pixel by pixel. Built with `--features preview`.

use crate::limits::{Limit, Snapshot};
use crate::{hint, menu, paint, tray};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Runs when `REF_OUT` names the output folder; `REF_TIME` is the reading time.
pub fn run() -> bool {
    let Some(folder) = std::env::var_os("REF_OUT").map(PathBuf::from) else { return false };
    let _ = std::fs::create_dir_all(&folder);
    let time = std::env::var("REF_TIME").ok().and_then(|text| text.parse::<i64>().ok()).unwrap_or(0) * 1000;
    let limit = |name: &str, used, reset| Limit { name: name.into(), used, reset: Some(reset) };
    let data = |limits| Some(Snapshot { time, limits, cached: false, claude_desktop: false });
    if std::env::var_os("REF_EMPTY").is_some() {
        tray::set_preview(None, None);
    } else {
        tray::set_preview(
            data(vec![limit("7 dni", 45.0, 1797688800)]),
            data(vec![limit("5 h", 0.0, 1797525484), limit("7 dni", 100.0, 1797665230)]),
        );
    }
    for (name, claude, codex) in [
        ("55_0", Some(55.0), Some(0.0)),
        ("100_100", Some(100.0), Some(100.0)),
        ("37_82", Some(37.0), Some(82.0)),
        ("none", None, None),
        ("3_99", Some(3.0), Some(99.0)),
    ] {
        let _ = std::fs::write(folder.join(format!("icon_{name}.rgba")), paint::icon_bytes(claude, codex));
    }
    unsafe {
        let (_, work) = menu::monitor(POINT { x: 0, y: 0 });
        let backdrop = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW, crate::wide("Static").as_ptr(), std::ptr::null(), WS_POPUP | WS_VISIBLE,
            work.right - 1100, work.bottom - 600, 1100, 600, std::ptr::null_mut(), std::ptr::null_mut(),
            tray::instance(), std::ptr::null(),
        );
        let dc = GetDC(backdrop);
        let brush = CreateSolidBrush(0x00C8_7800);
        let paint_backdrop = || {
            pump(100);
            FillRect(dc, &RECT { left: 0, top: 0, right: 1100, bottom: 600 }, brush);
        };
        paint_backdrop();
        menu::open(POINT { x: work.right - 900, y: work.bottom - 500 }, menu::Place::BelowRight);
        let window = find("BurnitmeterMenu");
        pump(200);
        shot(&folder.join("menu"), &[window]);
        menu::preview(3);
        pump(200);
        shot(&folder.join("menu_hover"), &[window]);
        for (index, name) in [(0, "submenu_claude"), (1, "submenu_codex")] {
            menu::preview(index);
            pump(300);
            let mut windows = Vec::new();
            each_window("BurnitmeterMenu", &mut windows);
            shot(&folder.join(name), &windows);
        }
        menu::close();
        paint_backdrop();
        hint::show(POINT { x: work.right - 500, y: work.bottom - 60 });
        pump(200);
        shot(&folder.join("hint"), &[find("BurnitmeterHint")]);
        DestroyWindow(tray::window());
    }
    true
}

fn find(class: &str) -> HWND {
    let mut windows = Vec::new();
    each_window(class, &mut windows);
    windows.first().copied().unwrap_or(std::ptr::null_mut())
}

fn each_window(class: &str, windows: &mut Vec<HWND>) {
    unsafe {
        let mut window = std::ptr::null_mut();
        loop {
            window = FindWindowExW(std::ptr::null_mut(), window, crate::wide(class).as_ptr(), std::ptr::null());
            if window.is_null() {
                break;
            }
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            if owner == std::process::id() {
                windows.push(window);
            }
        }
    }
}

fn pump(ms: u64) {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while std::time::Instant::now() < end {
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Saves the screen area of `windows` with a 12 pixel border as raw BGRA, with its size in the name.
fn shot(path: &Path, windows: &[HWND]) {
    unsafe {
        let mut area = RECT { left: i32::MAX, top: i32::MAX, right: i32::MIN, bottom: i32::MIN };
        for window in windows {
            let mut bounds: RECT = std::mem::zeroed();
            GetWindowRect(*window, &mut bounds);
            area.left = area.left.min(bounds.left - 12);
            area.top = area.top.min(bounds.top - 12);
            area.right = area.right.max(bounds.right + 12);
            area.bottom = area.bottom.max(bounds.bottom + 12);
        }
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        SelectObject(dc, bitmap);
        BitBlt(dc, 0, 0, width, height, screen, area.left, area.top, SRCCOPY);
        let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), (width * height * 4) as usize);
        let name = format!("{}.{width}x{height}.bgra", path.display());
        let _ = std::fs::write(name, pixels);
        DeleteDC(dc);
        DeleteObject(bitmap);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
}
