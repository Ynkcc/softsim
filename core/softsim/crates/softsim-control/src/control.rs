use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::backend::CardBackend;
use crate::error::{ControlError, Result};
use crate::front::UimFront;
use crate::host::{apply_policy, policy_status, HostApi};
use crate::status::{ControlStatusConfig, SlotStatus, StatusSnapshot, CONTROL_VERSION};
use crate::types::{CardEvent, CardState, ControlConfig, DataPolicy};

/// Monotonic-enough millisecond clock, injectable for deterministic tests.
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }
}

#[derive(Default)]
pub struct FakeClock {
    now_ms: Mutex<u64>,
}

impl FakeClock {
    pub fn new(now_ms: u64) -> Self {
        Self {
            now_ms: Mutex::new(now_ms),
        }
    }

    pub fn advance(&self, millis: u64) {
        let mut guard = self.now_ms.lock().expect("fake clock lock poisoned");
        *guard = guard.saturating_add(millis);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> u64 {
        *self.now_ms.lock().expect("fake clock lock poisoned")
    }
}

#[derive(Clone, Debug)]
struct SlotState {
    state: CardState,
    retries: u32,
    last_apdu_ms: u64,
    last_event_ms: u64,
    retry_start_ms: u64,
    pending_reset_at: Option<u64>,
    reconnect_pending: bool,
    radio_ready: bool,
    awaiting_radio: bool,
    atr: Vec<u8>,
    apdu_count: u64,
    error_count: u64,
}

impl SlotState {
    fn new(slot: i32, atr: Vec<u8>, now_ms: u64) -> Self {
        Self {
            state: if slot < 0 {
                CardState::Stopped
            } else {
                CardState::New
            },
            retries: 0,
            last_apdu_ms: now_ms,
            last_event_ms: now_ms,
            retry_start_ms: now_ms,
            pending_reset_at: None,
            reconnect_pending: false,
            radio_ready: true,
            awaiting_radio: false,
            atr,
            apdu_count: 0,
            error_count: 0,
        }
    }
}

struct ControlInner {
    slots: BTreeMap<i32, SlotState>,
    front: Option<Arc<dyn UimFront>>,
    backend: Option<Arc<dyn CardBackend>>,
    host: Option<Arc<dyn HostApi>>,
    policy: DataPolicy,
    running: bool,
}

/// L3 orchestrator: owns the card lifecycle and routes APDUs between the
/// platform front-end and the pluggable card backend. All privileged work is
/// delegated to the registered host API.
pub struct Control {
    config: ControlConfig,
    clock: Arc<dyn Clock>,
    inner: Mutex<ControlInner>,
}

impl Control {
    pub fn new(config: ControlConfig) -> Self {
        Self::with_clock(config, Arc::new(SystemClock))
    }

    pub fn with_clock(config: ControlConfig, clock: Arc<dyn Clock>) -> Self {
        let now = clock.now_ms();
        let slot = config.slot;
        let atr = config.atr.clone();
        Self {
            config,
            clock,
            inner: Mutex::new(ControlInner {
                slots: BTreeMap::from([(slot, SlotState::new(slot, atr, now))]),
                front: None,
                backend: None,
                host: None,
                policy: DataPolicy::default(),
                running: false,
            }),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, ControlInner>> {
        self.inner
            .lock()
            .map_err(|_| ControlError::Internal("control lock poisoned"))
    }

    pub fn set_front(&self, front: Arc<dyn UimFront>) {
        if let Ok(mut inner) = self.lock() {
            inner.front = Some(front);
        }
    }

    pub fn set_backend(&self, backend: Arc<dyn CardBackend>) {
        if let Ok(mut inner) = self.lock() {
            inner.backend = Some(backend);
        }
    }

    pub fn set_host(&self, host: Arc<dyn HostApi>) {
        if let Ok(mut inner) = self.lock() {
            inner.host = Some(host);
        }
    }

    pub fn set_policy(&self, policy: DataPolicy) {
        if let Ok(mut inner) = self.lock() {
            inner.policy = policy;
        }
    }

    fn front(&self) -> Result<Arc<dyn UimFront>> {
        self.lock()?
            .front
            .clone()
            .ok_or(ControlError::NoFront)
    }

    fn backend(&self) -> Result<Arc<dyn CardBackend>> {
        self.lock()?
            .backend
            .clone()
            .ok_or(ControlError::NoBackend)
    }

    fn host(&self) -> Result<Arc<dyn HostApi>> {
        self.lock()?.host.clone().ok_or(ControlError::NoHost)
    }

    fn slot_state(&self, slot: i32) -> Result<SlotState> {
        self.lock()?
            .slots
            .get(&slot)
            .cloned()
            .ok_or(ControlError::BadArgument("unknown slot"))
    }

    fn update_slot(&self, slot: i32, update: impl FnOnce(&mut SlotState)) -> Result<()> {
        let mut inner = self.lock()?;
        let state = inner
            .slots
            .get_mut(&slot)
            .ok_or(ControlError::BadArgument("unknown slot"))?;
        update(state);
        Ok(())
    }

    fn send_event(&self, event: &CardEvent) -> Result<()> {
        let front = self.front()?;
        let result = front.send_event(event);
        if let Ok(mut inner) = self.lock() {
            if let Some(slot) = inner.slots.get_mut(&event.slot) {
                slot.last_event_ms = self.clock.now_ms();
            }
        }
        result
    }

    fn emit_conn_available(&self, slot: i32) -> Result<()> {
        self.send_event(&CardEvent::conn_available(slot))
    }

    fn emit_conn_unavailable(&self, slot: i32) -> Result<()> {
        self.send_event(&CardEvent::conn_unavailable(slot))
    }

    fn emit_card_reset(&self, slot: i32, atr: &[u8]) -> Result<()> {
        if let Ok(backend) = self.backend() {
            if backend.reset().is_err() {
                let _ = self.update_slot(slot, |s| s.error_count += 1);
            }
        }
        self.send_event(&CardEvent::card_reset(slot, atr))
    }

    /// Start the slot: emit CONN_AVAILABLE now and schedule CARD_RESET after
    /// the configured delay (vendor ROMs need the gap before the ATR event).
    pub fn start(&self) -> Result<()> {
        let slot = self.config.slot;
        let _ = self.front()?;
        let now = self.clock.now_ms();
        self.update_slot(slot, |s| {
            s.state = CardState::Connecting;
            s.last_apdu_ms = now;
            s.last_event_ms = now;
            s.pending_reset_at = Some(now + self.config.card_reset_delay.as_millis() as u64);
        })?;
        self.lock()?.running = true;
        self.emit_conn_available(slot)
    }

    pub fn stop(&self) -> Result<()> {
        let slot = self.config.slot;
        self.update_slot(slot, |s| {
            s.state = CardState::Stopped;
            s.pending_reset_at = None;
            s.reconnect_pending = false;
        })?;
        self.lock()?.running = false;
        Ok(())
    }

    /// Route one APDU indication from the front-end to the backend and send
    /// the response back through the front-end.
    pub fn on_apdu_indication(&self, slot: i32, cmd: &[u8]) -> Result<()> {
        let state = self.slot_state(slot)?;
        if state.state == CardState::Stopped {
            return Err(ControlError::State("slot stopped"));
        }
        self.update_slot(slot, |s| {
            s.last_apdu_ms = self.clock.now_ms();
            s.apdu_count += 1;
            if s.state != CardState::Failed {
                s.state = CardState::Active;
                s.retry_start_ms = s.last_apdu_ms;
            }
        })?;

        let backend = self.backend()?;
        let front = self.front()?;
        match backend.transmit(cmd) {
            Ok(rsp) => front.send_apdu(slot, crate::types::APDU_STATUS_OK, &rsp),
            Err(err) => {
                let code = err.code();
                self.update_slot(slot, |s| {
                    s.error_count += 1;
                    s.state = CardState::Recovering;
                    s.retry_start_ms = self.clock.now_ms();
                })?;
                let _ = self.send_event(&CardEvent {
                    err_code: code,
                    ..CardEvent::new(slot, crate::types::EVENT_CARD_ERROR)
                });
                Err(err)
            }
        }
    }

    /// A remote-card link (re)connected: re-push the virtual card on next tick.
    pub fn on_link_reconnected(&self, slot: i32) -> Result<()> {
        self.update_slot(slot, |s| {
            s.reconnect_pending = true;
            s.retries = 0;
        })
    }

    /// Track radio state; when the radio comes back after being down, emit
    /// CONN_AVAILABLE (mirrors the vendor-side retry in bridge_net.cpp).
    pub fn on_radio_state(&self, slot: i32, radio_state: i32) -> Result<()> {
        let was_waiting = self.slot_state(slot)?.awaiting_radio;
        if radio_state == 0 {
            return self.update_slot(slot, |s| {
                s.awaiting_radio = true;
                s.radio_ready = false;
            });
        }
        self.update_slot(slot, |s| {
            s.radio_ready = true;
            s.awaiting_radio = false;
        })?;
        if was_waiting {
            self.emit_conn_available(slot)
        } else {
            Ok(())
        }
    }

    /// Periodic maintenance: delayed CARD_RESET, reconnect re-push, and
    /// idle/retry recovery. Intended to be called about once per second.
    pub fn tick(&self) -> Result<()> {
        let now = self.clock.now_ms();
        let slot = self.config.slot;
        let state = self.slot_state(slot)?;
        if state.state == CardState::Stopped {
            return Ok(());
        }
        // Ensure at least a front-end exists before emitting any events.
        let _ = self.front()?;

        if state.reconnect_pending {
            self.emit_conn_available(slot)?;
            self.emit_card_reset(slot, &state.atr)?;
            self.update_slot(slot, |s| {
                s.reconnect_pending = false;
                s.retries = 0;
                s.state = CardState::Active;
                s.last_apdu_ms = now;
                s.retry_start_ms = now;
                s.pending_reset_at = None;
            })?;
            return Ok(());
        }

        if let Some(due) = state.pending_reset_at {
            if now >= due {
                self.emit_card_reset(slot, &state.atr)?;
                self.update_slot(slot, |s| {
                    s.pending_reset_at = None;
                    s.state = CardState::Active;
                    s.last_apdu_ms = now;
                    s.retry_start_ms = now;
                })?;
                return Ok(());
            }
        }

        let idle = now.saturating_sub(state.last_apdu_ms);
        let idle_timeout = self.config.apdu_idle_timeout.as_millis() as u64;
        let retry_gap = self.config.retry_gap.as_millis() as u64;

        match state.state {
            CardState::Active | CardState::Connecting if idle >= idle_timeout => {
                self.emit_conn_unavailable(slot)?;
                self.update_slot(slot, |s| {
                    s.state = CardState::Recovering;
                    s.retry_start_ms = now;
                })
            }
            CardState::Recovering if now.saturating_sub(state.retry_start_ms) >= retry_gap => {
                if state.retries >= self.config.max_retries {
                    self.update_slot(slot, |s| s.state = CardState::Failed)?;
                    self.send_event(&CardEvent {
                        err_code: CONTROL_ERR_RETRY_EXHAUSTED,
                        ..CardEvent::new(slot, crate::types::EVENT_CARD_ERROR)
                    })
                } else {
                    self.emit_conn_available(slot)?;
                    self.emit_card_reset(slot, &state.atr)?;
                    self.update_slot(slot, |s| {
                        s.retries += 1;
                        s.state = CardState::Active;
                        s.last_apdu_ms = now;
                        s.retry_start_ms = now;
                    })
                }
            }
            _ => Ok(()),
        }
    }

    /// Apply the data policy through the host API (never runs root commands here).
    pub fn apply_policy(&self) -> Result<()> {
        let host = self.host()?;
        let policy = self.lock()?.policy.clone();
        apply_policy(host.as_ref(), &policy)
    }

    pub fn set_vsim_mode(&self, mode: i32) -> Result<()> {
        let host = self.host()?;
        let property = self.config.vsim_mode_property.clone();
        host.set_property(&property, &mode.to_string())
    }

    pub fn status(&self) -> Result<StatusSnapshot> {
        let inner = self.lock()?;
        let now = self.clock.now_ms();
        let slots = inner
            .slots
            .iter()
            .map(|(slot, s)| SlotStatus {
                slot: *slot,
                state: s.state,
                front: inner
                    .front
                    .as_ref()
                    .map(|f| f.kind().as_str())
                    .unwrap_or(self.config.front_kind.as_str()),
                backend: inner
                    .backend
                    .as_ref()
                    .map(|b| b.kind().as_str())
                    .unwrap_or(self.config.backend_kind.as_str()),
                atr: s.atr.clone(),
                apdu_count: s.apdu_count,
                error_count: s.error_count,
                retries: s.retries,
                idle_ms: now.saturating_sub(s.last_apdu_ms),
                radio_ready: s.radio_ready,
                reconnect_pending: s.reconnect_pending,
            })
            .collect();

        let policy = match inner.host.as_ref() {
            Some(host) => Some(policy_status(host.as_ref()).unwrap_or_default()),
            None => None,
        };
        let vsim_mode = match inner.host.as_ref() {
            Some(host) => host
                .get_property(&self.config.vsim_mode_property)
                .ok()
                .and_then(|v| v.trim().parse().ok()),
            None => None,
        };

        Ok(StatusSnapshot {
            version: CONTROL_VERSION,
            running: inner.running,
            slots,
            policy,
            control_config: ControlStatusConfig {
                slot: self.config.slot,
                apdu_idle_timeout_ms: self.config.apdu_idle_timeout.as_millis() as u64,
                retry_gap_ms: self.config.retry_gap.as_millis() as u64,
                max_retries: self.config.max_retries,
                vsim_mode_property: self.config.vsim_mode_property.clone(),
                vsim_mode,
            },
        })
    }
}

pub const CONTROL_ERR_RETRY_EXHAUSTED: i32 = -100;
