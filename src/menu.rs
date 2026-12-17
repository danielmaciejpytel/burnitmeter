//! Tray menu: a main window and one submenu window, created when opened and
//! destroyed when closed. The main window keeps keyboard focus for both.

use crate::paint::{self, Canvas, Font, Scale};
use crate::tray;
use crate::wide;
use std::cell::RefCell;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Refresh,
    ConnectClaude,
    OpenClaude,
    OpenCodex,
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Account {
    Claude,
    Codex,
}

enum Item {
    Account(Account),
    Action(Command, &'static str),
    Separator,
}

const ITEMS: [Item; 9] = [
    Item::Account(Account::Claude),
    Item::Account(Account::Codex),
    Item::Separator,
    Item::Action(Command::Refresh, "Odśwież teraz"),
    Item::Action(Command::ConnectClaude, "Połącz konto Claude"),
    Item::Action(Command::OpenClaude, "Konto Claude – limity"),
    Item::Action(Command::OpenCodex, "Konto Codex – limity"),
    Item::Separator,
    Item::Action(Command::Exit, "Zakończ"),
];

const ROW: i32 = 28;
const ROW_WIDTH: i32 = 280;
const SEPARATOR: i32 = 6;
const EDGE: i32 = 2;
/// The window is wider than its rows, as in the original.
const EXTRA_WIDTH: i32 = 10;
const CORNER: i32 = 10;

const OPEN_TIMER: usize = 1;

struct Menu {
    window: HWND,
    scale: Scale,
    font: Font,
    hot: Option<usize>,
    tracking: bool,
    submenu: Option<Submenu>,
}

struct Submenu {
    window: HWND,
    owner: usize,
    lines: Vec<String>,
    width: i32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// Right button: above and to the left of the pointer, also over the taskbar.
    AboveLeft,
    /// Left button: below and to the right, kept inside the working area.
    BelowRight,
}

thread_local!(static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) });

fn with<R>(action: impl FnOnce(&mut Menu) -> R) -> Option<R> {
    // Windows may send messages while the menu is being painted; those get the default handling.
    MENU.with(|menu| menu.try_borrow_mut().ok()?.as_mut().map(action))
}

pub fn is_open() -> bool {
    MENU.with_borrow(Option::is_some)
}

/// Top of item `index`, and of the bottom edge for `ITEMS.len()`.
fn top(scale: Scale, index: usize) -> i32 {
    scale.px(EDGE)
        + ITEMS[..index]
            .iter()
            .map(|item| scale.px(if matches!(item, Item::Separator) { SEPARATOR } else { ROW }))
            .sum::<i32>()
}

fn main_size(scale: Scale) -> (i32, i32) {
    (scale.px(ROW_WIDTH + EXTRA_WIDTH), top(scale, ITEMS.len()) + scale.px(EDGE))
}

fn selectable(index: usize) -> bool {
    !matches!(ITEMS[index], Item::Separator)
}

fn label(index: usize) -> String {
    match &ITEMS[index] {
        Item::Account(account) => tray::heading(*account),
        Item::Action(_, text) => (*text).to_owned(),
        Item::Separator => String::new(),
    }
}

// -------------------------------------------------------------------- windows

fn create(owner: HWND, position: POINT, extended: u32) -> HWND {
    unsafe {
        let class = wide("BurnitmeterMenu");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: tray::instance(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        });
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | extended, class.as_ptr(), std::ptr::null(), WS_POPUP,
            position.x, position.y, 1, 1, owner, std::ptr::null_mut(), tray::instance(), std::ptr::null(),
        )
    }
}

fn place(window: HWND, x: i32, y: i32, width: i32, height: i32, scale: Scale, activate: bool) {
    unsafe {
        SetWindowRgn(window, paint::rounded_region(width, height, scale.px(CORNER)), 0);
        let flags = SWP_SHOWWINDOW | if activate { 0 } else { SWP_NOACTIVATE };
        SetWindowPos(window, HWND_TOPMOST, x, y, width, height, flags);
    }
}

/// Whole monitor and its working area at `point`.
pub fn monitor(point: POINT) -> (RECT, RECT) {
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST), &mut info);
        (info.rcMonitor, info.rcWork)
    }
}

/// Keeps a span of `size` inside `[from, to]`; the start wins when it does not fit.
pub fn keep(position: i32, size: i32, from: i32, to: i32) -> i32 {
    position.min(to - size).max(from)
}

fn position(pointer: POINT, (width, height): (i32, i32), wanted: Place) -> (i32, i32) {
    let (screen, work) = monitor(pointer);
    let (x, y, area) = match wanted {
        Place::BelowRight => (pointer.x, pointer.y, work),
        Place::AboveLeft if pointer.y - height < screen.top => (pointer.x - width, pointer.y, screen),
        Place::AboveLeft if pointer.x - width < screen.left => (pointer.x, pointer.y - height, screen),
        Place::AboveLeft => (pointer.x - width, pointer.y - height, screen),
    };
    (keep(x, width, area.left, area.right), keep(y, height, area.top, area.bottom))
}

pub fn open(pointer: POINT, wanted: Place) {
    close();
    let window = create(tray::window(), pointer, 0);
    let scale = Scale::of(window);
    let size = main_size(scale);
    let (x, y) = position(pointer, size, wanted);
    let menu = Menu { window, scale, font: Font::new(scale), hot: None, tracking: false, submenu: None };
    MENU.set(Some(menu));
    place(window, x, y, size.0, size.1, scale, true);
    unsafe { SetForegroundWindow(window) };
}

pub fn close() {
    if let Some(menu) = MENU.take() {
        unsafe {
            if let Some(submenu) = &menu.submenu {
                DestroyWindow(submenu.window);
            }
            DestroyWindow(menu.window);
        }
    }
}

/// Repaints the main window after a new reading. An open submenu keeps its lines.
pub fn update() {
    with(|menu| unsafe { InvalidateRect(menu.window, std::ptr::null(), 0) });
}

fn open_submenu(index: usize) {
    let Item::Account(account) = ITEMS[index] else { return };
    if with(|menu| menu.submenu.as_ref().is_some_and(|submenu| submenu.owner == index)) != Some(false) {
        return;
    }
    close_submenu();
    let lines = tray::details(account);
    // Measured first: creating a window sends messages that need the menu state.
    let Some((owner, scale, text)) = with(|menu| {
        let text = lines.iter().map(|line| menu.font.measure(line).cx).max().unwrap_or(0);
        (menu.window, menu.scale, text + text_margins(&menu.font))
    }) else {
        return;
    };
    let mut area = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { GetWindowRect(owner, &mut area) };
    let width = text + scale.px(36 + EXTRA_WIDTH);
    let height = lines.len() as i32 * scale.px(ROW) + 2 * scale.px(EDGE);
    let (_, work) = monitor(POINT { x: area.left, y: area.top });
    let mut x = area.left + scale.px(ROW_WIDTH);
    if x + width > work.right {
        x = area.left - width;
    }
    let x = keep(x, width, work.left, work.right);
    let y = keep(area.top + top(scale, index), height, work.top, work.bottom);
    let window = create(owner, POINT { x, y }, WS_EX_NOACTIVATE);
    with(|menu| menu.submenu = Some(Submenu { window, owner: index, lines, width: width - scale.px(EXTRA_WIDTH) }));
    place(window, x, y, width, height, scale, false);
}

fn close_submenu() {
    if let Some(Some(submenu)) = with(|menu| menu.submenu.take()) {
        unsafe { DestroyWindow(submenu.window) };
    }
}

// ------------------------------------------------------------------- painting

/// Space that the original text renderer leaves beside each line.
fn margins(font: &Font) -> (i32, i32) {
    let overhang = font.measure("x").cy as f64 / 6.0;
    (overhang.ceil() as i32, (overhang * 1.5).ceil() as i32)
}

fn text_margins(font: &Font) -> i32 {
    let (left, right) = margins(font);
    left + right
}

fn paint_main(menu: &Menu) {
    let scale = menu.scale;
    let (width, height) = main_size(scale);
    let row_width = scale.px(ROW_WIDTH);
    let margins = margins(&menu.font);
    Canvas::paint(menu.window, width, height, |canvas| {
        for (index, item) in ITEMS.iter().enumerate() {
            let y = top(scale, index);
            let row = top(scale, index + 1) - y;
            if matches!(item, Item::Separator) {
                let from = scale.px(EDGE) + scale.px(7);
                canvas.fill(from, y + row / 2, width - scale.px(EDGE) - scale.px(7) - from + 1, 1, paint::LINE);
                continue;
            }
            let hot = menu.hot == Some(index);
            if hot {
                canvas.fill(2, y + 1, row_width - 4, row - 2, paint::LINE);
            }
            let side = scale.px(8);
            let area = RECT { left: side, top: y, right: row_width - side, bottom: y + row };
            canvas.text(&menu.font, &label(index), area, paint::TEXT, Some(if hot { paint::LINE } else { paint::BACKGROUND }), margins);
            if matches!(item, Item::Account(_)) {
                let half = scale.px(4);
                for step in -half..=half {
                    canvas.fill(scale.px(274), y + row / 2 + step, half + 1 - step.abs(), 1, paint::ARROW);
                }
            }
        }
    });
}

fn paint_submenu(menu: &Menu, submenu: &Submenu) {
    let scale = menu.scale;
    let row = scale.px(ROW);
    let height = submenu.lines.len() as i32 * row + 2 * scale.px(EDGE);
    let margins = margins(&menu.font);
    Canvas::paint(submenu.window, submenu.width + scale.px(EXTRA_WIDTH), height, |canvas| {
        for (index, line) in submenu.lines.iter().enumerate() {
            let y = scale.px(EDGE) + index as i32 * row;
            let side = scale.px(8);
            let area = RECT { left: side, top: y, right: submenu.width - side, bottom: y + row };
            for color in paint::TEXT_DISABLED {
                canvas.text(&menu.font, line, area, color, None, margins);
            }
        }
    });
}

// ---------------------------------------------------------------------- input

fn item_at(scale: Scale, y: i32) -> Option<usize> {
    (0..ITEMS.len()).find(|&index| selectable(index) && (top(scale, index)..top(scale, index + 1)).contains(&y))
}

fn select(hot: Option<usize>) {
    with(|menu| {
        if menu.hot != hot {
            menu.hot = hot;
            unsafe { InvalidateRect(menu.window, std::ptr::null(), 0) };
        }
    });
}

fn mouse_move(window: HWND, y: i32) {
    let Some((hot, changed, tracking)) = with(|menu| {
        let hot = item_at(menu.scale, y);
        (hot, hot != menu.hot, std::mem::replace(&mut menu.tracking, true))
    }) else {
        return;
    };
    unsafe {
        if !tracking {
            TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            });
        }
        if changed {
            select(hot);
            let mut delay = 400u32;
            SystemParametersInfoW(SPI_GETMENUSHOWDELAY, 0, (&raw mut delay).cast(), 0);
            SetTimer(window, OPEN_TIMER, delay.max(10), None);
        }
    }
}

/// Highlights a row without the mouse and opens its submenu.
#[cfg(feature = "preview")]
pub fn preview(index: usize) {
    select(Some(index));
    settle();
}

/// After the menu delay: the submenu follows the highlighted row.
fn settle() {
    match with(|menu| menu.hot).flatten() {
        Some(index) if matches!(ITEMS[index], Item::Account(_)) => open_submenu(index),
        Some(_) => close_submenu(),
        None => {}
    }
}

fn activate(index: usize) {
    match ITEMS[index] {
        Item::Account(_) => open_submenu(index),
        Item::Action(command, _) => {
            close();
            tray::run(command);
        }
        Item::Separator => {}
    }
}

fn key(code: VIRTUAL_KEY) {
    let Some((hot, submenu)) = with(|menu| (menu.hot, menu.submenu.is_some())) else { return };
    let last = ITEMS.len() - 1;
    let walk = |from: usize, step: usize| {
        let mut index = from;
        loop {
            index = (index + step) % ITEMS.len();
            if selectable(index) {
                return index;
            }
        }
    };
    let go = |index| {
        close_submenu();
        select(Some(index));
    };
    match code {
        VK_DOWN => go(walk(hot.unwrap_or(last), 1)),
        VK_UP => go(walk(hot.unwrap_or(0), last)),
        VK_HOME => go(0),
        VK_END => go(last),
        VK_RETURN | VK_SPACE => {
            if let Some(index) = hot {
                activate(index);
            }
        }
        VK_RIGHT => {
            if let Some(index) = hot {
                open_submenu(index);
            }
        }
        VK_LEFT => close_submenu(),
        VK_ESCAPE if submenu => close_submenu(),
        VK_ESCAPE | VK_MENU | VK_F10 => close(),
        _ => {}
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    if message == WM_ERASEBKGND {
        return 1;
    }
    let is_main = with(|menu| menu.window == window) == Some(true);
    let y = (second >> 16) as i16 as i32;
    match message {
        WM_PAINT => {
            let painted = MENU.with_borrow(|menu| match menu {
                Some(menu) if menu.window == window => {
                    paint_main(menu);
                    true
                }
                Some(menu) => match &menu.submenu {
                    Some(submenu) if submenu.window == window => {
                        paint_submenu(menu, submenu);
                        true
                    }
                    _ => false,
                },
                None => false,
            });
            if painted {
                return 0;
            }
        }
        WM_MOUSEACTIVATE if !is_main => return MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE if is_main => mouse_move(window, y),
        WM_MOUSELEAVE if is_main => {
            with(|menu| menu.tracking = false);
            // The row of an open submenu stays highlighted.
            let owner = with(|menu| menu.submenu.as_ref().map(|submenu| submenu.owner)).flatten();
            select(owner);
        }
        WM_TIMER if is_main => {
            KillTimer(window, OPEN_TIMER);
            settle();
        }
        WM_LBUTTONUP | WM_RBUTTONUP if is_main => {
            if let Some(index) = with(|menu| item_at(menu.scale, y)).flatten() {
                activate(index);
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if is_main => key(first as VIRTUAL_KEY),
        WM_ACTIVATE if is_main && (first & 0xFFFF) as u32 == WA_INACTIVE => close(),
        _ => return DefWindowProcW(window, message, first, second),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_the_original() {
        let scale = Scale(120);
        assert_eq!((0..=9).map(|index| top(scale, index)).collect::<Vec<_>>(), [2, 30, 58, 64, 92, 120, 148, 176, 182, 210]);
        assert_eq!(main_size(scale), (290, 212));
        assert_eq!(item_at(scale, 60), None);
        assert_eq!(item_at(scale, 64), Some(3));
    }
}
