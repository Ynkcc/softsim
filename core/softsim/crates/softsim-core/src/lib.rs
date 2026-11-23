pub mod apdu;
pub mod error;
pub mod milenage;
pub mod simrs_backend;
pub mod simulator;
pub mod uim_remote;

pub use error::ApduError;
pub use milenage::{MilenageAuthenticator, MilenageConfig};
pub use simulator::{AuthError, Authenticator, RejectAuthenticator, SelectedFile, SoftSim};
pub use uim_remote::{
    APDU_STATUS_OK, ApduResponseCallback, EVENT_CARD_ERROR, EVENT_CARD_INSERTED,
    EVENT_CARD_REMOVED, EVENT_CARD_RESET, EVENT_CARD_WAKEUP, EVENT_CONN_AVAILABLE,
    EVENT_CONN_UNAVAILABLE, EventCallback, SLOT_0, SLOT_1, UimRemoteCallbacks, UimRemoteEvent,
};

use std::os::raw::{c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;

pub const SOFTSIM_OK: c_int = 0;
pub const SOFTSIM_ERR_NULL: c_int = -1;
pub const SOFTSIM_ERR_BAD_LEN: c_int = -2;
pub const SOFTSIM_ERR_BUFFER_TOO_SMALL: c_int = -3;
pub const SOFTSIM_ERR_INTERNAL: c_int = -4;
pub const SOFTSIM_ERR_PANIC: c_int = -5;

pub type AuthCallback = unsafe extern "C" fn(
    ctx: *mut c_void,
    rand: *const u8,
    rand_len: usize,
    autn: *const u8,
    autn_len: usize,
    csim: u8,
    out: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> c_int;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct SoftSimAuthCallbacks {
    pub ctx: *mut c_void,
    pub authenticate: Option<AuthCallback>,
}

// SAFETY: the embedder must supply a thread-safe callback; the type is Send/Sync
// only so the authenticator can be shared behind the session mutex.
unsafe impl Send for SoftSimAuthCallbacks {}
unsafe impl Sync for SoftSimAuthCallbacks {}

struct CAuthenticator {
    callbacks: SoftSimAuthCallbacks,
}

impl Authenticator for CAuthenticator {
    fn authenticate(&self, rand: &[u8], autn: &[u8], csim: bool) -> Result<Vec<u8>, AuthError> {
        let callback = self
            .callbacks
            .authenticate
            .ok_or(AuthError::NotConfigured)?;
        let mut out = vec![0_u8; 64];
        let mut out_len = 0_usize;
        let rc = unsafe {
            callback(
                self.callbacks.ctx,
                rand.as_ptr(),
                rand.len(),
                autn.as_ptr(),
                autn.len(),
                u8::from(csim),
                out.as_mut_ptr(),
                out.len(),
                &mut out_len,
            )
        };
        if rc != SOFTSIM_OK {
            return Err(AuthError::CallbackFailed(rc));
        }
        if out_len > out.len() {
            return Err(AuthError::InvalidResponse);
        }
        out.truncate(out_len);
        Ok(out)
    }
}

pub struct SoftSimSession {
    sim: Mutex<SoftSim>,
    transport: Mutex<Option<UimRemoteCallbacks>>,
}

/// Creates a session with the default rejecting authenticator.
///
/// # Safety
/// `out` must be a valid, writable pointer to a `*mut SoftSimSession`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_session_create(out: *mut *mut SoftSimSession) -> c_int {
    unsafe { softsim_session_create_with_callbacks(std::ptr::null(), out) }
}

/// Creates a session with an optional C authentication callback.
///
/// # Safety
/// `out` must be writable. If `callbacks` is non-null it must point to a valid
/// `SoftSimAuthCallbacks`, and its callback must be safe to call concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_session_create_with_callbacks(
    callbacks: *const SoftSimAuthCallbacks,
    out: *mut *mut SoftSimSession,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let authenticator: Box<dyn Authenticator> = if callbacks.is_null() {
            Box::new(RejectAuthenticator)
        } else {
            let callbacks = unsafe { *callbacks };
            if callbacks.authenticate.is_none() {
                Box::new(RejectAuthenticator)
            } else {
                Box::new(CAuthenticator { callbacks })
            }
        };
        let session = Box::new(SoftSimSession {
            sim: Mutex::new(SoftSim::new(authenticator)),
            transport: Mutex::new(None),
        });
        unsafe { *out = Box::into_raw(session) };
        SOFTSIM_OK
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Creates a session using the built-in Milenage AKA implementation.
///
/// # Safety
/// `k`, `opc`, `sqn` must point to 16, 16 and 6 readable bytes respectively;
/// `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_session_create_with_milenage(
    k: *const u8,
    opc: *const u8,
    sqn: *const u8,
    out: *mut *mut SoftSimSession,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if k.is_null() || opc.is_null() || sqn.is_null() || out.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let mut key = [0u8; 16];
        let mut operator_cipher = [0u8; 16];
        let mut sequence = [0u8; 6];
        unsafe {
            std::ptr::copy_nonoverlapping(k, key.as_mut_ptr(), 16);
            std::ptr::copy_nonoverlapping(opc, operator_cipher.as_mut_ptr(), 16);
            std::ptr::copy_nonoverlapping(sqn, sequence.as_mut_ptr(), 6);
        }
        let _ = sequence; // simrs derives SQN internally; kept for ABI compatibility.
        // RedTea Card.reset() ATR, used by the full simrs card stack.
        const ATR: &[u8] = &[
            0x3B, 0x97, 0x97, 0x80, 0x1F, 0xC7, 0x80, 0x31, 0xA0, 0x73, 0xBE, 0x21, 0x13, 0xB6,
        ];
        let session = Box::new(SoftSimSession {
            sim: Mutex::new(SoftSim::with_simrs(key, key, operator_cipher, ATR)),
            transport: Mutex::new(None),
        });
        unsafe { *out = Box::into_raw(session) };
        SOFTSIM_OK
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Creates a Milenage session with an explicit ATR.
///
/// Lets a host select a card profile (for example a physical carrier's ATR)
/// without rebuilding the native library. `atr` may be null, in which case the
/// built-in RedTea ATR is used.
///
/// # Safety
/// `k`, `opc`, `sqn` must point to 16, 16 and 6 readable bytes respectively;
/// `atr` must point to `atr_len` readable bytes when non-null; `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_session_create_with_atr(
    k: *const u8,
    opc: *const u8,
    sqn: *const u8,
    atr: *const u8,
    atr_len: c_int,
    out: *mut *mut SoftSimSession,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if k.is_null() || opc.is_null() || sqn.is_null() || out.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let mut key = [0u8; 16];
        let mut operator_cipher = [0u8; 16];
        let mut sequence = [0u8; 6];
        unsafe {
            std::ptr::copy_nonoverlapping(k, key.as_mut_ptr(), 16);
            std::ptr::copy_nonoverlapping(opc, operator_cipher.as_mut_ptr(), 16);
            std::ptr::copy_nonoverlapping(sqn, sequence.as_mut_ptr(), 6);
        }
        let _ = sequence;
        const DEFAULT_ATR: &[u8] = &[
            0x3B, 0x97, 0x97, 0x80, 0x1F, 0xC7, 0x80, 0x31, 0xA0, 0x73, 0xBE, 0x21, 0x13, 0xB6,
        ];
        let atr_slice = if atr.is_null() || atr_len <= 0 {
            DEFAULT_ATR
        } else {
            unsafe { std::slice::from_raw_parts(atr, atr_len as usize) }
        };
        let session = Box::new(SoftSimSession {
            sim: Mutex::new(SoftSim::with_simrs(key, key, operator_cipher, atr_slice)),
            transport: Mutex::new(None),
        });
        unsafe { *out = Box::into_raw(session) };
        SOFTSIM_OK
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Transmits one command APDU and writes the response into `out`.
///
/// # Safety
/// `session` must come from `softsim_session_create`. `cmd` must be readable for
/// `cmd_len` bytes, `out_len` must be writable, and `out` must be writable for at
/// least `out_cap` bytes unless it is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_apdu_transmit(
    session: *mut SoftSimSession,
    cmd: *const u8,
    cmd_len: usize,
    out: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if session.is_null() || out_len.is_null() || (cmd.is_null() && cmd_len != 0) {
            return SOFTSIM_ERR_NULL;
        }
        if cmd_len > isize::MAX as usize {
            return SOFTSIM_ERR_BAD_LEN;
        }
        let command: &[u8] = if cmd_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(cmd, cmd_len) }
        };
        let session = unsafe { &*session };
        let mut guard = match session.sim.lock() {
            Ok(guard) => guard,
            Err(_) => return SOFTSIM_ERR_INTERNAL,
        };
        let response = guard.transmit(command);

        if out.is_null() {
            unsafe { *out_len = response.len() };
            return SOFTSIM_OK;
        }
        if out_cap < response.len() {
            unsafe { *out_len = response.len() };
            return SOFTSIM_ERR_BUFFER_TOO_SMALL;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(response.as_ptr(), out, response.len());
            *out_len = response.len();
        }
        SOFTSIM_OK
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Installs the UIM Remote transport callbacks on a session.
///
/// # Safety
/// `callbacks` must be null or point to a valid `UimRemoteCallbacks`. Supplied
/// callbacks must be safe to invoke from the calling thread and must not keep
/// pointers to short-lived data after returning.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_uim_remote_set_transport(
    session: *mut SoftSimSession,
    callbacks: *const UimRemoteCallbacks,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if session.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let session = unsafe { &*session };
        let value = if callbacks.is_null() {
            None
        } else {
            Some(unsafe { *callbacks })
        };
        match session.transport.lock() {
            Ok(mut guard) => {
                *guard = value;
                SOFTSIM_OK
            }
            Err(_) => SOFTSIM_ERR_INTERNAL,
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Handles one UIM Remote APDU indication and forwards the response.
///
/// # Safety
/// `session` must be a valid session. `cmd` must be readable for `cmd_len` bytes
/// when `cmd_len` is non-zero, and a transport with `send_apdu` must be installed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_uim_remote_on_apdu_indication(
    session: *mut SoftSimSession,
    slot: c_int,
    cmd: *const u8,
    cmd_len: usize,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if session.is_null() || (cmd.is_null() && cmd_len != 0) {
            return SOFTSIM_ERR_NULL;
        }
        if cmd_len > isize::MAX as usize {
            return SOFTSIM_ERR_BAD_LEN;
        }
        let command: &[u8] = if cmd_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(cmd, cmd_len) }
        };
        let session = unsafe { &*session };
        let response = {
            let mut guard = match session.sim.lock() {
                Ok(guard) => guard,
                Err(_) => return SOFTSIM_ERR_INTERNAL,
            };
            guard.transmit(command)
        };
        let transport = match session.transport.lock() {
            Ok(guard) => *guard,
            Err(_) => return SOFTSIM_ERR_INTERNAL,
        };
        let callbacks = match transport {
            Some(callbacks) => callbacks,
            None => return SOFTSIM_ERR_INTERNAL,
        };
        let send = match callbacks.send_apdu {
            Some(send) => send,
            None => return SOFTSIM_ERR_INTERNAL,
        };
        unsafe {
            send(
                callbacks.ctx,
                slot,
                APDU_STATUS_OK,
                response.as_ptr(),
                response.len(),
            )
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Resets the simulated card state (selected file, channels, pending GET RESPONSE).
///
/// # Safety
/// `session` must be a valid session returned by one of the create functions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_session_reset(session: *mut SoftSimSession) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if session.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let session = unsafe { &*session };
        match session.sim.lock() {
            Ok(mut sim) => {
                sim.reset();
                SOFTSIM_OK
            }
            Err(_) => SOFTSIM_ERR_INTERNAL,
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Sends one UIM Remote event through the installed transport.
///
/// # Safety
/// `session` must be a valid session, `event` must point to a valid
/// `UimRemoteEvent`, and a transport with `send_event` must be installed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_uim_remote_send_event(
    session: *mut SoftSimSession,
    event: *const UimRemoteEvent,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if session.is_null() || event.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let event = unsafe { *event };
        let session = unsafe { &*session };
        let transport = match session.transport.lock() {
            Ok(guard) => *guard,
            Err(_) => return SOFTSIM_ERR_INTERNAL,
        };
        let callbacks = match transport {
            Some(callbacks) => callbacks,
            None => return SOFTSIM_ERR_INTERNAL,
        };
        let send = match callbacks.send_event {
            Some(send) => send,
            None => return SOFTSIM_ERR_INTERNAL,
        };
        unsafe { send(callbacks.ctx, &event) }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Destroys a session previously returned by the create functions.
///
/// # Safety
/// `session` must be a valid session pointer that has not already been destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_session_destroy(session: *mut SoftSimSession) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if session.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        drop(unsafe { Box::from_raw(session) });
        SOFTSIM_OK
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}
