//! Safe wrapper around the prefix of the VISE C ABI used by this plugin.
//!
//! VISE passes a size-tagged host vtable to `vise_plugin_init`. The plugin
//! requires ABI 1.1 (native dispatch and name resolution). Keyboard event
//! callbacks were appended in ABI 1.4 and are used only when the host reports
//! that minor version and a table large enough to contain those slots.
//!
//! The host table is read field by field with raw pointer reads after the
//! size and ABI version have been validated. This avoids creating a Rust
//! reference that would cover fields the host did not actually provide.

#![allow(dead_code)]

use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use core::ptr::addr_of;

pub const VISE_ABI_MAJOR: u16 = 1;
pub const VISE_ABI_MINOR: u16 = 1;

pub const VISE_NATIVE_MAX_ARGS: usize = 32;
pub const VISE_NATIVE_MAX_RETURNS: usize = 4;

pub const VISE_KEY_MOD_REPEAT: u32 = 1 << 3;

pub type ViseStatus = i32;

pub const VISE_OK: ViseStatus = 0;
pub const VISE_ERR_INVALID_ARG: ViseStatus = 1;
pub const VISE_ERR_ABI_MISMATCH: ViseStatus = 2;
pub const VISE_ERR_NOT_SUPPORTED: ViseStatus = 3;
pub const VISE_ERR_ALREADY_REGISTERED: ViseStatus = 4;
pub const VISE_ERR_OUT_OF_MEMORY: ViseStatus = 5;
pub const VISE_ERR_NOT_FOUND: ViseStatus = 6;
pub const VISE_ERR_UNAVAILABLE: ViseStatus = 7;
pub const VISE_ERR_INTERNAL: ViseStatus = 8;

pub fn status_name(status: ViseStatus) -> &'static str {
    match status {
        VISE_OK => "ok",
        VISE_ERR_INVALID_ARG => "invalid_argument",
        VISE_ERR_ABI_MISMATCH => "abi_mismatch",
        VISE_ERR_NOT_SUPPORTED => "not_supported",
        VISE_ERR_ALREADY_REGISTERED => "already_registered",
        VISE_ERR_OUT_OF_MEMORY => "out_of_memory",
        VISE_ERR_NOT_FOUND => "not_found",
        VISE_ERR_UNAVAILABLE => "unavailable",
        VISE_ERR_INTERNAL => "internal_error",
        _ => "unknown_error",
    }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Trace = 0,
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
}

/// Borrowed UTF-8 string view (`vise_str_view_t`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ViseStrView {
    pub data: *const u8,
    pub len: usize,
}

impl ViseStrView {
    pub fn new(text: &str) -> Self {
        Self {
            data: text.as_ptr(),
            len: text.len(),
        }
    }
}

/// Generation-counted VISE host object handle (`vise_handle_t`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ViseHandle {
    pub id: u32,
    pub generation: u32,
}

impl ViseHandle {
    pub const ZERO: Self = Self {
        id: 0,
        generation: 0,
    };

    pub fn is_valid(self) -> bool {
        self.id != 0
    }
}

/// 16-byte script handle for game entities, peds, and outfit requests.
///
/// RAGE script handles occupy two consecutive 64-bit slots in a native call.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NativeHandle {
    pub lo: u64,
    pub hi: u64,
}

impl NativeHandle {
    pub const ZERO: Self = Self { lo: 0, hi: 0 };

    pub fn is_zero(self) -> bool {
        self.lo == 0 && self.hi == 0
    }
}

/// Fixed-capacity native call frame (`vise_native_ctx_v1`).
///
/// Every argument or return value occupies one 64-bit slot, except 16-byte
/// native handles which occupy two consecutive slots.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ViseNativeCtx {
    pub size: u32,
    pub arg_count: u32,
    pub return_count: u32,
    pub flags: u32,
    pub args: [u64; VISE_NATIVE_MAX_ARGS],
    pub returns: [u64; VISE_NATIVE_MAX_RETURNS],
}

impl Default for ViseNativeCtx {
    fn default() -> Self {
        Self {
            size: size_of::<Self>() as u32,
            arg_count: 0,
            return_count: 0,
            flags: 0,
            args: [0; VISE_NATIVE_MAX_ARGS],
            returns: [0; VISE_NATIVE_MAX_RETURNS],
        }
    }
}

/// Builder and decoder for a single native invocation.
pub struct NativeCall {
    ctx: ViseNativeCtx,
}

impl NativeCall {
    pub fn new() -> Self {
        Self {
            ctx: ViseNativeCtx::default(),
        }
    }

    pub(crate) fn ctx_mut(&mut self) -> &mut ViseNativeCtx {
        &mut self.ctx
    }

    fn push_slots(&mut self, slots: &[u64]) {
        let start = self.ctx.arg_count as usize;
        let end = start + slots.len();
        assert!(
            end <= VISE_NATIVE_MAX_ARGS,
            "native call exceeds {VISE_NATIVE_MAX_ARGS} argument slots"
        );
        self.ctx.args[start..end].copy_from_slice(slots);
        self.ctx.arg_count = end as u32;
    }

    pub fn push_u64(&mut self, value: u64) {
        self.push_slots(&[value]);
    }

    pub fn push_u32(&mut self, value: u32) {
        self.push_u64(u64::from(value));
    }

    pub fn push_i32(&mut self, value: i32) {
        self.push_u64(u64::from(value as u32));
    }

    pub fn push_bool(&mut self, value: bool) {
        self.push_u64(u64::from(value));
    }

    pub fn push_native_handle(&mut self, handle: NativeHandle) {
        self.push_slots(&[handle.lo, handle.hi]);
    }

    pub fn return_u64(&self) -> u64 {
        if self.ctx.return_count > 0 {
            self.ctx.returns[0]
        } else {
            0
        }
    }

    pub fn return_i32(&self) -> i32 {
        self.return_u64() as u32 as i32
    }

    pub fn return_bool(&self) -> bool {
        (self.return_u64() as u32) != 0
    }

    pub fn return_native_handle(&self) -> NativeHandle {
        if self.ctx.return_count >= 2 {
            NativeHandle {
                lo: self.ctx.returns[0],
                hi: self.ctx.returns[1],
            }
        } else {
            NativeHandle::ZERO
        }
    }
}

impl Default for NativeCall {
    fn default() -> Self {
        Self::new()
    }
}

pub type ViseTickFn = unsafe extern "C" fn(*mut c_void, f64);
pub type ViseUiFn = unsafe extern "C" fn(*mut c_void);
pub type ViseLogFn = unsafe extern "C" fn(*mut c_void, LogLevel, ViseStrView);
pub type ViseRegisterTickFn = unsafe extern "C" fn(
    *mut c_void,
    ViseTickFn,
    *mut c_void,
    *mut ViseHandle,
) -> ViseStatus;
pub type ViseUnregisterTickFn = unsafe extern "C" fn(*mut c_void, ViseHandle) -> ViseStatus;
pub type ViseQueryCapabilityFn =
    unsafe extern "C" fn(*mut c_void, ViseStrView, *mut i32) -> ViseStatus;
pub type ViseRegisterUiFn = unsafe extern "C" fn(
    *mut c_void,
    ViseStrView,
    ViseUiFn,
    *mut c_void,
    *mut ViseHandle,
) -> ViseStatus;
pub type ViseUnregisterUiFn = unsafe extern "C" fn(*mut c_void, ViseHandle) -> ViseStatus;
pub type ViseInvokeNativeFn =
    unsafe extern "C" fn(*mut c_void, u64, *mut ViseNativeCtx) -> ViseStatus;
pub type ViseInvokeInterfaceFn =
    unsafe extern "C" fn(*mut c_void, u32, u32, *mut ViseNativeCtx) -> ViseStatus;
pub type ViseResolveNativeNameFn =
    unsafe extern "C" fn(*mut c_void, ViseStrView, *mut u64) -> ViseStatus;
pub type ViseIsMenuOpenFn = unsafe extern "C" fn(*mut c_void, *mut i32) -> ViseStatus;
pub type ViseTargetImageFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> ViseStatus;
pub type ViseEventFn = unsafe extern "C" fn(*mut c_void, ViseStrView, ViseStrView);
pub type ViseSubscribeEventFn = unsafe extern "C" fn(
    *mut c_void,
    ViseStrView,
    ViseEventFn,
    *mut c_void,
    *mut ViseHandle,
) -> ViseStatus;
pub type ViseUnsubscribeEventFn = unsafe extern "C" fn(*mut c_void, ViseHandle) -> ViseStatus;
pub type ViseEmitEventFn = unsafe extern "C" fn(
    *mut c_void,
    ViseStrView,
    ViseStrView,
    u32,
) -> ViseStatus;
pub type ViseScriptFn = unsafe extern "C" fn(*mut c_void);
pub type ViseRegisterScriptFn = unsafe extern "C" fn(
    *mut c_void,
    ViseScriptFn,
    *mut c_void,
    *mut ViseHandle,
) -> ViseStatus;
pub type ViseUnregisterScriptFn = unsafe extern "C" fn(*mut c_void, ViseHandle) -> ViseStatus;
pub type ViseScriptWaitFn = unsafe extern "C" fn(*mut c_void, f64) -> ViseStatus;
pub type ViseHudFn = unsafe extern "C" fn(*mut c_void, *const c_void);
pub type ViseRegisterHudFn = unsafe extern "C" fn(
    *mut c_void,
    ViseHudFn,
    *mut c_void,
    *mut ViseHandle,
) -> ViseStatus;
pub type ViseUnregisterHudFn = unsafe extern "C" fn(*mut c_void, ViseHandle) -> ViseStatus;
pub type ViseKeyFn =
    unsafe extern "C" fn(*mut c_void, u32, i32, u32);
pub type ViseRegisterKeyFn = unsafe extern "C" fn(
    *mut c_void,
    ViseKeyFn,
    *mut c_void,
    *mut ViseHandle,
) -> ViseStatus;
pub type ViseUnregisterKeyFn = unsafe extern "C" fn(*mut c_void, ViseHandle) -> ViseStatus;

/// Host vtable prefix through ABI 1.4 (`vise_host_api_v1`).
///
/// Only the fields through `resolve_native_name` are required by this plugin.
/// Fields up to `unregister_key` are declared so that the layout and offsets
/// of the optional keyboard callback slots are exact. They are read only when
/// the host table's `size` and `abi_minor` cover them.
#[repr(C)]
pub struct ViseHostApi {
    pub size: u32,
    pub abi_major: u16,
    pub abi_minor: u16,
    pub ctx: *mut c_void,

    pub log: Option<ViseLogFn>,
    pub register_tick: Option<ViseRegisterTickFn>,
    pub unregister_tick: Option<ViseUnregisterTickFn>,
    pub query_capability: Option<ViseQueryCapabilityFn>,
    pub register_ui: Option<ViseRegisterUiFn>,
    pub unregister_ui: Option<ViseUnregisterUiFn>,
    pub invoke_native: Option<ViseInvokeNativeFn>,
    pub invoke_interface: Option<ViseInvokeInterfaceFn>,
    pub resolve_native_name: Option<ViseResolveNativeNameFn>,

    // --- ABI 1.2 ---
    pub is_menu_open: Option<ViseIsMenuOpenFn>,
    pub target_image: Option<ViseTargetImageFn>,

    // --- ABI 1.3 ---
    pub subscribe_event: Option<ViseSubscribeEventFn>,
    pub unsubscribe_event: Option<ViseUnsubscribeEventFn>,
    pub emit_event: Option<ViseEmitEventFn>,

    // --- ABI 1.4 ---
    pub register_script: Option<ViseRegisterScriptFn>,
    pub unregister_script: Option<ViseUnregisterScriptFn>,
    pub script_wait: Option<ViseScriptWaitFn>,
    pub register_hud: Option<ViseRegisterHudFn>,
    pub unregister_hud: Option<ViseUnregisterHudFn>,
    pub register_key: Option<ViseRegisterKeyFn>,
    pub unregister_key: Option<ViseUnregisterKeyFn>,
}

/// Minimum host table size required by this plugin (ABI 1.1 prefix).
const HOST_REQUIRED_SIZE: u32 =
    (offset_of!(ViseHostApi, resolve_native_name) + size_of::<usize>()) as u32;

/// Size required for the ABI 1.4 keyboard callback slots.
const HOST_KEYBOARD_SIZE: u32 =
    (offset_of!(ViseHostApi, unregister_key) + size_of::<usize>()) as u32;

/// Plugin metadata passed back to the host (`vise_plugin_info_v1`).
#[repr(C)]
pub struct VisePluginInfo {
    pub size: u32,
    pub abi_major: u16,
    pub abi_minor: u16,
    pub name: ViseStrView,
    pub version: ViseStrView,
    pub author: ViseStrView,
}

/// Copyable handle to the host vtable.
///
/// The host keeps the table and its context alive for the whole plugin
/// lifetime. `Host` is only used while `STATE` is locked or during init and
/// shutdown, so no host call runs concurrently.
#[derive(Clone, Copy)]
pub struct Host {
    api: *const ViseHostApi,
}

// SAFETY: the plugin serializes all host calls behind a mutex (and the
// keyboard callback only touches an atomic flag). VISE keeps the table alive
// until after `vise_plugin_shutdown`.
unsafe impl Send for Host {}

impl Host {
    pub fn new(api: *const ViseHostApi) -> Result<Self, ViseStatus> {
        if api.is_null() {
            return Err(VISE_ERR_INVALID_ARG);
        }

        // SAFETY: `api` is non-null and points to the host table passed to
        // `vise_plugin_init`. The size and ABI fields are the first 8 bytes of
        // every host table version.
        let (size, major, minor) = unsafe {
            (
                addr_of!((*api).size).read(),
                addr_of!((*api).abi_major).read(),
                addr_of!((*api).abi_minor).read(),
            )
        };

        if size < HOST_REQUIRED_SIZE || major != VISE_ABI_MAJOR || minor < VISE_ABI_MINOR {
            return Err(VISE_ERR_ABI_MISMATCH);
        }

        let host = Self { api };
        // SAFETY: all slots below end at or before HOST_REQUIRED_SIZE, which
        // was validated against the host-provided table size above.
        let required = unsafe {
            [
                host.read_field::<Option<ViseLogFn>>(offset_of!(ViseHostApi, log))
                    .is_some(),
                host.read_field::<Option<ViseRegisterTickFn>>(offset_of!(
                    ViseHostApi,
                    register_tick
                ))
                .is_some(),
                host.read_field::<Option<ViseUnregisterTickFn>>(offset_of!(
                    ViseHostApi,
                    unregister_tick
                ))
                .is_some(),
                host.read_field::<Option<ViseQueryCapabilityFn>>(offset_of!(
                    ViseHostApi,
                    query_capability
                ))
                .is_some(),
                host.read_field::<Option<ViseInvokeNativeFn>>(offset_of!(
                    ViseHostApi,
                    invoke_native
                ))
                .is_some(),
                host.read_field::<Option<ViseResolveNativeNameFn>>(offset_of!(
                    ViseHostApi,
                    resolve_native_name
                ))
                .is_some(),
            ]
        };
        if required.iter().all(|present| *present) {
            Ok(host)
        } else {
            Err(VISE_ERR_INVALID_ARG)
        }
    }

    pub fn as_ptr(self) -> *const ViseHostApi {
        self.api
    }

    /// Reads a vtable slot. The caller guarantees the slot lies within the
    /// validated host table size.
    unsafe fn read_field<T: Copy>(self, offset: usize) -> T {
        // SAFETY: `api` is valid for the validated prefix of the host table
        // and `offset` points at a field of type `T` in that prefix.
        unsafe { self.api.cast::<u8>().add(offset).cast::<T>().read_unaligned() }
    }

    fn table_size(self) -> u32 {
        // SAFETY: the size field is part of every validated host table.
        unsafe { self.read_field::<u32>(offset_of!(ViseHostApi, size)) }
    }

    pub fn supports_keyboard(self) -> bool {
        // SAFETY: the ABI minor field is part of every validated host table.
        let minor = unsafe { self.read_field::<u16>(offset_of!(ViseHostApi, abi_minor)) };
        minor >= 4 && self.table_size() >= HOST_KEYBOARD_SIZE
    }

    pub fn log(self, level: LogLevel, message: &str) {
        let log = unsafe { self.read_field::<Option<ViseLogFn>>(offset_of!(ViseHostApi, log)) };
        if let Some(log) = log {
            let ctx = unsafe { self.read_field::<*mut c_void>(offset_of!(ViseHostApi, ctx)) };
            // SAFETY: the table is valid and the view borrows `message` for the
            // duration of this synchronous call.
            unsafe { log(ctx, level, ViseStrView::new(message)) };
        }
    }

    pub fn has_capability(self, name: &str) -> bool {
        let query = unsafe {
            self.read_field::<Option<ViseQueryCapabilityFn>>(offset_of!(
                ViseHostApi,
                query_capability
            ))
        };
        let Some(query) = query else {
            return false;
        };
        let ctx = unsafe { self.read_field::<*mut c_void>(offset_of!(ViseHostApi, ctx)) };
        let mut present = 0i32;
        // SAFETY: the table is valid and `name` outlives the call.
        let status = unsafe { query(ctx, ViseStrView::new(name), &mut present) };
        status == VISE_OK && present != 0
    }

    pub fn register_tick(
        self,
        callback: ViseTickFn,
        user: *mut c_void,
        out_handle: &mut ViseHandle,
    ) -> ViseStatus {
        let register = unsafe {
            self.read_field::<Option<ViseRegisterTickFn>>(offset_of!(ViseHostApi, register_tick))
        };
        let Some(register) = register else {
            return VISE_ERR_NOT_SUPPORTED;
        };
        let ctx = unsafe { self.read_field::<*mut c_void>(offset_of!(ViseHostApi, ctx)) };
        // SAFETY: the table is valid and `out_handle` is a live local.
        unsafe { register(ctx, callback, user, out_handle) }
    }

    pub fn unregister_tick(self, handle: ViseHandle) -> ViseStatus {
        let unregister = unsafe {
            self.read_field::<Option<ViseUnregisterTickFn>>(offset_of!(
                ViseHostApi,
                unregister_tick
            ))
        };
        let Some(unregister) = unregister else {
            return VISE_ERR_NOT_SUPPORTED;
        };
        let ctx = unsafe { self.read_field::<*mut c_void>(offset_of!(ViseHostApi, ctx)) };
        // SAFETY: the table is valid; stale handles are rejected by the host.
        unsafe { unregister(ctx, handle) }
    }

    pub fn invoke_native(self, hash: u64, call: &mut ViseNativeCtx) -> ViseStatus {
        let invoke = unsafe {
            self.read_field::<Option<ViseInvokeNativeFn>>(offset_of!(ViseHostApi, invoke_native))
        };
        let Some(invoke) = invoke else {
            return VISE_ERR_NOT_SUPPORTED;
        };
        let ctx = unsafe { self.read_field::<*mut c_void>(offset_of!(ViseHostApi, ctx)) };
        // SAFETY: the table is valid and `call` is a live, correctly sized
        // native call frame for the duration of the call.
        unsafe { invoke(ctx, hash, call) }
    }

    pub fn resolve_native_name(self, name: &str) -> Result<u64, ViseStatus> {
        let resolve = unsafe {
            self.read_field::<Option<ViseResolveNativeNameFn>>(offset_of!(
                ViseHostApi,
                resolve_native_name
            ))
        };
        let Some(resolve) = resolve else {
            return Err(VISE_ERR_NOT_SUPPORTED);
        };
        let ctx = unsafe { self.read_field::<*mut c_void>(offset_of!(ViseHostApi, ctx)) };
        let mut hash = 0u64;
        // SAFETY: the table is valid and `name` outlives the call.
        let status = unsafe { resolve(ctx, ViseStrView::new(name), &mut hash) };
        if status != VISE_OK {
            Err(status)
        } else if hash == 0 {
            Err(VISE_ERR_NOT_FOUND)
        } else {
            Ok(hash)
        }
    }

    pub fn register_key(
        self,
        callback: ViseKeyFn,
        user: *mut c_void,
        out_handle: &mut ViseHandle,
    ) -> ViseStatus {
        if !self.supports_keyboard() {
            return VISE_ERR_NOT_SUPPORTED;
        }
        let register = unsafe {
            self.read_field::<Option<ViseRegisterKeyFn>>(offset_of!(ViseHostApi, register_key))
        };
        let Some(register) = register else {
            return VISE_ERR_NOT_SUPPORTED;
        };
        let ctx = unsafe { self.read_field::<*mut c_void>(offset_of!(ViseHostApi, ctx)) };
        // SAFETY: the slot is within the validated table size and `out_handle`
        // is a live local.
        unsafe { register(ctx, callback, user, out_handle) }
    }

    pub fn unregister_key(self, handle: ViseHandle) -> ViseStatus {
        if !self.supports_keyboard() {
            return VISE_ERR_NOT_SUPPORTED;
        }
        let unregister = unsafe {
            self.read_field::<Option<ViseUnregisterKeyFn>>(offset_of!(
                ViseHostApi,
                unregister_key
            ))
        };
        let Some(unregister) = unregister else {
            return VISE_ERR_NOT_SUPPORTED;
        };
        let ctx = unsafe { self.read_field::<*mut c_void>(offset_of!(ViseHostApi, ctx)) };
        // SAFETY: the slot is within the validated table size; stale handles
        // are rejected by the host.
        unsafe { unregister(ctx, handle) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_layout_matches_sdk_header() {
        assert_eq!(size_of::<ViseStrView>(), 16);
        assert_eq!(size_of::<ViseHandle>(), 8);
        assert_eq!(size_of::<NativeHandle>(), 16);
        assert_eq!(size_of::<ViseNativeCtx>(), 304);
        assert_eq!(offset_of!(ViseNativeCtx, args), 16);
        assert_eq!(offset_of!(ViseNativeCtx, returns), 272);
        assert_eq!(size_of::<VisePluginInfo>(), 56);
        assert_eq!(size_of::<ViseHostApi>(), 184);
        assert_eq!(offset_of!(ViseHostApi, resolve_native_name), 80);
        assert_eq!(offset_of!(ViseHostApi, register_key), 168);
        assert_eq!(offset_of!(ViseHostApi, unregister_key), 176);
        assert_eq!(HOST_REQUIRED_SIZE, 88);
        assert_eq!(HOST_KEYBOARD_SIZE, 184);
    }

    #[test]
    fn native_call_encodes_two_slot_handles_and_returns() {
        let handle = NativeHandle {
            lo: 0x1122_3344_5566_7788,
            hi: 0x99AA_BBCC_DDEE_FF00,
        };
        let mut call = NativeCall::new();
        call.push_native_handle(handle);
        call.push_i32(-7);
        call.push_bool(true);
        assert_eq!(call.ctx.arg_count, 4);
        assert_eq!(call.ctx.args[0], handle.lo);
        assert_eq!(call.ctx.args[1], handle.hi);
        assert_eq!(call.ctx.args[2], u64::from((-7i32) as u32));
        assert_eq!(call.ctx.args[3], 1);

        call.ctx.return_count = 2;
        call.ctx.returns[0] = handle.lo;
        call.ctx.returns[1] = handle.hi;
        assert_eq!(call.return_native_handle(), handle);

        call.ctx.return_count = 0;
        assert!(call.return_native_handle().is_zero());
    }

    #[test]
    fn vise_handle_validity_depends_on_id() {
        assert!(!ViseHandle::ZERO.is_valid());
        assert!(ViseHandle {
            id: 1,
            generation: 0
        }
        .is_valid());
        assert!(!ViseHandle {
            id: 0,
            generation: 7
        }
        .is_valid());
    }
}
