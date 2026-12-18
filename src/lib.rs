//! omezhka: a VISE native plugin for GTA VI 1.0.2.1.
//!
//! The plugin strips the worn clothing from the currently controlled
//! protagonist (Jason or Lucia) without changing the ped model, keeps body,
//! face, and hair kits, and restores the saved outfit with the same key.

mod abi;
mod catalog;
mod game;
mod hotkey;
mod logging;
mod outfit;

#[cfg(test)]
mod tests;

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, MutexGuard};

use abi::{
    status_name, Host, ViseHandle, ViseHostApi, VisePluginInfo, ViseStatus, ViseStrView,
    VISE_ABI_MAJOR, VISE_ABI_MINOR, VISE_ERR_ALREADY_REGISTERED, VISE_ERR_INTERNAL,
    VISE_ERR_INVALID_ARG, VISE_ERR_NOT_SUPPORTED, VISE_OK,
};
use game::Natives;
use hotkey::{
    clear_event_press, on_key_event, take_event_press, PollState, HOTKEY_NAME,
};
use logging::{info, warn};
use outfit::OutfitController;

const PLUGIN_NAME: &str = "omezhka";
const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
const PLUGIN_AUTHOR: &str = "omezhka contributors";

static STATE: Mutex<Option<PluginState>> = Mutex::new(None);

enum HotkeyMode {
    Events,
    Polling(PollState),
}

struct PluginState {
    host: Host,
    natives: Option<Natives>,
    natives_wait_logged: bool,
    tick_handle: ViseHandle,
    key_handle: Option<ViseHandle>,
    hotkey: HotkeyMode,
    outfit: OutfitController,
}

fn lock_state() -> MutexGuard<'static, Option<PluginState>> {
    STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Plugin entry point exported for VISE (`vise_plugin_init`).
#[no_mangle]
pub unsafe extern "C" fn vise_plugin_init(
    host: *const ViseHostApi,
    info_out: *mut VisePluginInfo,
) -> ViseStatus {
    catch_unwind(AssertUnwindSafe(|| init_plugin(host, info_out))).unwrap_or(VISE_ERR_INTERNAL)
}

/// Plugin teardown exported for VISE (`vise_plugin_shutdown`).
#[no_mangle]
pub unsafe extern "C" fn vise_plugin_shutdown(host: *const ViseHostApi) {
    let _ = catch_unwind(AssertUnwindSafe(|| shutdown_plugin(host)));
}

fn init_plugin(host_ptr: *const ViseHostApi, info_out: *mut VisePluginInfo) -> ViseStatus {
    let host = match Host::new(host_ptr) {
        Ok(host) => host,
        Err(status) => return status,
    };
    if info_out.is_null() {
        return VISE_ERR_INVALID_ARG;
    }
    if !host.has_capability("script_tick") {
        return VISE_ERR_NOT_SUPPORTED;
    }

    let plugin_info = VisePluginInfo {
        size: size_of::<VisePluginInfo>() as u32,
        abi_major: VISE_ABI_MAJOR,
        abi_minor: VISE_ABI_MINOR,
        name: ViseStrView::new(PLUGIN_NAME),
        version: ViseStrView::new(PLUGIN_VERSION),
        author: ViseStrView::new(PLUGIN_AUTHOR),
    };
    // SAFETY: `info_out` is non-null and points to the host-provided output
    // structure for the duration of `vise_plugin_init`.
    unsafe { info_out.write(plugin_info) };

    if lock_state().is_some() {
        return VISE_ERR_ALREADY_REGISTERED;
    }

    let natives = if host.has_capability("natives") {
        Natives::resolve(host).ok()
    } else {
        None
    };

    let mut key_handle = ViseHandle::ZERO;
    let keyboard_registered = host.supports_keyboard()
        && host.has_capability("keyboard")
        && host.register_key(on_key_event, ptr::null_mut(), &mut key_handle) == VISE_OK
        && key_handle.is_valid();

    clear_event_press();
    let hotkey = if keyboard_registered {
        HotkeyMode::Events
    } else {
        HotkeyMode::Polling(PollState::new())
    };
    let state = PluginState {
        host,
        natives,
        natives_wait_logged: false,
        tick_handle: ViseHandle::ZERO,
        key_handle: keyboard_registered.then_some(key_handle),
        hotkey,
        outfit: OutfitController::new(),
    };

    {
        let mut guard = lock_state();
        if guard.is_some() {
            drop(guard);
            if keyboard_registered {
                let _ = host.unregister_key(key_handle);
            }
            return VISE_ERR_ALREADY_REGISTERED;
        }
        *guard = Some(state);
    }

    let mut tick_handle = ViseHandle::ZERO;
    let status = host.register_tick(on_tick, ptr::null_mut(), &mut tick_handle);
    if status != VISE_OK {
        let removed = lock_state().take();
        if let Some(state) = removed {
            if let Some(key_handle) = state.key_handle {
                let _ = host.unregister_key(key_handle);
            }
        }
        clear_event_press();
        return status;
    }

    {
        let mut guard = lock_state();
        let Some(state) = guard.as_mut() else {
            drop(guard);
            let _ = host.unregister_tick(tick_handle);
            if keyboard_registered {
                let _ = host.unregister_key(key_handle);
            }
            clear_event_press();
            return VISE_ERR_INTERNAL;
        };
        state.tick_handle = tick_handle;
    }

    let input = if keyboard_registered {
        "keyboard events"
    } else {
        "foreground polling"
    };
    info(
        host,
        &format!(
            "loaded ({HOTKEY_NAME} toggles outfit for the current protagonist; input: {input})"
        ),
    );
    VISE_OK
}

fn shutdown_plugin(host_ptr: *const ViseHostApi) {
    let Ok(host) = Host::new(host_ptr) else {
        return;
    };

    let state = {
        let mut guard = lock_state();
        let matches_host = guard
            .as_ref()
            .is_some_and(|state| state.host.as_ptr() == host_ptr);
        if matches_host {
            guard.take()
        } else {
            None
        }
    };
    let Some(state) = state else {
        return;
    };

    if state.tick_handle.is_valid() {
        let status = host.unregister_tick(state.tick_handle);
        if status != VISE_OK {
            warn(
                host,
                &format!("failed to unregister tick: {}", status_name(status)),
            );
        }
    }
    if let Some(key_handle) = state.key_handle {
        let status = host.unregister_key(key_handle);
        if status != VISE_OK {
            warn(
                host,
                &format!(
                    "failed to unregister keyboard callback: {}",
                    status_name(status)
                ),
            );
        }
    }
    clear_event_press();
    // Natives are unavailable during shutdown, so the game releases any
    // collections when the script session ends. Dropping the state here is
    // enough; no native calls are made after the tick is unregistered.
    drop(state);
    info(host, "shutdown complete");
}

unsafe extern "C" fn on_tick(_user: *mut c_void, dt_seconds: f64) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut guard = lock_state();
        let Some(state) = guard.as_mut() else {
            return;
        };
        tick_state(state, dt_seconds);
    }));
}

fn tick_state(state: &mut PluginState, dt_seconds: f64) {
    let host = state.host;

    let natives = if let Some(natives) = state.natives {
        natives
    } else {
        if !host.has_capability("natives") {
            if !state.natives_wait_logged {
                state.natives_wait_logged = true;
                info(
                    host,
                    "native calls are unavailable on this host (offline mode); idling",
                );
            }
            return;
        }

        match Natives::resolve(host) {
            Ok(natives) => {
                state.natives = Some(natives);
                state.natives_wait_logged = false;
                info(host, "native calls are ready");
                natives
            }
            Err(error) => {
                if !state.natives_wait_logged {
                    state.natives_wait_logged = true;
                    warn(
                        host,
                        &format!("native calls are not ready yet: {error}; retrying"),
                    );
                }
                return;
            }
        }
    };

    let dt = if dt_seconds.is_finite() && dt_seconds > 0.0 {
        dt_seconds
    } else {
        0.0
    };
    let toggle_pressed = match &mut state.hotkey {
        HotkeyMode::Events => take_event_press(),
        HotkeyMode::Polling(poll) => poll.pressed(),
    };
    state.outfit.tick(host, natives, dt, toggle_pressed);
}
