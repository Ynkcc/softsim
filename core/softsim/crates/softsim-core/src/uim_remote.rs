use std::os::raw::{c_int, c_void};

pub const SLOT_0: c_int = 0;
pub const SLOT_1: c_int = 1;

pub const APDU_STATUS_OK: c_int = 0;

pub const EVENT_CONN_UNAVAILABLE: c_int = 0;
pub const EVENT_CONN_AVAILABLE: c_int = 1;
pub const EVENT_CARD_INSERTED: c_int = 2;
pub const EVENT_CARD_REMOVED: c_int = 3;
pub const EVENT_CARD_ERROR: c_int = 4;
pub const EVENT_CARD_RESET: c_int = 5;
pub const EVENT_CARD_WAKEUP: c_int = 6;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct UimRemoteEvent {
    pub slot: c_int,
    pub event: c_int,
    pub data: *const u8,
    pub data_len: usize,
    pub err_code: c_int,
    pub transport: c_int,
    pub has_transport: u8,
    pub usage: c_int,
    pub has_usage: u8,
    pub apdu_timeout: c_int,
    pub has_apdu_timeout: u8,
    pub disable_all_polling: c_int,
    pub has_disable_all_polling: u8,
    pub poll_timer: c_int,
    pub has_poll_timer: u8,
}

pub type ApduResponseCallback = unsafe extern "C" fn(
    ctx: *mut c_void,
    slot: c_int,
    status: c_int,
    data: *const u8,
    data_len: usize,
) -> c_int;

pub type EventCallback =
    unsafe extern "C" fn(ctx: *mut c_void, event: *const UimRemoteEvent) -> c_int;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct UimRemoteCallbacks {
    pub ctx: *mut c_void,
    pub send_apdu: Option<ApduResponseCallback>,
    pub send_event: Option<EventCallback>,
}

// SAFETY: the embedder must provide thread-safe callbacks; these impls exist so
// the callback table can live behind the session mutex.
unsafe impl Send for UimRemoteCallbacks {}
unsafe impl Sync for UimRemoteCallbacks {}
