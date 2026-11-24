use crate::error::Result;
use crate::types::{CardEvent, FrontKind};

/// L2 UIM Remote front-end: adapts AIDL / HIDL / MTK to the L3 control loop.
/// Front-ends never talk to a card backend directly.
pub trait UimFront: Send + Sync {
    fn kind(&self) -> FrontKind;

    /// Send an APDU response back to the modem.
    fn send_apdu(&self, slot: i32, status: i32, rsp: &[u8]) -> Result<()>;

    /// Send a UIM Remote event (CONN_AVAILABLE, CARD_RESET, ...).
    fn send_event(&self, event: &CardEvent) -> Result<()>;

    /// Whether the platform has reported at least one APDU indication.
    fn has_seen_indication(&self) -> bool {
        true
    }

    /// Whether the radio is currently up (used to defer CONN_AVAILABLE).
    fn radio_ready(&self) -> bool {
        true
    }
}

/// Front-end that records everything and emits nothing.
pub struct NullFront;

impl UimFront for NullFront {
    fn kind(&self) -> FrontKind {
        FrontKind::Custom(-1)
    }

    fn send_apdu(&self, _slot: i32, _status: i32, _rsp: &[u8]) -> Result<()> {
        Ok(())
    }

    fn send_event(&self, _event: &CardEvent) -> Result<()> {
        Ok(())
    }
}
