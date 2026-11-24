pub mod apdu;
pub mod error;
pub mod milenage;
pub mod runtime_profile;
pub mod simrs_backend;
pub mod simulator;
pub mod uim_remote;

pub use error::ApduError;
pub use milenage::{MilenageAuthenticator, MilenageConfig};
pub use runtime_profile::{EfPatch, RuntimeProfile};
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

/// Creates an empty runtime eSIM profile for `softsim_session_create_with_profile`.
///
/// # Safety
/// `out` must be writable. Destroy with `softsim_profile_destroy`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_create(out: *mut *mut RuntimeProfile) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        unsafe { *out = Box::into_raw(Box::new(RuntimeProfile::new())) };
        SOFTSIM_OK
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Frees a runtime profile created by `softsim_profile_create`.
///
/// # Safety
/// `profile` must be null or a pointer returned by `softsim_profile_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_destroy(profile: *mut RuntimeProfile) {
    if !profile.is_null() {
        unsafe { drop(Box::from_raw(profile)) };
    }
}

unsafe fn profile_bytes<'a>(data: *const u8, len: usize) -> Result<&'a [u8], c_int> {
    if data.is_null() && len != 0 {
        return Err(SOFTSIM_ERR_NULL);
    }
    if len > isize::MAX as usize {
        return Err(SOFTSIM_ERR_BAD_LEN);
    }
    if len == 0 {
        Ok(&[])
    } else {
        Ok(unsafe { std::slice::from_raw_parts(data, len) })
    }
}

/// Sets the 16-byte Milenage K (also used as GSM Ki).
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_set_key(
    profile: *mut RuntimeProfile,
    data: *const u8,
    len: usize,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if profile.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let bytes = match unsafe { profile_bytes(data, len) } {
            Ok(bytes) => bytes,
            Err(code) => return code,
        };
        if unsafe { &mut *profile }.set_key(bytes) {
            SOFTSIM_OK
        } else {
            SOFTSIM_ERR_BAD_LEN
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Sets the 16-byte Milenage OPc.
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_set_opc(
    profile: *mut RuntimeProfile,
    data: *const u8,
    len: usize,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if profile.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let bytes = match unsafe { profile_bytes(data, len) } {
            Ok(bytes) => bytes,
            Err(code) => return code,
        };
        if unsafe { &mut *profile }.set_opc(bytes) {
            SOFTSIM_OK
        } else {
            SOFTSIM_ERR_BAD_LEN
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Sets the raw EF_IMSI bytes (TS 31.102 BCD, up to 9 bytes).
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_set_imsi(
    profile: *mut RuntimeProfile,
    data: *const u8,
    len: usize,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if profile.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let bytes = match unsafe { profile_bytes(data, len) } {
            Ok(bytes) => bytes,
            Err(code) => return code,
        };
        if unsafe { &mut *profile }.set_imsi(bytes) {
            SOFTSIM_OK
        } else {
            SOFTSIM_ERR_BAD_LEN
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Sets the raw EF.ICCID bytes (nibble-swapped BCD, up to 10 bytes).
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_set_iccid(
    profile: *mut RuntimeProfile,
    data: *const u8,
    len: usize,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if profile.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let bytes = match unsafe { profile_bytes(data, len) } {
            Ok(bytes) => bytes,
            Err(code) => return code,
        };
        if unsafe { &mut *profile }.set_iccid(bytes) {
            SOFTSIM_OK
        } else {
            SOFTSIM_ERR_BAD_LEN
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Sets a custom ATR (max 33 bytes).
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_set_atr(
    profile: *mut RuntimeProfile,
    data: *const u8,
    len: usize,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if profile.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let bytes = match unsafe { profile_bytes(data, len) } {
            Ok(bytes) => bytes,
            Err(code) => return code,
        };
        if unsafe { &mut *profile }.set_atr(bytes) {
            SOFTSIM_OK
        } else {
            SOFTSIM_ERR_BAD_LEN
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Adds a transparent EF content override by FID.
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_add_ef(
    profile: *mut RuntimeProfile,
    fid: u16,
    data: *const u8,
    len: usize,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if profile.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let bytes = match unsafe { profile_bytes(data, len) } {
            Ok(bytes) => bytes,
            Err(code) => return code,
        };
        if unsafe { &mut *profile }.add_ef(fid, bytes) {
            SOFTSIM_OK
        } else {
            SOFTSIM_ERR_BAD_LEN
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Adds one record override for a linear-fixed/cyclic EF (record numbering starts at 1).
///
/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_add_record(
    profile: *mut RuntimeProfile,
    fid: u16,
    record: u8,
    data: *const u8,
    len: usize,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if profile.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let bytes = match unsafe { profile_bytes(data, len) } {
            Ok(bytes) => bytes,
            Err(code) => return code,
        };
        if unsafe { &mut *profile }.add_record(fid, record, bytes) {
            SOFTSIM_OK
        } else {
            SOFTSIM_ERR_BAD_LEN
        }
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Number of EF patches that did not fit the golden template.
///
/// # Safety
/// `profile` must be null or a live pointer from `softsim_profile_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_skipped_count(profile: *const RuntimeProfile) -> usize {
    if profile.is_null() {
        return 0;
    }
    unsafe { &*profile }.skipped.len()
}

/// Returns the `index`-th skipped FID, or 0 when out of range.
///
/// # Safety
/// `profile` must be null or a live pointer from `softsim_profile_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_profile_skipped(
    profile: *const RuntimeProfile,
    index: usize,
) -> u16 {
    if profile.is_null() {
        return 0;
    }
    unsafe { &*profile }
        .skipped
        .get(index)
        .copied()
        .unwrap_or(0)
}

/// Creates a session from a runtime eSIM profile. The profile stays owned by
/// the caller and may be destroyed after this call.
///
/// # Safety
/// `profile` must be a live pointer from `softsim_profile_create`; `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_session_create_with_profile(
    profile: *mut RuntimeProfile,
    out: *mut *mut SoftSimSession,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if profile.is_null() || out.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let sim = SoftSim::with_runtime_profile(unsafe { &mut *profile });
        let skipped = unsafe { &*profile }.skipped.len();
        if skipped > 0 {
            eprintln!("softsim: {skipped} profile EF patches skipped (not in template)");
        }
        let session = Box::new(SoftSimSession {
            sim: Mutex::new(sim),
            transport: Mutex::new(None),
        });
        unsafe { *out = Box::into_raw(session) };
        SOFTSIM_OK
    }))
    .unwrap_or(SOFTSIM_ERR_PANIC)
}

/// Creates a session directly from a `ProfileManifest` JSON document produced
/// by `esim-cli manifest`.
///
/// # Safety
/// `json` must point to `len` readable bytes; `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn softsim_session_create_with_esim_manifest(
    json: *const u8,
    len: usize,
    out: *mut *mut SoftSimSession,
) -> c_int {
    catch_unwind(AssertUnwindSafe(|| {
        if json.is_null() || out.is_null() {
            return SOFTSIM_ERR_NULL;
        }
        let bytes = match unsafe { profile_bytes(json, len) } {
            Ok(bytes) => bytes,
            Err(code) => return code,
        };
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => return SOFTSIM_ERR_BAD_LEN,
        };
        let manifest = match softsim_esim::parse_manifest_json(text) {
            Ok(manifest) => manifest,
            Err(_) => return SOFTSIM_ERR_INTERNAL,
        };
        let sim = match SoftSim::with_esim_manifest(&manifest) {
            Ok(sim) => sim,
            Err(_) => return SOFTSIM_ERR_INTERNAL,
        };
        let session = Box::new(SoftSimSession {
            sim: Mutex::new(sim),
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
