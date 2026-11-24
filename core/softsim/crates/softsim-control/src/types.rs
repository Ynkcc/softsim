use std::time::Duration;

pub const SLOT_0: i32 = 0;
pub const SLOT_1: i32 = 1;

pub const APDU_STATUS_OK: i32 = 0;

pub const EVENT_CONN_UNAVAILABLE: i32 = 0;
pub const EVENT_CONN_AVAILABLE: i32 = 1;
pub const EVENT_CARD_INSERTED: i32 = 2;
pub const EVENT_CARD_REMOVED: i32 = 3;
pub const EVENT_CARD_ERROR: i32 = 4;
pub const EVENT_CARD_RESET: i32 = 5;
pub const EVENT_CARD_WAKEUP: i32 = 6;

pub const DEFAULT_ATR: &[u8] = &[
    0x3B, 0x9F, 0x94, 0x80, 0x1F, 0xC7, 0x80, 0x31, 0xE0, 0x73, 0xFE, 0x21, 0x1B, 0x63, 0x62,
    0x13, 0x4E, 0x83, 0x00, 0x90, 0x00, 0xFA,
];

/// UIM Remote transport implemented by the platform front-end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrontKind {
    #[default]
    QtiAidl,
    QtiHidl,
    Mtk,
    Custom(i32),
}

impl FrontKind {
    pub fn code(self) -> i32 {
        match self {
            Self::QtiAidl => 0,
            Self::QtiHidl => 1,
            Self::Mtk => 2,
            Self::Custom(v) => v,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::QtiAidl => "qti_aidl",
            Self::QtiHidl => "qti_hidl",
            Self::Mtk => "mtk",
            Self::Custom(_) => "custom",
        }
    }

    pub fn from_code(code: i32) -> Self {
        match code {
            0 => Self::QtiAidl,
            1 => Self::QtiHidl,
            2 => Self::Mtk,
            v => Self::Custom(v),
        }
    }
}

/// Source of card responses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackendKind {
    #[default]
    SoftSim,
    Bridge,
    Esim,
    Custom(i32),
}

impl BackendKind {
    pub fn code(self) -> i32 {
        match self {
            Self::SoftSim => 0,
            Self::Bridge => 1,
            Self::Esim => 2,
            Self::Custom(v) => v,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SoftSim => "softsim",
            Self::Bridge => "bridge",
            Self::Esim => "esim",
            Self::Custom(_) => "custom",
        }
    }

    pub fn from_code(code: i32) -> Self {
        match code {
            0 => Self::SoftSim,
            1 => Self::Bridge,
            2 => Self::Esim,
            v => Self::Custom(v),
        }
    }
}

/// A UIM Remote event in Rust-native form (ATR owned, optional fields explicit).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardEvent {
    pub slot: i32,
    pub event: i32,
    pub atr: Vec<u8>,
    pub err_code: i32,
    pub transport: Option<i32>,
    pub usage: Option<i32>,
    pub apdu_timeout: Option<i32>,
    pub disable_all_polling: Option<i32>,
    pub poll_timer: Option<i32>,
}

impl CardEvent {
    pub fn new(slot: i32, event: i32) -> Self {
        Self {
            slot,
            event,
            atr: Vec::new(),
            err_code: 0,
            transport: None,
            usage: None,
            apdu_timeout: None,
            disable_all_polling: None,
            poll_timer: None,
        }
    }

    /// CARD_RESET with the standard UIM Remote transport/usage fields.
    pub fn card_reset(slot: i32, atr: &[u8]) -> Self {
        Self {
            atr: atr.to_vec(),
            transport: Some(2),
            usage: Some(1),
            ..Self::new(slot, EVENT_CARD_RESET)
        }
    }

    /// CONN_AVAILABLE with the standard transport/usage fields used by vendor ROMs.
    pub fn conn_available(slot: i32) -> Self {
        Self {
            transport: Some(2),
            usage: Some(1),
            ..Self::new(slot, EVENT_CONN_AVAILABLE)
        }
    }

    pub fn conn_unavailable(slot: i32) -> Self {
        Self::new(slot, EVENT_CONN_UNAVAILABLE)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlConfig {
    pub slot: i32,
    pub atr: Vec<u8>,
    pub front_kind: FrontKind,
    pub backend_kind: BackendKind,
    /// No APDU for this long while active triggers a CONN_UNAVAILABLE/CONN_AVAILABLE retry.
    pub apdu_idle_timeout: Duration,
    /// Delay between CONN_UNAVAILABLE and the retry CONN_AVAILABLE.
    pub retry_gap: Duration,
    /// Number of retries before the slot is marked failed.
    pub max_retries: u32,
    /// Delay before the proactive CARD_RESET after CONN_AVAILABLE.
    pub card_reset_delay: Duration,
    /// Property written by the Zygisk host hook to select the vSIM mark.
    pub vsim_mode_property: String,
}

impl Default for ControlConfig {
    fn default() -> Self {
        Self {
            slot: SLOT_0,
            atr: DEFAULT_ATR.to_vec(),
            front_kind: FrontKind::QtiAidl,
            backend_kind: BackendKind::SoftSim,
            apdu_idle_timeout: Duration::from_secs(10),
            retry_gap: Duration::from_secs(3),
            max_retries: 3,
            card_reset_delay: Duration::from_millis(500),
            vsim_mode_property: "persist.softsim.vsim.mode".to_string(),
        }
    }
}

/// Data policy applied through the privileged host API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPolicy {
    pub vsim_status: String,
    pub softsim_state: i32,
    pub primary_slot: i32,
    pub mobile_data: bool,
}

impl Default for DataPolicy {
    fn default() -> Self {
        Self {
            vsim_status: "0".to_string(),
            softsim_state: 5,
            primary_slot: SLOT_0,
            mobile_data: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardState {
    New,
    Connecting,
    Active,
    Recovering,
    Failed,
    Stopped,
}

impl CardState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Connecting => "connecting",
            Self::Active => "active",
            Self::Recovering => "recovering",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}
