//! L3 control plane for SoftSIM.
//!
//! Owns card sessions, routes APDUs between a UIM Remote front-end and a card
//! backend, drives the card lifecycle (CONN_AVAILABLE / CARD_RESET / retry /
//! reconnect), and applies data policy exclusively through the host API.
//!
//! This crate has no Android or platform dependency. C++ front-ends, backends
//! and hosts integrate through the C ABI in [`abi`] and `interfaces/control.h`.

pub mod abi;
pub mod backend;
pub mod control;
pub mod error;
pub mod front;
pub mod host;
pub mod status;
pub mod types;

pub use backend::{atr_from_event, CardBackend, NullBackend};
pub use control::{Clock, Control, FakeClock, SystemClock, CONTROL_ERR_RETRY_EXHAUSTED};
pub use error::{
    ControlError, Result, CONTROL_ERR_BAD_ARG, CONTROL_ERR_BUFFER_TOO_SMALL, CONTROL_ERR_CALLBACK,
    CONTROL_ERR_INTERNAL, CONTROL_ERR_NO_BACKEND, CONTROL_ERR_NO_FRONT, CONTROL_ERR_NO_HOST,
    CONTROL_ERR_NULL, CONTROL_ERR_PANIC, CONTROL_ERR_STATE, CONTROL_OK,
};
pub use front::{NullFront, UimFront};
pub use host::{apply_policy, policy_status, HostApi, PolicyStatus, RecordingHost};
pub use status::{SlotStatus, StatusSnapshot, CONTROL_VERSION};
pub use types::{
    BackendKind, CardEvent, CardState, ControlConfig, DataPolicy, FrontKind, APDU_STATUS_OK,
    DEFAULT_ATR, EVENT_CARD_ERROR, EVENT_CARD_INSERTED, EVENT_CARD_REMOVED, EVENT_CARD_RESET,
    EVENT_CARD_WAKEUP, EVENT_CONN_AVAILABLE, EVENT_CONN_UNAVAILABLE, SLOT_0, SLOT_1,
};
