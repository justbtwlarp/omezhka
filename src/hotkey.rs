//! F11 hotkey handling.
//!
//! Preferred path: the host keyboard callback (VISE ABI 1.4) records a press
//! in an atomic flag, which the script tick consumes. The callback runs on the
//! game window thread and never touches game state or invokes natives.
//!
//! Fallback path: when the host does not offer keyboard callbacks, the tick
//! polls `GetAsyncKeyState` only while the foreground window belongs to this
//! process, and detects the press edge locally.

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use std::panic::catch_unwind;

use crate::abi::VISE_KEY_MOD_REPEAT;

pub(crate) const HOTKEY_NAME: &str = "F11";
pub(crate) const HOTKEY_VK: u32 = 0x7A;

static HOTKEY_PRESSED: AtomicBool = AtomicBool::new(false);

/// Host keyboard callback. Runs on the game window thread.
pub(crate) unsafe extern "C" fn on_key_event(
    _user: *mut c_void,
    vk_code: u32,
    down: i32,
    modifiers: u32,
) {
    let _ = catch_unwind(|| {
        if vk_code == HOTKEY_VK && down != 0 && (modifiers & VISE_KEY_MOD_REPEAT) == 0 {
            HOTKEY_PRESSED.store(true, Ordering::Release);
        }
    });
}

/// Consumes a press recorded by the host keyboard callback.
pub(crate) fn take_event_press() -> bool {
    HOTKEY_PRESSED.swap(false, Ordering::AcqRel)
}

/// Clears any pending press recorded by the host keyboard callback.
pub(crate) fn clear_event_press() {
    HOTKEY_PRESSED.store(false, Ordering::Release);
}

/// Edge detector for the foreground polling fallback.
pub(crate) struct PollState {
    was_down: bool,
}

impl PollState {
    pub(crate) const fn new() -> Self {
        Self { was_down: false }
    }

    pub(crate) fn pressed(&mut self) -> bool {
        self.edge(is_virtual_key_down_foreground(HOTKEY_VK as i32))
    }

    fn edge(&mut self, down: bool) -> bool {
        let pressed = down && !self.was_down;
        self.was_down = down;
        pressed
    }
}

#[cfg(windows)]
fn is_virtual_key_down_foreground(vk: i32) -> bool {
    type Hwnd = *mut c_void;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(v_key: i32) -> i16;
        fn GetForegroundWindow() -> Hwnd;
        fn GetWindowThreadProcessId(hwnd: Hwnd, process_id: *mut u32) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
    }

    // SAFETY: plain Win32 queries with valid out-pointers for the call.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() {
            return false;
        }
        let mut process_id = 0u32;
        GetWindowThreadProcessId(window, &mut process_id);
        if process_id == 0 || process_id != GetCurrentProcessId() {
            return false;
        }
        (GetAsyncKeyState(vk) as u16 & 0x8000) != 0
    }
}

#[cfg(not(windows))]
fn is_virtual_key_down_foreground(_vk: i32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_edge_triggers_once_per_press() {
        let mut poll = PollState::new();
        assert!(!poll.edge(false));
        assert!(poll.edge(true));
        assert!(!poll.edge(true));
        assert!(!poll.edge(false));
        assert!(poll.edge(true));
    }
}
