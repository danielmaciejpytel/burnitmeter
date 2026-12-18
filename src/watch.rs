//! Signs that Claude is in use, without reading any file: change notifications on the
//! Claude Code projects folder and on the Claude Desktop data folders.
//!
//! A notification that fired stays quiet until `rearm`, which the tray calls at most
//! every 30 seconds, so a busy folder wakes the application rarely.

use crate::{claude_files, paths, wide};
use std::cell::RefCell;
use std::path::Path;
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Signal {
    /// Claude Code wrote to a conversation.
    Activity,
    /// Claude Desktop changed its files, possibly its usage history.
    Desktop,
}

struct Watch {
    handle: HANDLE,
    signal: Signal,
    armed: bool,
}

thread_local!(static WATCHES: RefCell<Vec<Watch>> = const { RefCell::new(Vec::new()) });

fn add(folder: &Path, subtree: bool, signal: Signal) {
    let handle = unsafe {
        FindFirstChangeNotificationW(
            wide(&folder.to_string_lossy()).as_ptr(),
            subtree.into(),
            FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
        )
    };
    if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
        WATCHES.with_borrow_mut(|watches| watches.push(Watch { handle, signal, armed: true }));
    }
}

pub fn start() {
    add(&paths::home().join(r".claude\projects"), true, Signal::Activity);
    for folder in claude_files::desktop_folders() {
        add(&folder, false, Signal::Desktop);
    }
}

/// Handles to wait for; position `n` in this list is passed to `fired`.
pub fn handles() -> Vec<HANDLE> {
    WATCHES.with_borrow(|watches| watches.iter().filter(|watch| watch.armed).map(|watch| watch.handle).collect())
}

pub fn fired(position: usize) -> Option<Signal> {
    WATCHES.with_borrow_mut(|watches| {
        let watch = watches.iter_mut().filter(|watch| watch.armed).nth(position)?;
        watch.armed = false;
        Some(watch.signal)
    })
}

pub fn rearm() {
    WATCHES.with_borrow_mut(|watches| {
        watches.retain_mut(|watch| {
            if !watch.armed {
                // A folder that disappeared cannot be watched any longer.
                if unsafe { FindNextChangeNotification(watch.handle) } == 0 {
                    unsafe { FindCloseChangeNotification(watch.handle) };
                    return false;
                }
                watch.armed = true;
            }
            true
        })
    });
}

pub fn stop() {
    WATCHES.with_borrow_mut(|watches| {
        for watch in watches.drain(..) {
            unsafe { FindCloseChangeNotification(watch.handle) };
        }
    });
}
