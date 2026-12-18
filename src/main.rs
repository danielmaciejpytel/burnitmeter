//! Burnitmeter: remaining Claude and Codex limits in the Windows tray.
#![windows_subsystem = "windows"]

mod claude_files;
mod claude_source;
mod claude_web;
mod codex;
mod hint;
mod limits;
mod menu;
mod paint;
mod paths;
#[cfg(feature = "preview")]
mod preview;
mod schedule;
mod time;
mod tray;
mod watch;
mod webview;

use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::Threading::CreateMutexW;

/// Zero-terminated UTF-16 text for Windows calls.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// # Safety
/// `text` must point to zero-terminated UTF-16 text.
pub unsafe fn from_wide(text: *const u16) -> String {
    let length = (0..).take_while(|&index| *text.add(index) != 0).count();
    String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| arguments.iter().any(|argument| argument == name);
    if has("--claude-status") {
        return claude_files::capture_status_line();
    }
    if has("--check") {
        let codex = codex::read().snapshot.map(|snapshot| snapshot.to_json());
        let claude = claude_files::read().map(|snapshot| snapshot.to_json());
        let report = serde_json::json!({ "codex": codex, "claude": claude }).to_string();
        let _ = paths::write_atomic(&paths::data().join("check.json"), &report);
        return;
    }
    unsafe {
        // Held until the process ends; a second copy closes itself.
        CreateMutexW(std::ptr::null(), 1, wide(r"Local\Daniel.Burnitmeter").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS && !cfg!(feature = "preview") {
            return;
        }
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    }
    tray::start(has("--connect-claude"), has("--live"));
}
