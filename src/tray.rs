//! Tray icon, refresh schedule and the hidden main window.

use crate::claude_files;
use crate::claude_source;
use crate::claude_web;
use crate::codex;
use crate::hint;
use crate::limits::{self, Snapshot, WEEKLY};
use crate::menu::{self, Account, Command, Place};
use crate::watch::{self, Signal};
use crate::{paint, paths, time, wide};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{
    RegisterPowerSettingNotification, UnregisterPowerSettingNotification, POWERBROADCAST_SETTING,
};
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows_sys::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows_sys::Win32::System::Threading::INFINITE;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TRAY_MESSAGE: u32 = WM_APP + 1;
const CODEX_MESSAGE: u32 = WM_APP + 2;

/// One-shot style timers of the hidden window. Nothing runs between them.
pub mod timer {
    use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetCoalescableTimer};

    pub const CLAUDE: usize = 1;
    pub const CODEX: usize = 2;
    pub const CODEX_TIMEOUT: usize = 3;
    pub const HINT: usize = 4;
    pub const CLAUDE_TIMEOUT: usize = 5;
    pub const WATCH: usize = 6;

    /// Starts or restarts a timer. Long waits may be joined with other wake-ups of the system.
    pub fn start(id: usize, ms: u32) {
        let tolerance = if ms >= 5_000 { 1_000 } else { 0 };
        unsafe { SetCoalescableTimer(super::window(), id, ms, None, tolerance) };
    }

    pub fn stop(id: usize) {
        unsafe { KillTimer(super::window(), id) };
    }
}

#[derive(Default)]
struct State {
    codex: Option<Snapshot>,
    codex_error: String,
    codex_executable: Option<PathBuf>,
    reading_codex: bool,
    claude: Option<Snapshot>,
    icon: Option<(usize, Option<f64>, Option<f64>)>,
    /// Last written state without times, and when it was written.
    written: (String, i64),
    locked: bool,
    display_off: bool,
}

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static STATE: RefCell<State> = RefCell::default();
}

fn with<R>(action: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(action)
}

pub fn window() -> HWND {
    WINDOW.get()
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(std::ptr::null()) }
}

pub fn pointer() -> POINT {
    let mut point = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut point) };
    point
}

// ----------------------------------------------------------------------- data

/// A new reading or status arrived: updates the icon, hint, menu and status file.
pub fn changed() {
    let mut claude = claude_source::choose(claude_web::latest().as_ref(), &claude_files::readings());
    if let Some(snapshot) = &mut claude {
        snapshot.limits.retain(|limit| limit.name == WEEKLY);
    }
    let now = time::now();
    let (message, icon) = with(|state| {
        state.claude = claude;
        let values = (state.claude.as_ref(), state.codex.as_ref());
        let message = format!(
            "{}   |   {}",
            limits::heading("Claude Code", values.0, now),
            limits::heading("Codex", values.1, now)
        );
        let left = (values.0.and_then(|data| data.remaining(now)), values.1.and_then(|data| data.remaining(now)));
        let same = state.icon.is_some_and(|(_, claude, codex)| (claude, codex) == left);
        (message, (!same).then_some(left))
    });
    if let Some((claude, codex)) = icon {
        let added = with(|state| state.icon.is_some());
        let image = paint::tray_icon(claude, codex);
        let previous = with(|state| state.icon.replace((image as usize, claude, codex)));
        notify(if added { NIM_MODIFY } else { NIM_ADD });
        if let Some((previous, ..)) = previous {
            unsafe { DestroyIcon(previous as HICON) };
        }
    }
    hint::set_message(message);
    menu::update();
    write_status(now);
}

pub fn heading(account: Account) -> String {
    let now = time::now();
    with(|state| match account {
        Account::Claude => limits::heading("Claude Code", state.claude.as_ref(), now),
        Account::Codex => limits::heading("Codex", state.codex.as_ref(), now),
    })
}

pub fn details(account: Account) -> Vec<String> {
    let now = time::now();
    with(|state| match account {
        Account::Claude => {
            let status = claude_web::status();
            let mut lines = limits::details(state.claude.as_ref(), status, now);
            if state.claude.as_ref().is_some_and(|snapshot| !snapshot.is_fresh(now)) {
                lines.push(status.to_owned());
            }
            lines
        }
        Account::Codex => {
            let empty = if state.codex_error.is_empty() { "Oczekiwanie na dane z konta Codex." } else { &state.codex_error };
            limits::details(state.codex.as_ref(), empty, now)
        }
    })
}

/// Diagnostic file without any credentials. It is written when a value or status
/// changes, otherwise at most once every five minutes.
fn write_status(now: i64) {
    let text = with(|state| {
        let values = |snapshot: &Option<Snapshot>| {
            snapshot.as_ref().map(|data| (data.limits.clone(), data.cached, data.claude_desktop, data.is_fresh(now)))
        };
        let key = format!(
            "{:?}{:?}{}{}{:?}",
            values(&state.claude), values(&state.codex), claude_web::status(), state.codex_error, state.codex_executable
        );
        if state.written.0 == key && now - state.written.1 < 300_000 {
            return None;
        }
        state.written = (key, now);
        Some(
            json!({
                "at": time::iso_local(now),
                "claude": state.claude.as_ref().map(Snapshot::to_json),
                "claudeStatus": claude_web::status(),
                "codex": state.codex.as_ref().map(Snapshot::to_json),
                "codexError": state.codex_error,
                "codexExecutable": state.codex_executable.as_ref().map(|path| path.to_string_lossy()),
                "refreshing": state.reading_codex,
            })
            .to_string(),
        )
    });
    if let Some(text) = text {
        let _ = paths::write_atomic(&paths::data().join("status.json"), &text);
    }
}

// ---------------------------------------------------------------------- codex

fn refresh_codex() {
    if with(|state| std::mem::replace(&mut state.reading_codex, true)) {
        return;
    }
    timer::stop(timer::CODEX);
    timer::start(timer::CODEX_TIMEOUT, codex::TIMEOUT_MS);
    let target = window() as usize;
    let started = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || {
        let reading = Box::into_raw(Box::new(codex::read()));
        if unsafe { PostMessageW(target as HWND, CODEX_MESSAGE, 0, reading as LPARAM) } == 0 {
            drop(unsafe { Box::from_raw(reading) });
        }
    });
    if started.is_err() {
        finish_codex(codex::Reading::default());
    }
}

fn finish_codex(reading: codex::Reading) {
    timer::stop(timer::CODEX_TIMEOUT);
    let now = time::now();
    let (delay, visible) = with(|state| {
        let live = reading.error.is_empty() && reading.snapshot.is_some();
        state.reading_codex = false;
        state.codex_error = reading.error;
        state.codex_executable = reading.executable;
        if let Some(new) = reading.snapshot {
            if state.codex.as_ref().is_none_or(|old| new.time >= old.time) {
                state.codex = Some(new);
            }
        }
        let fresh = state.codex.as_ref().is_some_and(|snapshot| snapshot.is_fresh(now));
        let delay = if live { 60_000 } else if fresh { 30_000 } else { 15_000 };
        (delay, !state.locked && !state.display_off)
    });
    if visible {
        timer::start(timer::CODEX, delay);
    }
    changed();
}

// ------------------------------------------------------------------- commands

pub fn run(command: Command) {
    match command {
        Command::Refresh => {
            claude_web::refresh();
            refresh_codex();
            changed();
        }
        Command::ConnectClaude => claude_web::connect(),
        Command::OpenClaude => browse("https://claude.ai/settings/usage"),
        Command::OpenCodex => browse("https://chatgpt.com/codex/settings/usage"),
        Command::Exit => unsafe {
            DestroyWindow(window());
        },
    }
}

fn browse(address: &str) {
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(), wide("open").as_ptr(), wide(address).as_ptr(), std::ptr::null(), std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
}

/// Nobody sees the icon while the session is locked or the display is off,
/// so readings stop and start again at once when the user returns.
fn set_visibility(change: impl FnOnce(&mut State)) {
    let (before, after) = with(|state| {
        let before = state.locked || state.display_off;
        change(state);
        (before, state.locked || state.display_off)
    });
    if before == after {
        return;
    }
    claude_web::pause(after);
    if after {
        timer::stop(timer::CODEX);
    } else {
        refresh_codex();
        changed();
    }
}

// ---------------------------------------------------------------- tray window

fn notify(action: NOTIFY_ICON_MESSAGE) {
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = window();
        data.uID = 1;
        data.uFlags = NIF_MESSAGE | NIF_ICON;
        data.uCallbackMessage = TRAY_MESSAGE;
        data.hIcon = with(|state| state.icon.map_or(0, |(icon, ..)| icon)) as HICON;
        if Shell_NotifyIconW(action, &data) == 0 && action == NIM_MODIFY {
            Shell_NotifyIconW(NIM_ADD, &data);
        }
    }
}

/// A watched folder changed. The notification stays quiet for 30 seconds.
fn watched(signal: Signal) {
    match signal {
        Signal::Activity => claude_web::activity(),
        Signal::Desktop => {
            changed();
            claude_web::schedule();
        }
    }
    timer::start(timer::WATCH, 30_000);
}

pub fn start(connect: bool, live: bool) {
    unsafe {
        let class = wide("BurnitmeterApp");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance(),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        });
        TASKBAR_CREATED.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        WINDOW.set(CreateWindowExW(
            WS_EX_TOOLWINDOW, class.as_ptr(), wide("Burnitmeter").as_ptr(), WS_POPUP, 0, 0, 0, 0,
            std::ptr::null_mut(), std::ptr::null_mut(), instance(), std::ptr::null(),
        ));
        changed();
        #[cfg(feature = "preview")]
        if crate::preview::run() {
            return;
        }
        WTSRegisterSessionNotification(window(), NOTIFY_FOR_THIS_SESSION);
        let display = RegisterPowerSettingNotification(window(), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        claude_web::set_live(live);
        watch::start();
        if connect { claude_web::connect() } else { claude_web::start() }
        refresh_codex();

        // Window messages and folder notifications, nothing in between.
        let mut message: MSG = std::mem::zeroed();
        'run: loop {
            let handles = watch::handles();
            let result = MsgWaitForMultipleObjectsEx(
                handles.len() as u32, handles.as_ptr(), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE,
            );
            if (result as usize) < handles.len() {
                if let Some(signal) = watch::fired(result as usize) {
                    watched(signal);
                }
            }
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if message.message == WM_QUIT {
                    break 'run;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        watch::stop();
        UnregisterPowerSettingNotification(display);
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    match message {
        TRAY_MESSAGE => match second as u32 {
            WM_MOUSEMOVE => hint::hover(),
            WM_LBUTTONUP | WM_RBUTTONUP => {
                hint::hide();
                claude_web::menu_opened();
                let place = if second as u32 == WM_LBUTTONUP { Place::BelowRight } else { Place::AboveLeft };
                menu::open(pointer(), place);
            }
            _ => {}
        },
        CODEX_MESSAGE => finish_codex(*Box::from_raw(second as *mut codex::Reading)),
        WM_TIMER => match first {
            timer::CLAUDE => claude_web::tick(),
            timer::CODEX => refresh_codex(),
            timer::CODEX_TIMEOUT => {
                timer::stop(timer::CODEX_TIMEOUT);
                codex::cancel();
            }
            timer::HINT => hint::tick(),
            timer::CLAUDE_TIMEOUT => claude_web::timeout(),
            timer::WATCH => {
                timer::stop(timer::WATCH);
                watch::rearm();
            }
            _ => {}
        },
        WM_WTSSESSION_CHANGE => match first as u32 {
            WTS_SESSION_LOCK => set_visibility(|state| state.locked = true),
            WTS_SESSION_UNLOCK => set_visibility(|state| state.locked = false),
            _ => {}
        },
        WM_POWERBROADCAST => {
            if first as u32 == PBT_POWERSETTINGCHANGE && second != 0 {
                let setting = &*(second as *const POWERBROADCAST_SETTING);
                if setting.PowerSetting.data1 == GUID_CONSOLE_DISPLAY_STATE.data1 {
                    let off = setting.Data[0] == 0;
                    set_visibility(|state| state.display_off = off);
                }
            }
            return 1;
        }
        WM_DESTROY => {
            notify(NIM_DELETE);
            WTSUnRegisterSessionNotification(window);
            menu::close();
            hint::hide();
            claude_web::close();
            codex::cancel();
            PostQuitMessage(0);
        }
        _ if message != 0 && message == TASKBAR_CREATED.get() => notify(NIM_ADD),
        _ => return DefWindowProcW(window, message, first, second),
    }
    0
}

#[cfg(feature = "preview")]
pub fn set_preview(claude: Option<Snapshot>, codex: Option<Snapshot>) {
    let now = time::now();
    let message = format!(
        "{}   |   {}",
        limits::heading("Claude Code", claude.as_ref(), now),
        limits::heading("Codex", codex.as_ref(), now)
    );
    with(|state| {
        state.claude = claude;
        state.codex = codex;
    });
    hint::set_message(message);
}
