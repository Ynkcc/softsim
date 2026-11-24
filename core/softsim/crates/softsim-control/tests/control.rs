use std::collections::VecDeque;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use softsim_control::abi::*;
use softsim_control::error::ControlError;
use softsim_control::host::RecordingHost;
use softsim_control::*;
use softsim_control::types::ControlConfig;

#[derive(Default)]
struct RecordingFront {
    kind: FrontKind,
    apdus: Mutex<Vec<(i32, i32, Vec<u8>)>>,
    events: Mutex<Vec<CardEvent>>,
    seen_indication: Mutex<bool>,
    radio_ready: Mutex<bool>,
}

impl RecordingFront {
    fn new(kind: FrontKind) -> Self {
        Self {
            kind,
            seen_indication: Mutex::new(true),
            radio_ready: Mutex::new(true),
            ..Self::default()
        }
    }
}

impl UimFront for RecordingFront {
    fn kind(&self) -> FrontKind {
        self.kind
    }

    fn send_apdu(&self, slot: i32, status: i32, rsp: &[u8]) -> Result<()> {
        self.apdus
            .lock()
            .unwrap()
            .push((slot, status, rsp.to_vec()));
        Ok(())
    }

    fn send_event(&self, event: &CardEvent) -> Result<()> {
        self.events.lock().unwrap().push(event.clone());
        Ok(())
    }

    fn has_seen_indication(&self) -> bool {
        *self.seen_indication.lock().unwrap()
    }

    fn radio_ready(&self) -> bool {
        *self.radio_ready.lock().unwrap()
    }
}

struct ScriptedBackend {
    kind: BackendKind,
    atr: Vec<u8>,
    responses: Mutex<VecDeque<Result<Vec<u8>>>>,
    reset_count: AtomicU64,
}

impl ScriptedBackend {
    fn new(kind: BackendKind, responses: Vec<Result<Vec<u8>>>) -> Self {
        Self {
            kind,
            atr: DEFAULT_ATR.to_vec(),
            responses: Mutex::new(responses.into()),
            reset_count: AtomicU64::new(0),
        }
    }
}

impl CardBackend for ScriptedBackend {
    fn kind(&self) -> BackendKind {
        self.kind
    }

    fn atr(&self) -> Vec<u8> {
        self.atr.clone()
    }

    fn reset(&self) -> Result<()> {
        self.reset_count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn transmit(&self, _cmd: &[u8]) -> Result<Vec<u8>> {
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(vec![0x90, 0x00]))
    }
}

fn fast_config() -> ControlConfig {
    ControlConfig {
        slot: 0,
        apdu_idle_timeout: Duration::from_millis(100),
        retry_gap: Duration::from_millis(50),
        card_reset_delay: Duration::from_millis(10),
        ..ControlConfig::default()
    }
}

#[test]
fn start_emits_conn_available_then_card_reset_after_delay() {
    let clock = Arc::new(FakeClock::new(1000));
    let control = Control::with_clock(fast_config(), clock.clone());
    let front = Arc::new(RecordingFront::new(FrontKind::QtiAidl));
    let backend = Arc::new(ScriptedBackend::new(BackendKind::SoftSim, vec![]));
    control.set_front(front.clone());
    control.set_backend(backend.clone());

    control.start().unwrap();
    assert_eq!(
        front.events.lock().unwrap().iter().map(|e| e.event).collect::<Vec<_>>(),
        vec![EVENT_CONN_AVAILABLE]
    );

    clock.advance(9);
    control.tick().unwrap();
    assert_eq!(front.events.lock().unwrap().len(), 1);

    clock.advance(1);
    control.tick().unwrap();
    let events = front.events.lock().unwrap();
    assert_eq!(events[1].event, EVENT_CARD_RESET);
    assert_eq!(events[1].atr, DEFAULT_ATR);
    assert_eq!(events[1].transport, Some(2));
    assert_eq!(events[1].usage, Some(1));
    assert_eq!(backend.reset_count.load(Ordering::SeqCst), 1);
}

#[test]
fn apdu_is_routed_to_backend_and_response_sent_via_front() {
    let control = Control::new(fast_config());
    let front = Arc::new(RecordingFront::new(FrontKind::QtiAidl));
    let backend = Arc::new(ScriptedBackend::new(
        BackendKind::Bridge,
        vec![Ok(vec![0x9F, 0x17, 0x90, 0x00])],
    ));
    control.set_front(front.clone());
    control.set_backend(backend);

    control.on_apdu_indication(0, &[0xA0, 0xA4, 0x00, 0x00]).unwrap();

    let apdus = front.apdus.lock().unwrap();
    assert_eq!(apdus.len(), 1);
    assert_eq!(apdus[0].0, 0);
    assert_eq!(apdus[0].1, APDU_STATUS_OK);
    assert_eq!(apdus[0].2, vec![0x9F, 0x17, 0x90, 0x00]);
    assert_eq!(control.status().unwrap().slots[0].apdu_count, 1);
}

#[test]
fn backend_failure_emits_card_error_and_marks_recovering() {
    let control = Control::new(fast_config());
    let front = Arc::new(RecordingFront::new(FrontKind::QtiAidl));
    let backend = Arc::new(ScriptedBackend::new(
        BackendKind::Bridge,
        vec![Err(ControlError::Callback(-1))],
    ));
    control.set_front(front.clone());
    control.set_backend(backend);

    assert!(control.on_apdu_indication(0, &[0x00, 0xA4]).is_err());

    let events = front.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event, EVENT_CARD_ERROR);
    assert_eq!(events[0].err_code, CONTROL_ERR_CALLBACK);
    assert_eq!(control.status().unwrap().slots[0].state, CardState::Recovering);
    assert_eq!(control.status().unwrap().slots[0].error_count, 1);
}

#[test]
fn link_reconnect_repushes_card_events() {
    let clock = Arc::new(FakeClock::new(1000));
    let control = Control::with_clock(fast_config(), clock.clone());
    let front = Arc::new(RecordingFront::new(FrontKind::QtiHidl));
    let backend = Arc::new(ScriptedBackend::new(BackendKind::Bridge, vec![]));
    control.set_front(front.clone());
    control.set_backend(backend.clone());

    control.start().unwrap();
    clock.advance(10);
    control.tick().unwrap();
    front.events.lock().unwrap().clear();

    control.on_link_reconnected(0).unwrap();
    control.tick().unwrap();

    let events = front.events.lock().unwrap();
    assert_eq!(events.iter().map(|e| e.event).collect::<Vec<_>>(), vec![
        EVENT_CONN_AVAILABLE,
        EVENT_CARD_RESET,
    ]);
    assert_eq!(backend.reset_count.load(Ordering::SeqCst), 2);
    assert_eq!(control.status().unwrap().slots[0].retries, 0);
}

#[test]
fn radio_recovery_emits_conn_available_only() {
    let control = Control::new(fast_config());
    let front = Arc::new(RecordingFront::new(FrontKind::QtiAidl));
    control.set_front(front.clone());

    control.on_radio_state(0, 0).unwrap();
    assert!(!control.status().unwrap().slots[0].radio_ready);
    assert!(front.events.lock().unwrap().is_empty());

    control.on_radio_state(0, 1).unwrap();
    let events = front.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event, EVENT_CONN_AVAILABLE);
    assert!(control.status().unwrap().slots[0].radio_ready);
}

#[test]
fn idle_timeout_retries_then_marks_failed_after_max_retries() {
    let clock = Arc::new(FakeClock::new(1000));
    let config = ControlConfig {
        max_retries: 2,
        ..fast_config()
    };
    let control = Control::with_clock(config, clock.clone());
    let front = Arc::new(RecordingFront::new(FrontKind::QtiAidl));
    control.set_front(front.clone());

    control.start().unwrap();
    clock.advance(10);
    control.tick().unwrap();
    front.events.lock().unwrap().clear();

    // First idle cycle: UNAVAILABLE then retry.
    clock.advance(100);
    control.tick().unwrap();
    assert_eq!(front.events.lock().unwrap()[0].event, EVENT_CONN_UNAVAILABLE);
    clock.advance(50);
    control.tick().unwrap();
    assert_eq!(control.status().unwrap().slots[0].retries, 1);

    // Second idle cycle exhausts the retry budget.
    clock.advance(100);
    control.tick().unwrap();
    clock.advance(50);
    control.tick().unwrap();

    let snapshot = control.status().unwrap();
    assert_eq!(snapshot.slots[0].state, CardState::Failed);
    assert_eq!(snapshot.slots[0].retries, 2);
    let last = front.events.lock().unwrap().pop().unwrap();
    assert_eq!(last.event, EVENT_CARD_ERROR);
    assert_eq!(last.err_code, CONTROL_ERR_RETRY_EXHAUSTED);
}

#[test]
fn policy_is_applied_only_through_host_api() {
    let control = Control::new(fast_config());
    let host = Arc::new(RecordingHost::default());
    control.set_host(host.clone());
    control.set_policy(DataPolicy {
        primary_slot: 1,
        ..DataPolicy::default()
    });

    control.apply_policy().unwrap();

    let properties = host.properties.lock().unwrap();
    assert!(properties.contains(&("gsm.vsim.status".to_string(), "0".to_string())));
    let processes = host.processes.lock().unwrap();
    assert!(processes.iter().any(|p| p.contains("softsim_state 5")));
    assert!(processes.iter().any(|p| p.contains("primary_slot 1")));
    assert!(processes.iter().any(|p| p.contains("mobile_data 1")));

    control.set_vsim_mode(-1).unwrap();
    assert!(host.properties.lock().unwrap().contains(&(
        "persist.softsim.vsim.mode".to_string(),
        "-1".to_string()
    )));
}

#[test]
fn status_json_reflects_live_state() {
    let control = Control::new(fast_config());
    control.set_front(Arc::new(RecordingFront::new(FrontKind::QtiAidl)));
    control.set_backend(Arc::new(ScriptedBackend::new(BackendKind::SoftSim, vec![])));
    control.set_host(Arc::new(RecordingHost::default()));
    control.start().unwrap();

    let json = control.status().unwrap().to_json();
    assert!(json.contains("\"front\":\"qti_aidl\""));
    assert!(json.contains("\"backend\":\"softsim\""));
    assert!(json.contains("\"running\":true"));
    assert!(json.contains("\"state\":\"connecting\""));
    assert!(json.contains("\"policy\":{"));
}

static C_EVENTS: Mutex<Vec<i32>> = Mutex::new(Vec::new());
static C_RESPONSES: Mutex<VecDeque<Vec<u8>>> = Mutex::new(VecDeque::new());

unsafe extern "C" fn c_send_event(_ctx: *mut c_void, event: *const ControlEventC) -> i32 {
    unsafe { C_EVENTS.lock().unwrap().push((*event).event) };
    0
}

unsafe extern "C" fn c_send_apdu(
    _ctx: *mut c_void,
    _slot: i32,
    _status: i32,
    _rsp: *const u8,
    _len: usize,
) -> i32 {
    0
}

unsafe extern "C" fn c_transmit(
    _ctx: *mut c_void,
    _cmd: *const u8,
    _cmd_len: usize,
    out: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    let response = C_RESPONSES.lock().unwrap().pop_front().unwrap_or_default();
    let len = response.len().min(cap);
    unsafe {
        std::ptr::copy_nonoverlapping(response.as_ptr(), out, len);
        *out_len = len;
    }
    0
}

#[test]
fn c_abi_lifecycle_and_status_json() {
    C_EVENTS.lock().unwrap().clear();
    C_RESPONSES.lock().unwrap().push_back(vec![0x90, 0x00]);

    let mut cfg = ControlConfigC {
        slot: 0,
        front_kind: 0,
        backend_kind: 0,
        atr: std::ptr::null(),
        atr_len: 0,
        apdu_idle_timeout_ms: 10_000,
        retry_gap_ms: 3_000,
        max_retries: 3,
        card_reset_delay_ms: 0,
        vsim_mode_property: std::ptr::null(),
    };
    assert_eq!(unsafe { control_config_default(&mut cfg) }, CONTROL_OK);
    cfg.card_reset_delay_ms = 0;

    let mut raw: *mut Control = std::ptr::null_mut();
    assert_eq!(unsafe { control_create(&cfg, &mut raw) }, CONTROL_OK);
    assert!(!raw.is_null());

    let front = ControlFrontCallbacks {
        ctx: std::ptr::null_mut(),
        kind: 0,
        send_apdu: Some(c_send_apdu),
        send_event: Some(c_send_event),
        has_seen_indication: None,
        radio_ready: None,
    };
    let backend = ControlBackendCallbacks {
        ctx: std::ptr::null_mut(),
        kind: 1,
        atr: None,
        reset: None,
        transmit: Some(c_transmit),
    };
    assert_eq!(unsafe { control_set_front(raw, &front) }, CONTROL_OK);
    assert_eq!(unsafe { control_set_backend(raw, &backend) }, CONTROL_OK);

    assert_eq!(unsafe { control_start(raw) }, CONTROL_OK);
    assert_eq!(unsafe { control_tick(raw) }, CONTROL_OK);
    let cmd = [0xA0, 0xA4];
    assert_eq!(
        unsafe { control_on_apdu_indication(raw, 0, cmd.as_ptr(), cmd.len()) },
        CONTROL_OK
    );

    let events = C_EVENTS.lock().unwrap().clone();
    assert_eq!(events, vec![EVENT_CONN_AVAILABLE, EVENT_CARD_RESET]);

    let mut len = 0_usize;
    let rc = unsafe { control_status_json(raw, std::ptr::null_mut(), 0, &mut len) };
    assert_eq!(rc, CONTROL_ERR_BUFFER_TOO_SMALL);
    assert!(len > 0);

    let mut buffer = vec![0_u8; len];
    assert_eq!(
        unsafe { control_status_json(raw, buffer.as_mut_ptr() as *mut c_char, len, &mut len) },
        CONTROL_OK
    );
    let text = String::from_utf8(buffer[..len - 1].to_vec()).unwrap();
    assert!(text.contains("\"backend\":\"bridge\""));

    assert_eq!(unsafe { control_destroy(raw) }, CONTROL_OK);
}
