//! Weekly Claude limit read from the signed-in claude.ai account.
//!
//! Two kinds of browser session share one profile:
//! * sign-in: a visible window with the full usage page, only while it is open;
//! * reader: a hidden view on a tiny text page of the same site that runs one request.
//!
//! Smart Adaptive (standard): the reader starts only for a reading and closes right
//! after it, so no browser runs between readings; `schedule` decides when the next one
//! is due. `--live` keeps the reader open and reads every 15 seconds, like version 1.1.

use crate::claude_files;
use crate::claude_source::{self, Origin, Reading};
use crate::limits::{Limit, Snapshot, WEEKLY};
use crate::schedule::{self, Outcome, Plan};
use crate::tray::{self, timer};
use crate::webview::{self, Controller, Environment, Event, View};
use crate::{paths, time, wide};
use serde_json::Value;
use std::cell::RefCell;
use std::hash::{BuildHasher, RandomState};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows_sys::Win32::Graphics::Gdi::CreateSolidBrush;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const USAGE_PAGE: &str = "https://claude.ai/settings/usage";
const READER_PAGE: &str = "https://claude.ai/robots.txt";

/// The reader needs no graphics, extensions or page cache, and runs the network service
/// inside the browser process. The sign-in window keeps the standard browser settings.
const READER_ARGUMENTS: &str = "--disable-gpu --disable-software-rasterizer --in-process-gpu \
    --enable-features=NetworkServiceInProcess2 --renderer-process-limit=1 \
    --disable-features=SpareRendererForSitePerProcess --js-flags=--lite-mode \
    --disable-extensions --disable-component-update --disable-background-networking \
    --disk-cache-size=1048576 --media-cache-size=1048576";

/// Interval of the open reader (`--live`) and of the sign-in window.
const INTERVAL_MS: u32 = 15_000;
const RESTART_MS: u32 = 500;
/// A reading that takes longer than this ends the browser session.
const TIMEOUT_MS: u32 = 60_000;
/// Opening the menu reads again when the last attempt is at least this old.
const MENU_READ_MS: i64 = 60_000;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Off,
    Reader,
    SignIn,
}

struct State {
    mode: Mode,
    session: u32,
    environment: Option<Environment>,
    controller: Option<Controller>,
    view: Option<View>,
    window: HWND,
    /// Identifier of the request in progress; empty when idle.
    pending: String,
    starts: u32,
    /// The reader uses the full page until the site accepts the request again.
    full_page: bool,
    paused: bool,
    /// Keep the reader open between readings (`--live`).
    live: bool,
    /// The one-off reading is over; the browser closes outside its own callback.
    finished: bool,
    plan: Option<Plan>,
    latest: Option<Reading>,
    status: &'static str,
}

thread_local!(static STATE: RefCell<State> = const { RefCell::new(State {
    mode: Mode::Off, session: 0, environment: None, controller: None, view: None,
    window: std::ptr::null_mut(), pending: String::new(), starts: 0, full_page: false, paused: false,
    live: false, finished: false, plan: None, latest: None, status: "Połącz konto Claude w menu Burnitmeter.",
}) });

fn with<R>(action: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(action)
}

fn plan<R>(action: impl FnOnce(&mut Plan) -> R) -> R {
    with(|state| action(state.plan.get_or_insert_with(Plan::default)))
}

pub fn latest() -> Option<Reading> {
    with(|state| state.latest.clone())
}

pub fn status() -> &'static str {
    with(|state| state.status)
}

pub fn set_live(live: bool) {
    with(|state| state.live = live);
}

fn profile() -> String {
    paths::data().join("web_profile").to_string_lossy().into_owned()
}

fn connected() -> bool {
    std::fs::exists(profile()).unwrap_or(false)
}

/// Neither paused nor busy with a browser, and an account was connected before.
fn idle() -> bool {
    with(|state| state.mode == Mode::Off && !state.paused) && connected()
}

fn on_demand() -> bool {
    with(|state| state.mode == Mode::Reader && !state.live)
}

// ----------------------------------------------------------------- life cycle

/// Starts reading when an account was connected before.
pub fn start() {
    if !idle() {
        return;
    }
    if with(|state| state.live) {
        open(Mode::Reader);
    } else {
        schedule();
    }
}

/// Plans the next reading while no browser runs, or starts it when it is due.
pub fn schedule() {
    if !idle() || with(|state| state.live) {
        return;
    }
    let now = time::now();
    let local = claude_files::readings();
    let delay = with(|state| {
        let newest = claude_source::newest_local(state.latest.as_ref(), &local);
        let reset = state.latest.as_ref().and_then(|reading| weekly_reset(&reading.snapshot)).map(|seconds| seconds * 1000);
        state.plan.get_or_insert_with(Plan::default).delay(now, newest, reset)
    });
    if delay == 0 {
        read_now();
    } else {
        timer::start(timer::CLAUDE, delay.clamp(1, i64::from(u32::MAX)) as u32);
    }
}

fn weekly_reset(snapshot: &Snapshot) -> Option<i64> {
    snapshot.limits.iter().find(|limit| limit.name == WEEKLY).and_then(|limit| limit.reset)
}

/// Starts the hidden reader for one reading.
fn read_now() {
    plan(|plan| plan.attempt(time::now()));
    open(Mode::Reader);
    if on_demand() {
        timer::start(timer::CLAUDE_TIMEOUT, TIMEOUT_MS);
    }
}

/// Shows the sign-in window, or brings it to the front.
pub fn connect() {
    if with(|state| state.mode) != Mode::SignIn {
        open(Mode::SignIn);
    } else {
        refresh();
    }
    show_window();
}

/// Stops reading while nobody can see the icon; reads at once after the user returns.
pub fn pause(paused: bool) {
    let mode = with(|state| {
        state.paused = paused;
        state.mode
    });
    if !paused {
        plan(Plan::wake);
        start();
    } else if mode == Mode::Reader {
        close();
    } else if mode == Mode::Off {
        timer::stop(timer::CLAUDE);
    }
}

/// Claude is being used on this computer: readings become more frequent.
pub fn activity() {
    plan(|plan| plan.activity(time::now()));
    schedule();
}

/// The user opened the menu: a reading that is not recent enough is repeated.
pub fn menu_opened() {
    let old = with(|state| state.plan.as_ref().is_none_or(|plan| plan.since_attempt(time::now()) >= MENU_READ_MS));
    if old && idle() && !with(|state| state.live) {
        read_now();
    }
}

fn open(mode: Mode) {
    close();
    with(|state| {
        state.mode = mode;
        state.starts = 0;
        state.full_page = false;
        state.finished = false;
    });
    launch();
}

pub fn close() {
    timer::stop(timer::CLAUDE);
    timer::stop(timer::CLAUDE_TIMEOUT);
    let (controller, view, environment) = with(|state| {
        state.mode = Mode::Off;
        state.session += 1;
        state.pending.clear();
        (state.controller.take(), state.view.take(), state.environment.take())
    });
    if let Some(controller) = controller {
        controller.close();
    }
    drop((view, environment));
}

/// Ends a one-off reading: the browser closes and the next reading is planned.
fn finish() {
    close();
    schedule();
}

/// `finish` from inside a browser callback: runs on the next timer tick.
fn finish_later() {
    with(|state| state.finished = true);
    timer::start(timer::CLAUDE, 1);
}

fn launch() {
    let (mode, session) = with(|state| (state.mode, state.session));
    if mode == Mode::Reader {
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", setting("BURNITMETER_ARGUMENTS", READER_ARGUMENTS));
    } else {
        std::env::remove_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    }
    if webview::create_environment(&profile(), session, receive).is_err() {
        failed();
    }
}

/// Value used by the browser sessions; the development build can replace it.
fn setting(name: &str, standard: &str) -> String {
    cfg!(feature = "preview").then(|| std::env::var(name).ok()).flatten().unwrap_or_else(|| standard.to_owned())
}

/// The previous browser needs a moment to release the profile, so a start is repeated
/// for ten seconds before it counts as failed.
fn failed() {
    let give_up = with(|state| {
        state.environment = None;
        state.starts += 1;
        state.starts > 20
    });
    if !give_up {
        timer::start(timer::CLAUDE, RESTART_MS);
        return;
    }
    with(|state| {
        state.starts = 0;
        state.status = "Nie udało się uruchomić logowania Claude.";
    });
    if on_demand() {
        plan(|plan| plan.failure(Outcome::Error, time::now()));
        finish_later();
    } else {
        timer::start(timer::CLAUDE, 60_000);
    }
    tray::changed();
}

/// Timer of this module: plans or starts a reading, asks the page again, or starts the
/// browser again.
pub fn tick() {
    if with(|state| std::mem::take(&mut state.finished)) && on_demand() {
        return finish();
    }
    let (mode, ready) = with(|state| (state.mode, state.view.is_some()));
    match (mode, ready) {
        (Mode::Off, _) => {
            timer::stop(timer::CLAUDE);
            schedule();
        }
        (_, true) => refresh(),
        (_, false) => {
            timer::stop(timer::CLAUDE);
            launch();
        }
    }
}

/// The one-off reading took too long.
pub fn timeout() {
    timer::stop(timer::CLAUDE_TIMEOUT);
    if on_demand() {
        with(|state| state.status = "Claude chwilowo nie udostępnia limitu.");
        plan(|plan| plan.failure(Outcome::Error, time::now()));
        finish();
        tray::changed();
    }
}

// --------------------------------------------------------------------- events

fn receive(session: u32, event: Event) {
    if with(|state| state.session != session || state.mode == Mode::Off) {
        if let Event::Controller(Ok(controller)) = event {
            controller.close();
        }
        return;
    }
    match event {
        Event::Environment(Ok(environment)) => {
            let parent = with(|state| if state.mode == Mode::SignIn { state.window } else { tray::window() });
            let started = environment.create_controller(parent, session, receive);
            with(|state| state.environment = Some(environment));
            if started.is_err() {
                failed();
            }
        }
        Event::Controller(Ok(controller)) => ready(session, controller),
        Event::Environment(Err(_)) | Event::Controller(Err(_)) => failed(),
        Event::NavigationStarting => with(|state| state.pending.clear()),
        Event::NavigationCompleted => refresh(),
        Event::Message { source, json } => message(&source, &json),
        Event::ProcessFailed { kind } => {
            // Browser ended, page ended, page not responding.
            if matches!(kind, 0..=2) {
                if on_demand() {
                    with(|state| state.status = "Claude chwilowo nie udostępnia limitu.");
                    plan(|plan| plan.failure(Outcome::Error, time::now()));
                    finish_later();
                    tray::changed();
                    return;
                }
                let mode = with(|state| state.mode);
                close();
                with(|state| state.mode = mode);
                timer::start(timer::CLAUDE, INTERVAL_MS);
            }
        }
    }
}

fn ready(session: u32, controller: Controller) {
    let Some(view) = controller.view() else { return failed() };
    view.prepare(session, receive);
    let mode = with(|state| state.mode);
    if mode == Mode::SignIn {
        fit(&controller);
        controller.set_visible(true);
        controller.focus();
        view.navigate(USAGE_PAGE);
    } else {
        controller.set_visible(false);
        view.reduce_memory();
        view.navigate(&setting("BURNITMETER_PAGE", READER_PAGE));
    }
    with(|state| {
        state.starts = 0;
        state.view = Some(view);
        state.controller = Some(controller);
    });
}

// -------------------------------------------------------------------- reading

fn is_claude(address: &str) -> bool {
    address.strip_prefix("https://").is_some_and(|rest| {
        rest.split(['/', '?', '#']).next().is_some_and(|host| host.eq_ignore_ascii_case("claude.ai"))
    })
}

/// Asks the page for the current limit. Without a browser this starts a reading.
pub fn refresh() {
    let Some(view) = with(|state| state.view.clone()) else {
        if idle() {
            read_now();
        }
        return;
    };
    timer::start(timer::CLAUDE, INTERVAL_MS);
    if !is_claude(&view.source()) {
        return;
    }
    let request = format!("{:016x}", RandomState::new().hash_one(time::now()));
    with(|state| state.pending.clone_from(&request));
    if !view.execute(&setting("BURNITMETER_SCRIPT", SCRIPT).replace("__REQUEST__", &request)) {
        with(|state| state.pending.clear());
    }
}

fn message(source: &str, json: &str) {
    let Ok(message) = serde_json::from_str::<Value>(json) else { return };
    let expected = with(|state| {
        !state.pending.is_empty() && message.get("request").and_then(Value::as_str) == Some(&state.pending)
    });
    if !expected || !is_claude(source) {
        return;
    }
    with(|state| state.pending.clear());
    let Some(status) = message.get("status").and_then(Value::as_i64) else { return };
    let reading = (status == 200).then(|| reading(&message, time::now())).flatten();
    let mut switched = false;
    let next = if let Some(reading) = reading {
        let value = reading.snapshot.limits.first().map(|limit| limit.used);
        with(|state| {
            state.latest = Some(reading);
            state.status = "Odczyt z konta Claude";
        });
        plan(|plan| plan.success(value));
        leave_full_page();
        INTERVAL_MS
    } else {
        with(|state| {
            state.status = match status {
                401 | 403 => "Zaloguj się przez menu Burnitmeter.",
                409 => "Wybierz konto Claude w oknie logowania.",
                _ => "Claude chwilowo nie udostępnia limitu.",
            }
        });
        let outcome = match status {
            401 | 403 | 409 => Outcome::SignIn,
            429 => Outcome::Busy { retry_ms: schedule::retry_after(message.get("retry").and_then(Value::as_str)) },
            _ => Outcome::Error,
        };
        plan(|plan| plan.failure(outcome, time::now()));
        if message.get("challenge").and_then(Value::as_bool) == Some(true) {
            switched = use_full_page();
        }
        if status == 429 { 120_000 } else { 45_000 }
    };
    if on_demand() && !switched {
        finish_later();
    } else {
        timer::start(timer::CLAUDE, next);
    }
    tray::changed();
}

fn reading(message: &Value, now: i64) -> Option<Reading> {
    let used = message.get("used")?.as_f64().filter(|used| used.is_finite())?;
    let reset = message.get("reset").and_then(Value::as_str).and_then(time::parse_iso).map(|ms| ms.div_euclid(1000));
    let limits = vec![Limit { name: WEEKLY.to_owned(), used: used.clamp(0.0, 100.0), reset }];
    let org = message
        .get("org")
        .and_then(Value::as_str)
        .filter(|org| org.len() == 36 && org.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
        .map(str::to_ascii_lowercase);
    Some(Reading { snapshot: Snapshot { time: now, limits, cached: false, claude_desktop: false }, org, origin: Origin::Web })
}

/// The site sometimes wants to check the browser on a regular page first. The reader
/// then opens the usage page, exactly like the sign-in window, until a reading succeeds.
/// Returns true when the reader switched to it.
fn use_full_page() -> bool {
    let view = with(|state| {
        let switch = state.mode == Mode::Reader && !std::mem::replace(&mut state.full_page, true);
        state.view.clone().filter(|_| switch)
    });
    let switched = view.is_some();
    if let Some(view) = view {
        view.navigate(USAGE_PAGE);
    }
    switched
}

fn leave_full_page() {
    let view = with(|state| {
        let switch = state.mode == Mode::Reader && state.live && std::mem::take(&mut state.full_page);
        state.view.clone().filter(|_| switch)
    });
    if let Some(view) = view {
        view.navigate(&setting("BURNITMETER_PAGE", READER_PAGE));
    }
}

const SCRIPT: &str = r#"
(() => {
  const request = '__REQUEST__';
  const send = (status, values = {}) => window.chrome.webview.postMessage({request, status, ...values});
  const refuse = response => send(response.status, {
    challenge: response.headers.get('cf-mitigated') === 'challenge',
    retry: response.headers.get('retry-after'),
  });
  const options = {credentials: 'same-origin', cache: 'no-store', signal: AbortSignal.timeout(10000)};
  (async () => {
    const accountResponse = await fetch('/api/organizations', options);
    if (!accountResponse.ok) return refuse(accountResponse);
    const accounts = await accountResponse.json();
    if (!Array.isArray(accounts)) return send(401);
    const active = (await globalThis.cookieStore?.get("lastActiveOrg"))?.value;
    const selected = accounts.find(account => account.uuid === active) ?? (accounts.length === 1 ? accounts[0] : null);
    if (!selected || !/^[a-f\d-]{36}$/i.test(selected.uuid)) return send(409);
    const response = await fetch('/api/organizations/' + selected.uuid + '/usage?skip_spend=1', options);
    if (!response.ok) return refuse(response);
    const data = await response.json();
    const weekly = data.seven_day;
    const row = Array.isArray(data.limits) ? data.limits.find(limit => limit.kind === 'weekly_all') : null;
    send(200, {used: row?.percent ?? weekly?.utilization ?? null, reset: row?.resets_at ?? weekly?.resets_at ?? null, org: selected.uuid});
  })().catch(() => send(503));
})();
"#;

// ------------------------------------------------------------- sign-in window

fn show_window() {
    unsafe {
        let mut window = with(|state| state.window);
        if window.is_null() {
            let class = wide("BurnitmeterSignIn");
            let instance = tray::instance();
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(window_procedure),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: LoadIconW(instance, 1 as _),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: CreateSolidBrush(0x002B_2B2B),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            });
            let scale = |value: i32| value * GetDpiForSystem() as i32 / 120;
            window = CreateWindowExW(
                0, class.as_ptr(), wide("Burnitmeter — połącz konto Claude").as_ptr(), WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT, CW_USEDEFAULT, scale(950), scale(740),
                std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null(),
            );
            let dark = 1i32;
            DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const dark).cast(), 4);
            with(|state| state.window = window);
        }
        ShowWindow(window, if IsIconic(window) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(window);
    }
}

fn fit(controller: &Controller) {
    unsafe {
        let mut bounds: RECT = std::mem::zeroed();
        GetClientRect(with(|state| state.window), &mut bounds);
        controller.set_bounds(bounds);
    }
}

/// Runs `action` without holding the state, because the browser may call back.
fn with_controller(action: impl FnOnce(&Controller)) {
    if let Some(controller) = with(|state| state.controller.take()) {
        action(&controller);
        with(|state| state.controller = Some(controller));
    }
}

unsafe extern "system" fn window_procedure(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    let sign_in = || with(|state| state.mode == Mode::SignIn);
    match message {
        WM_SIZE if sign_in() => with_controller(|controller| {
            controller.set_visible(first as u32 != SIZE_MINIMIZED);
            fit(controller);
        }),
        WM_MOVE if sign_in() => with_controller(Controller::parent_moved),
        WM_SETFOCUS if sign_in() => with_controller(Controller::focus),
        WM_DPICHANGED => {
            let area = &*(second as *const RECT);
            SetWindowPos(
                window, std::ptr::null_mut(), area.left, area.top, area.right - area.left, area.bottom - area.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        WM_CLOSE => {
            close();
            with(|state| state.window = std::ptr::null_mut());
            DestroyWindow(window);
            if with(|state| state.live) {
                start();
            } else if idle() {
                read_now();
            }
        }
        _ => return DefWindowProcW(window, message, first, second),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_exact_site_is_trusted() {
        assert!(is_claude(READER_PAGE) && is_claude("https://claude.ai"));
        for address in ["http://claude.ai/", "https://claude.ai.evil.example/", "https://claude.ai:444/", "https://x@claude.ai/", "about:blank"] {
            assert!(!is_claude(address), "{address}");
        }
    }

    #[test]
    fn account_reading() {
        let org = "ECA4518B-7E73-4D9A-B1A9-AFC9F0B99A45";
        let found = reading(&json!({"used": 45, "reset": "2026-12-19T14:00:00.5+00:00", "org": org}), 7).unwrap();
        assert_eq!(found.snapshot.limits, [Limit { name: WEEKLY.into(), used: 45.0, reset: Some(1_797_688_800) }]);
        assert_eq!(found.org.as_deref(), Some("eca4518b-7e73-4d9a-b1a9-afc9f0b99a45"));
        assert_eq!(found.origin, Origin::Web);
        assert_eq!(reading(&json!({"used": 1, "org": "x\"; alert(1)"}), 7).unwrap().org, None);
        assert!(reading(&json!({"used": null, "reset": null}), 7).is_none());
    }
}
