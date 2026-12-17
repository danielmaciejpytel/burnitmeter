//! Minimal WebView2 bindings: only the calls this application makes.
//! Method numbers are vtable positions from `WebView2.h` 1.0.3537.50.

use crate::{from_wide, wide};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::System::Com::CoTaskMemFree;

pub const FAILED: HRESULT = 0x8000_4005_u32 as i32;
const NO_INTERFACE: HRESULT = 0x8000_4002_u32 as i32;

#[link(name = "WebView2LoaderStatic", kind = "static")]
extern "system" {
    fn CreateCoreWebView2EnvironmentWithOptions(
        browser_folder: *const u16,
        user_data_folder: *const u16,
        options: *mut c_void,
        handler: *mut c_void,
    ) -> HRESULT;
}
#[link(name = "advapi32")]
#[link(name = "ole32")]
#[link(name = "shell32")]
#[link(name = "version")]
extern "system" {}

/// Owned COM reference.
pub struct Com(*mut c_void);

/// Calls method `$index` of a COM object.
macro_rules! call {
    ($object:expr, $index:expr $(, $value:expr => $type:ty)*) => {{
        let this: *mut c_void = $object.0;
        let table = *(this as *const *const *const c_void);
        let method: unsafe extern "system" fn(*mut c_void $(, $type)*) -> HRESULT =
            std::mem::transmute(*table.add($index));
        method(this $(, $value)*)
    }};
}

impl Com {
    /// Takes an additional reference to a borrowed pointer.
    unsafe fn retain(pointer: *mut c_void) -> Option<Self> {
        if pointer.is_null() {
            return None;
        }
        let object = Self(pointer);
        call!(object, 1);
        Some(object)
    }

    fn query(&self, id: &GUID) -> Option<Self> {
        let mut result = std::ptr::null_mut();
        unsafe { call!(self, 0, id => *const GUID, &mut result => *mut *mut c_void) };
        (!result.is_null()).then_some(Self(result))
    }

    unsafe fn child(&self, index: usize) -> Option<Self> {
        let mut result = std::ptr::null_mut();
        call!(self, index, &mut result => *mut *mut c_void);
        (!result.is_null()).then_some(Self(result))
    }

    unsafe fn text(&self, index: usize) -> String {
        let mut text: *mut u16 = std::ptr::null_mut();
        call!(self, index, &mut text => *mut *mut u16);
        if text.is_null() {
            return String::new();
        }
        let result = from_wide(text);
        CoTaskMemFree(text.cast());
        result
    }
}

impl Clone for Com {
    fn clone(&self) -> Self {
        unsafe { call!(self, 1) };
        Self(self.0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { call!(self, 2) };
    }
}

// ------------------------------------------------------------------ handlers

/// What happened in a browser session. Every callback carries the session number,
/// so late answers from a closed session are recognised.
pub enum Event {
    Environment(Result<Environment, HRESULT>),
    Controller(Result<Controller, HRESULT>),
    Message { source: String, json: String },
    NavigationStarting,
    NavigationCompleted,
    ProcessFailed { kind: i32 },
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Environment,
    Controller,
    Message,
    NavigationStarting,
    NavigationCompleted,
    ProcessFailed,
}

impl Kind {
    const fn interface(self) -> GUID {
        GUID::from_u128(match self {
            Kind::Environment => 0x4e8a3389_c9d8_4bd2_b6b5_124fee6cc14d,
            Kind::Controller => 0x6c4819f3_c9b7_4260_8127_c9f5bde7f68c,
            Kind::Message => 0x57213f19_00e6_49fa_8e07_898ea01ecbd2,
            Kind::NavigationStarting => 0x9adbe429_f36d_432b_9ddc_f8881fbd76e3,
            Kind::NavigationCompleted => 0xd33a35bf_1c49_4f98_93ab_006e0533fe1c,
            Kind::ProcessFailed => 0x79e0aea4_990b_42d9_aa1d_0fcc2e5bc7f1,
        })
    }
}

#[repr(C)]
struct Handler {
    table: &'static HandlerTable,
    references: AtomicU32,
    kind: Kind,
    session: u32,
    sink: fn(u32, Event),
}

#[repr(C)]
struct HandlerTable {
    query: unsafe extern "system" fn(*mut Handler, *const GUID, *mut *mut c_void) -> HRESULT,
    add: unsafe extern "system" fn(*mut Handler) -> u32,
    release: unsafe extern "system" fn(*mut Handler) -> u32,
    invoke: unsafe extern "system" fn(*mut Handler, usize, *mut c_void) -> HRESULT,
}

static HANDLER: HandlerTable =
    HandlerTable { query: handler_query, add: handler_add, release: handler_release, invoke: handler_invoke };

unsafe extern "system" fn handler_query(this: *mut Handler, id: *const GUID, result: *mut *mut c_void) -> HRESULT {
    const UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
    let same = |a: &GUID, b: &GUID| (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4);
    if same(&*id, &UNKNOWN) || same(&*id, &(*this).kind.interface()) {
        handler_add(this);
        *result = this.cast();
        0
    } else {
        *result = std::ptr::null_mut();
        NO_INTERFACE
    }
}

unsafe extern "system" fn handler_add(this: *mut Handler) -> u32 {
    (*this).references.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn handler_release(this: *mut Handler) -> u32 {
    let left = (*this).references.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(Box::from_raw(this));
    }
    left
}

/// `first` is an HRESULT for completion handlers and the sender for events.
unsafe extern "system" fn handler_invoke(this: *mut Handler, first: usize, second: *mut c_void) -> HRESULT {
    let (kind, session, sink) = ((*this).kind, (*this).session, (*this).sink);
    let completed = || match Com::retain(second) {
        Some(object) if first as i32 >= 0 => Ok(object),
        _ => Err(if (first as i32) < 0 { first as i32 } else { FAILED }),
    };
    let event = match kind {
        Kind::Environment => Event::Environment(completed().map(Environment)),
        Kind::Controller => Event::Controller(completed().map(Controller)),
        Kind::NavigationStarting => Event::NavigationStarting,
        Kind::NavigationCompleted => Event::NavigationCompleted,
        Kind::Message => {
            let Some(arguments) = Com::retain(second) else { return 0 };
            Event::Message { source: arguments.text(3), json: arguments.text(4) }
        }
        Kind::ProcessFailed => {
            let Some(arguments) = Com::retain(second) else { return 0 };
            let mut kind = 0;
            call!(arguments, 3, &mut kind => *mut i32);
            Event::ProcessFailed { kind }
        }
    };
    sink(session, event);
    0
}

fn handler(kind: Kind, session: u32, sink: fn(u32, Event)) -> Com {
    Com(Box::into_raw(Box::new(Handler { table: &HANDLER, references: AtomicU32::new(1), kind, session, sink })).cast())
}

// ------------------------------------------------------------------- objects

pub struct Environment(Com);
pub struct Controller(Com);
#[derive(Clone)]
pub struct View(Com);

/// Starts a browser for `profile`; the result arrives as `Event::Environment`.
pub fn create_environment(profile: &str, session: u32, sink: fn(u32, Event)) -> Result<(), HRESULT> {
    let handler = handler(Kind::Environment, session, sink);
    let result = unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            std::ptr::null(), wide(profile).as_ptr(), std::ptr::null_mut(), handler.0,
        )
    };
    if result < 0 { Err(result) } else { Ok(()) }
}

impl Environment {
    pub fn create_controller(&self, parent: HWND, session: u32, sink: fn(u32, Event)) -> Result<(), HRESULT> {
        let handler = handler(Kind::Controller, session, sink);
        let result = unsafe { call!(self.0, 3, parent => HWND, handler.0 => *mut c_void) };
        if result < 0 { Err(result) } else { Ok(()) }
    }
}

impl Controller {
    pub fn set_visible(&self, visible: bool) {
        unsafe { call!(self.0, 4, visible as i32 => i32) };
    }

    pub fn set_bounds(&self, bounds: RECT) {
        unsafe { call!(self.0, 6, bounds => RECT) };
    }

    pub fn focus(&self) {
        unsafe { call!(self.0, 12, 0 => i32) };
    }

    pub fn parent_moved(&self) {
        unsafe { call!(self.0, 23) };
    }

    pub fn close(&self) {
        unsafe { call!(self.0, 24) };
    }

    pub fn view(&self) -> Option<View> {
        unsafe { self.0.child(25).map(View) }
    }
}

impl View {
    /// Dark pages, no host objects, no developer tools, and the events this application uses.
    pub fn prepare(&self, session: u32, sink: fn(u32, Event)) {
        unsafe {
            if let Some(settings) = self.0.child(3) {
                call!(settings, 12, 0 => i32); // AreDevToolsEnabled
                call!(settings, 16, 0 => i32); // AreHostObjectsAllowed
            }
            const VIEW_13: GUID = GUID::from_u128(0xf75f09a8_667e_4983_88d6_c8773f315e84);
            if let Some(profile) = self.0.query(&VIEW_13).and_then(|view| view.child(105)) {
                call!(profile, 9, 2 => i32); // PreferredColorScheme = Dark
            }
            let mut token = 0i64;
            for (index, kind) in [
                (34, Kind::Message),
                (7, Kind::NavigationStarting),
                (15, Kind::NavigationCompleted),
                (25, Kind::ProcessFailed),
            ] {
                let handler = handler(kind, session, sink);
                call!(self.0, index, handler.0 => *mut c_void, &mut token => *mut i64);
            }
        }
    }

    pub fn reduce_memory(&self) {
        const VIEW_19: GUID = GUID::from_u128(0x6921f954_79b0_437f_a997_c85811897c68);
        if let Some(view) = self.0.query(&VIEW_19) {
            unsafe { call!(view, 120, 1 => i32) }; // MemoryUsageTargetLevel = Low
        }
    }

    pub fn source(&self) -> String {
        unsafe { self.0.text(4) }
    }

    pub fn navigate(&self, address: &str) {
        unsafe { call!(self.0, 5, wide(address).as_ptr() => *const u16) };
    }

    pub fn execute(&self, script: &str) -> bool {
        unsafe { call!(self.0, 29, wide(script).as_ptr() => *const u16, std::ptr::null_mut() => *mut c_void) >= 0 }
    }
}
