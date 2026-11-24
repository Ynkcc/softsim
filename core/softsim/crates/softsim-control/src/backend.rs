use crate::error::Result;
use crate::types::{BackendKind, CardEvent};

/// L2 card backend: the source of APDU responses (softsim-core, physical-card
/// bridge, or future eUICC). Implemented in Rust or adapted from the C ABI.
pub trait CardBackend: Send + Sync {
    fn kind(&self) -> BackendKind;

    /// Return the ATR advertised to the platform on CARD_RESET.
    fn atr(&self) -> Vec<u8>;

    /// Reset the card state.
    fn reset(&self) -> Result<()>;

    /// Transmit one command APDU and return the response APDU.
    fn transmit(&self, cmd: &[u8]) -> Result<Vec<u8>>;

    /// Notification that the link to a remote card was re-established.
    fn on_link_reconnected(&self) {}
}

/// Backend that always rejects APDUs; used until a real backend is registered.
pub struct NullBackend;

impl CardBackend for NullBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Custom(-1)
    }

    fn atr(&self) -> Vec<u8> {
        Vec::new()
    }

    fn reset(&self) -> Result<()> {
        Err(crate::error::ControlError::NoBackend)
    }

    fn transmit(&self, _cmd: &[u8]) -> Result<Vec<u8>> {
        Err(crate::error::ControlError::NoBackend)
    }
}

/// Adapter that resolves a backend event to the ATR carried by a CARD_RESET event.
pub fn atr_from_event(event: &CardEvent) -> Option<&[u8]> {
    if event.event == crate::types::EVENT_CARD_RESET && !event.atr.is_empty() {
        Some(&event.atr)
    } else {
        None
    }
}
