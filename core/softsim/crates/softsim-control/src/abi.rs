//! C ABI surface matching `interfaces/control.h`.
//!
//! The L3 orchestrator itself is pure Rust; these adapters let the existing
//! C++ AIDL/HIDL front-ends, bridge backends and Zygisk host register their
//! callbacks without pulling Rust into their generated binder code.

use std::ffi::{c_char, c_void, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::Arc;
use std::time::Duration;

use crate::backend::CardBackend;
use crate::control::Control;
use crate::error::*;
use crate::front::UimFront;
use crate::host::HostApi;
use crate::types::*;

const MAX_ATR: usize = 64;
const MAX_APDU: usize = 4096;
const VSIM_MODE_PROPERTY: &[u8] = b"persist.softsim.vsim.mode\0";

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ControlConfigC {
    pub slot: i32,
    pub front_kind: i32,
    pub backend_kind: i32,
    pub atr: *const u8,
    pub atr_len: usize,
    pub apdu_idle_timeout_ms: u64,
    pub retry_gap_ms: u64,
    pub max_retries: u32,
    pub card_reset_delay_ms: u64,
    pub vsim_mode_property: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ControlEventC {
    pub slot: i32,
    pub event: i32,
    pub data: *const u8,
    pub data_len: usize,
    pub err_code: i32,
    pub transport: i32,
    pub has_transport: u8,
    pub usage: i32,
    pub has_usage: u8,
    pub apdu_timeout: i32,
    pub has_apdu_timeout: u8,
    pub disable_all_polling: i32,
    pub has_disable_all_polling: u8,
    pub poll_timer: i32,
    pub has_poll_timer: u8,
}

pub type FrontSendApdu = unsafe extern "C" fn(*mut c_void, i32, i32, *const u8, usize) -> i32;
pub type FrontSendEvent = unsafe extern "C" fn(*mut c_void, *const ControlEventC) -> i32;
pub type FrontHasIndication = unsafe extern "C" fn(*mut c_void) -> u8;
pub type FrontRadioReady = unsafe extern "C" fn(*mut c_void) -> u8;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ControlFrontCallbacks {
    pub ctx: *mut c_void,
    pub kind: i32,
    pub send_apdu: Option<FrontSendApdu>,
    pub send_event: Option<FrontSendEvent>,
    pub has_seen_indication: Option<FrontHasIndication>,
    pub radio_ready: Option<FrontRadioReady>,
}

pub type BackendAtr = unsafe extern "C" fn(*mut c_void, *mut u8, usize, *mut usize) -> i32;
pub type BackendReset = unsafe extern "C" fn(*mut c_void) -> i32;
pub type BackendTransmit =
    unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut u8, usize, *mut usize) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ControlBackendCallbacks {
    pub ctx: *mut c_void,
    pub kind: i32,
    pub atr: Option<BackendAtr>,
    pub reset: Option<BackendReset>,
    pub transmit: Option<BackendTransmit>,
}

pub type HostSetProperty = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> i32;
pub type HostGetProperty = unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_char, usize) -> i32;
pub type HostStartProcess = unsafe extern "C" fn(*mut c_void, *const c_char) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ControlHostCallbacks {
    pub ctx: *mut c_void,
    pub set_property: Option<HostSetProperty>,
    pub get_property: Option<HostGetProperty>,
    pub start_process: Option<HostStartProcess>,
}

struct CFront(ControlFrontCallbacks);

// SAFETY: the embedder must keep callbacks thread-safe for the lifetime of the
// Control handle, exactly as required by uim_front.h / card_backend.h.
unsafe impl Send for CFront {}
unsafe impl Sync for CFront {}

impl UimFront for CFront {
    fn kind(&self) -> FrontKind {
        FrontKind::from_code(self.0.kind)
    }

    fn send_apdu(&self, slot: i32, status: i32, rsp: &[u8]) -> Result<()> {
        let callback = self.0.send_apdu.ok_or(ControlError::NoFront)?;
        let rc = unsafe { callback(self.0.ctx, slot, status, rsp.as_ptr(), rsp.len()) };
        if rc == CONTROL_OK {
            Ok(())
        } else {
            Err(ControlError::Callback(rc))
        }
    }

    fn send_event(&self, event: &CardEvent) -> Result<()> {
        let callback = self.0.send_event.ok_or(ControlError::NoFront)?;
        let c_event = ControlEventC {
            slot: event.slot,
            event: event.event,
            data: event.atr.as_ptr(),
            data_len: event.atr.len(),
            err_code: event.err_code,
            transport: event.transport.unwrap_or(0),
            has_transport: u8::from(event.transport.is_some()),
            usage: event.usage.unwrap_or(0),
            has_usage: u8::from(event.usage.is_some()),
            apdu_timeout: event.apdu_timeout.unwrap_or(0),
            has_apdu_timeout: u8::from(event.apdu_timeout.is_some()),
            disable_all_polling: event.disable_all_polling.unwrap_or(0),
            has_disable_all_polling: u8::from(event.disable_all_polling.is_some()),
            poll_timer: event.poll_timer.unwrap_or(0),
            has_poll_timer: u8::from(event.poll_timer.is_some()),
        };
        let rc = unsafe { callback(self.0.ctx, &c_event) };
        if rc == CONTROL_OK {
            Ok(())
        } else {
            Err(ControlError::Callback(rc))
        }
    }

    fn has_seen_indication(&self) -> bool {
        self.0
            .has_seen_indication
            .map(|cb| unsafe { cb(self.0.ctx) != 0 })
            .unwrap_or(true)
    }

    fn radio_ready(&self) -> bool {
        self.0
            .radio_ready
            .map(|cb| unsafe { cb(self.0.ctx) != 0 })
            .unwrap_or(true)
    }
}

struct CBackend(ControlBackendCallbacks);

unsafe impl Send for CBackend {}
unsafe impl Sync for CBackend {}

impl CardBackend for CBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::from_code(self.0.kind)
    }

    fn atr(&self) -> Vec<u8> {
        let Some(callback) = self.0.atr else {
            return Vec::new();
        };
        let mut buffer = [0_u8; MAX_ATR];
        let mut len = 0_usize;
        let rc = unsafe { callback(self.0.ctx, buffer.as_mut_ptr(), buffer.len(), &mut len) };
        if rc != CONTROL_OK || len > buffer.len() {
            return Vec::new();
        }
        buffer[..len].to_vec()
    }

    fn reset(&self) -> Result<()> {
        match self.0.reset {
            Some(cb) => {
                let rc = unsafe { cb(self.0.ctx) };
                if rc == CONTROL_OK {
                    Ok(())
                } else {
                    Err(ControlError::Callback(rc))
                }
            }
            None => Ok(()),
        }
    }

    fn transmit(&self, cmd: &[u8]) -> Result<Vec<u8>> {
        let callback = self.0.transmit.ok_or(ControlError::NoBackend)?;
        let mut buffer = vec![0_u8; MAX_APDU];
        let mut len = 0_usize;
        let rc = unsafe {
            callback(
                self.0.ctx,
                cmd.as_ptr(),
                cmd.len(),
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut len,
            )
        };
        if rc != CONTROL_OK {
            return Err(ControlError::Callback(rc));
        }
        if len > buffer.len() {
            return Err(ControlError::BufferTooSmall { required: len });
        }
        buffer.truncate(len);
        Ok(buffer)
    }
}

struct CHost(ControlHostCallbacks);

unsafe impl Send for CHost {}
unsafe impl Sync for CHost {}

fn c_str(value: &str) -> Result<std::ffi::CString> {
    std::ffi::CString::new(value).map_err(|_| ControlError::BadArgument("interior NUL"))
}

impl HostApi for CHost {
    fn set_property(&self, key: &str, value: &str) -> Result<()> {
        let callback = self.0.set_property.ok_or(ControlError::NoHost)?;
        let key = c_str(key)?;
        let value = c_str(value)?;
        let rc = unsafe { callback(self.0.ctx, key.as_ptr(), value.as_ptr()) };
        if rc == CONTROL_OK {
            Ok(())
        } else {
            Err(ControlError::Callback(rc))
        }
    }

    fn get_property(&self, key: &str) -> Result<String> {
        let callback = self.0.get_property.ok_or(ControlError::NoHost)?;
        let key = c_str(key)?;
        let mut buffer = [0_u8; 512];
        let rc = unsafe { callback(self.0.ctx, key.as_ptr(), buffer.as_mut_ptr() as *mut c_char, buffer.len()) };
        if rc != CONTROL_OK {
            return Err(ControlError::Callback(rc));
        }
        Ok(unsafe { CStr::from_ptr(buffer.as_ptr() as *const c_char) }
            .to_string_lossy()
            .into_owned())
    }

    fn start_process(&self, command: &str) -> Result<()> {
        let callback = self.0.start_process.ok_or(ControlError::NoHost)?;
        let command = c_str(command)?;
        let rc = unsafe { callback(self.0.ctx, command.as_ptr()) };
        if rc == CONTROL_OK {
            Ok(())
        } else {
            Err(ControlError::Callback(rc))
        }
    }
}

fn guard<F: FnOnce() -> i32>(body: F) -> i32 {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(CONTROL_ERR_PANIC)
}

unsafe fn read_config(config: *const ControlConfigC) -> Result<crate::types::ControlConfig> {
    if config.is_null() {
        return Err(ControlError::Null);
    }
    let cfg = unsafe { *config };
    let atr = if cfg.atr.is_null() || cfg.atr_len == 0 {
        DEFAULT_ATR.to_vec()
    } else {
        unsafe { std::slice::from_raw_parts(cfg.atr, cfg.atr_len) }.to_vec()
    };
    let vsim_mode_property = if cfg.vsim_mode_property.is_null() {
        "persist.softsim.vsim.mode".to_string()
    } else {
        unsafe { CStr::from_ptr(cfg.vsim_mode_property) }
            .to_string_lossy()
            .into_owned()
    };
    Ok(crate::types::ControlConfig {
        slot: cfg.slot,
        atr,
        front_kind: FrontKind::from_code(cfg.front_kind),
        backend_kind: BackendKind::from_code(cfg.backend_kind),
        apdu_idle_timeout: Duration::from_millis(cfg.apdu_idle_timeout_ms),
        retry_gap: Duration::from_millis(cfg.retry_gap_ms),
        max_retries: cfg.max_retries,
        card_reset_delay: Duration::from_millis(cfg.card_reset_delay_ms),
        vsim_mode_property,
    })
}

/// Fill a config struct with defaults. String pointers point to static storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_config_default(out: *mut ControlConfigC) -> i32 {
    guard(|| {
        if out.is_null() {
            return CONTROL_ERR_NULL;
        }
        let defaults = crate::types::ControlConfig::default();
        unsafe {
            *out = ControlConfigC {
                slot: defaults.slot,
                front_kind: defaults.front_kind.code(),
                backend_kind: defaults.backend_kind.code(),
                atr: DEFAULT_ATR.as_ptr(),
                atr_len: DEFAULT_ATR.len(),
                apdu_idle_timeout_ms: defaults.apdu_idle_timeout.as_millis() as u64,
                retry_gap_ms: defaults.retry_gap.as_millis() as u64,
                max_retries: defaults.max_retries,
                card_reset_delay_ms: defaults.card_reset_delay.as_millis() as u64,
                vsim_mode_property: VSIM_MODE_PROPERTY.as_ptr() as *const c_char,
            };
        }
        CONTROL_OK
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_create(
    config: *const ControlConfigC,
    out: *mut *mut Control,
) -> i32 {
    guard(|| {
        if out.is_null() {
            return CONTROL_ERR_NULL;
        }
        let config = match unsafe { read_config(config) } {
            Ok(v) => v,
            Err(e) => return e.code(),
        };
        unsafe { *out = Box::into_raw(Box::new(Control::new(config))) };
        CONTROL_OK
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_front(
    handle: *mut Control,
    callbacks: *const ControlFrontCallbacks,
) -> i32 {
    guard(|| {
        if handle.is_null() || callbacks.is_null() {
            return CONTROL_ERR_NULL;
        }
        let callbacks = unsafe { *callbacks };
        let front = CFront(callbacks);
        unsafe { &*handle }.set_front(Arc::new(front));
        CONTROL_OK
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_backend(
    handle: *mut Control,
    callbacks: *const ControlBackendCallbacks,
) -> i32 {
    guard(|| {
        if handle.is_null() || callbacks.is_null() {
            return CONTROL_ERR_NULL;
        }
        let callbacks = unsafe { *callbacks };
        let backend = CBackend(callbacks);
        unsafe { &*handle }.set_backend(Arc::new(backend));
        CONTROL_OK
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_host(
    handle: *mut Control,
    callbacks: *const ControlHostCallbacks,
) -> i32 {
    guard(|| {
        if handle.is_null() || callbacks.is_null() {
            return CONTROL_ERR_NULL;
        }
        let callbacks = unsafe { *callbacks };
        let host = CHost(callbacks);
        unsafe { &*handle }.set_host(Arc::new(host));
        CONTROL_OK
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_start(handle: *mut Control) -> i32 {
    guard(|| {
        if handle.is_null() {
            return CONTROL_ERR_NULL;
        }
        match unsafe { &*handle }.start() {
            Ok(()) => CONTROL_OK,
            Err(e) => e.code(),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_stop(handle: *mut Control) -> i32 {
    guard(|| {
        if handle.is_null() {
            return CONTROL_ERR_NULL;
        }
        match unsafe { &*handle }.stop() {
            Ok(()) => CONTROL_OK,
            Err(e) => e.code(),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_on_apdu_indication(
    handle: *mut Control,
    slot: i32,
    cmd: *const u8,
    cmd_len: usize,
) -> i32 {
    guard(|| {
        if handle.is_null() || (cmd.is_null() && cmd_len != 0) {
            return CONTROL_ERR_NULL;
        }
        let cmd = if cmd_len == 0 {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(cmd, cmd_len) }
        };
        match unsafe { &*handle }.on_apdu_indication(slot, cmd) {
            Ok(()) => CONTROL_OK,
            Err(e) => e.code(),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_on_link_reconnected(handle: *mut Control, slot: i32) -> i32 {
    guard(|| {
        if handle.is_null() {
            return CONTROL_ERR_NULL;
        }
        match unsafe { &*handle }.on_link_reconnected(slot) {
            Ok(()) => CONTROL_OK,
            Err(e) => e.code(),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_on_radio_state(
    handle: *mut Control,
    slot: i32,
    state: i32,
) -> i32 {
    guard(|| {
        if handle.is_null() {
            return CONTROL_ERR_NULL;
        }
        match unsafe { &*handle }.on_radio_state(slot, state) {
            Ok(()) => CONTROL_OK,
            Err(e) => e.code(),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_tick(handle: *mut Control) -> i32 {
    guard(|| {
        if handle.is_null() {
            return CONTROL_ERR_NULL;
        }
        match unsafe { &*handle }.tick() {
            Ok(()) => CONTROL_OK,
            Err(e) => e.code(),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_apply_policy(handle: *mut Control) -> i32 {
    guard(|| {
        if handle.is_null() {
            return CONTROL_ERR_NULL;
        }
        match unsafe { &*handle }.apply_policy() {
            Ok(()) => CONTROL_OK,
            Err(e) => e.code(),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_vsim_mode(handle: *mut Control, mode: i32) -> i32 {
    guard(|| {
        if handle.is_null() {
            return CONTROL_ERR_NULL;
        }
        match unsafe { &*handle }.set_vsim_mode(mode) {
            Ok(()) => CONTROL_OK,
            Err(e) => e.code(),
        }
    })
}

/// Write status JSON plus NUL. Returns the byte count needed (excluding NUL),
/// or `CONTROL_ERR_BUFFER_TOO_SMALL` when the buffer is too small.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_status_json(
    handle: *mut Control,
    out: *mut c_char,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    guard(|| {
        if handle.is_null() {
            return CONTROL_ERR_NULL;
        }
        let snapshot = match unsafe { &*handle }.status() {
            Ok(v) => v,
            Err(e) => return e.code(),
        };
        let json = snapshot.to_json();
        let required = json.len() + 1;
        if !out_len.is_null() {
            unsafe { *out_len = required };
        }
        if out.is_null() || cap < required {
            return CONTROL_ERR_BUFFER_TOO_SMALL;
        }
        unsafe {
            ptr::copy_nonoverlapping(json.as_ptr(), out as *mut u8, json.len());
            *out.add(json.len()) = 0;
        }
        CONTROL_OK
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_destroy(handle: *mut Control) -> i32 {
    guard(|| {
        if handle.is_null() {
            return CONTROL_ERR_NULL;
        }
        drop(unsafe { Box::from_raw(handle) });
        CONTROL_OK
    })
}
