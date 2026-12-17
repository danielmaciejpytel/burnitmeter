//! Dark hint above the tray icon, shown half a second after the pointer arrives.

use crate::menu::{keep, monitor};
use crate::paint::{self, Canvas, Font, Scale};
use crate::tray::{self, timer};
use crate::wide;
use std::cell::RefCell;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, SetWindowRgn};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const DELAY_MS: u32 = 500;
const CHECK_MS: u32 = 100;
const REACH: i32 = 16;

enum State {
    Hidden,
    Waiting { anchor: POINT },
    Visible { anchor: POINT, window: HWND, font: Font, width: i32, height: i32 },
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State::Hidden) };
    static MESSAGE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// The pointer moved over the tray icon.
pub fn hover() {
    if crate::menu::is_open() {
        return hide();
    }
    STATE.with_borrow_mut(|state| {
        if matches!(state, State::Hidden) {
            *state = State::Waiting { anchor: tray::pointer() };
            timer::start(timer::HINT, DELAY_MS);
        }
    });
}

pub fn hide() {
    timer::stop(timer::HINT);
    if let State::Visible { window, .. } = STATE.replace(State::Hidden) {
        unsafe { DestroyWindow(window) };
    }
}

/// Runs only while the hint waits or is visible.
pub fn tick() {
    let current = STATE.with_borrow(|state| match state {
        State::Hidden => None,
        State::Waiting { anchor } => Some((*anchor, true)),
        State::Visible { anchor, .. } => Some((*anchor, false)),
    });
    let Some((anchor, waiting)) = current else { return timer::stop(timer::HINT) };
    let pointer = tray::pointer();
    if (pointer.x - anchor.x).abs() > REACH || (pointer.y - anchor.y).abs() > REACH {
        hide();
    } else if waiting {
        show(anchor);
        timer::start(timer::HINT, CHECK_MS);
    }
}

pub fn set_message(message: String) {
    if MESSAGE.replace(message.clone()) == message {
        return;
    }
    let anchor = STATE.with_borrow(|state| match state {
        State::Visible { anchor, .. } => Some(*anchor),
        _ => None,
    });
    if let Some(anchor) = anchor {
        show(anchor);
    }
}

pub fn show(anchor: POINT) {
    unsafe {
        let window = match STATE.replace(State::Hidden) {
            State::Visible { window, .. } => window,
            _ => create(anchor),
        };
        let scale = Scale::of(window);
        let font = Font::new(scale);
        let padding = scale.px(15);
        let width = MESSAGE.with_borrow(|message| font.measure(message).cx) + 2 * padding;
        let height = scale.px(28);
        let (_, work) = monitor(anchor);
        let x = keep(anchor.x - width / 2, width, work.left, work.right);
        let y = keep(anchor.y - height - padding, height, work.top, work.bottom);
        STATE.set(State::Visible { anchor, window, font, width, height });
        SetWindowRgn(window, paint::rounded_region(width, height, scale.px(5)), 0);
        SetWindowPos(window, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        InvalidateRect(window, std::ptr::null(), 0);
    }
}

fn create(position: POINT) -> HWND {
    unsafe {
        let class = wide("BurnitmeterHint");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: tray::instance(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        });
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST, class.as_ptr(), std::ptr::null(), WS_POPUP,
            position.x, position.y, 1, 1, std::ptr::null_mut(), std::ptr::null_mut(), tray::instance(), std::ptr::null(),
        )
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    if message == WM_ERASEBKGND {
        return 1;
    }
    if message == WM_PAINT {
        let painted = STATE.with_borrow(|state| {
            let State::Visible { font, width, height, .. } = state else { return false };
            Canvas::paint(window, *width, *height, |canvas| {
                let area = RECT { left: 0, top: 0, right: *width, bottom: *height };
                MESSAGE.with_borrow(|message| canvas.text(font, message, area, paint::TEXT, Some(paint::BACKGROUND), (0, 0)));
            });
            true
        });
        if painted {
            return 0;
        }
    }
    DefWindowProcW(window, message, first, second)
}
