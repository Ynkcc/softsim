use crate::host::PolicyStatus;
use crate::types::CardState;

pub const CONTROL_VERSION: &str = "0.1.0";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotStatus {
    pub slot: i32,
    pub state: CardState,
    pub front: &'static str,
    pub backend: &'static str,
    pub atr: Vec<u8>,
    pub apdu_count: u64,
    pub error_count: u64,
    pub retries: u32,
    pub idle_ms: u64,
    pub radio_ready: bool,
    pub reconnect_pending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusSnapshot {
    pub version: &'static str,
    pub running: bool,
    pub slots: Vec<SlotStatus>,
    pub policy: Option<PolicyStatus>,
    pub control_config: ControlStatusConfig,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlStatusConfig {
    pub slot: i32,
    pub apdu_idle_timeout_ms: u64,
    pub retry_gap_ms: u64,
    pub max_retries: u32,
    pub vsim_mode_property: String,
    pub vsim_mode: Option<i32>,
}

fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < '\u{20}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn obj(fields: &[String]) -> String {
    format!("{{{}}}", fields.join(","))
}

fn arr(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

fn kv(key: &str, value: String) -> String {
    format!("{}:{}", quote(key), value)
}

fn str_field(key: &str, value: &str) -> String {
    kv(key, quote(value))
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02X}"));
    }
    out
}

impl StatusSnapshot {
    /// Deterministic JSON without a serde dependency (keeps the crate std-only).
    pub fn to_json(&self) -> String {
        let slots: Vec<String> = self
            .slots
            .iter()
            .map(|s| {
                obj(&[
                    kv("slot", s.slot.to_string()),
                    str_field("state", s.state.as_str()),
                    str_field("front", s.front),
                    str_field("backend", s.backend),
                    str_field("atr", &hex(&s.atr)),
                    kv("apdu_count", s.apdu_count.to_string()),
                    kv("error_count", s.error_count.to_string()),
                    kv("retries", s.retries.to_string()),
                    kv("idle_ms", s.idle_ms.to_string()),
                    kv("radio_ready", s.radio_ready.to_string()),
                    kv("reconnect_pending", s.reconnect_pending.to_string()),
                ])
            })
            .collect();

        let mut fields = vec![
            str_field("version", self.version),
            kv("running", self.running.to_string()),
            kv("slots", arr(&slots)),
        ];

        if let Some(policy) = &self.policy {
            fields.push(kv(
                "policy",
                obj(&[
                    str_field("vsim_status", &policy.vsim_status),
                    str_field("softsim_state", &policy.softsim_state),
                    str_field("mobile_data", &policy.mobile_data),
                ]),
            ));
        } else {
            fields.push(kv("policy", "null".to_string()));
        }

        let cfg = &self.control_config;
        let mut cfg_fields = vec![
            kv("slot", cfg.slot.to_string()),
            kv("apdu_idle_timeout_ms", cfg.apdu_idle_timeout_ms.to_string()),
            kv("retry_gap_ms", cfg.retry_gap_ms.to_string()),
            kv("max_retries", cfg.max_retries.to_string()),
            str_field("vsim_mode_property", &cfg.vsim_mode_property),
        ];
        cfg_fields.push(match cfg.vsim_mode {
            Some(v) => kv("vsim_mode", v.to_string()),
            None => kv("vsim_mode", "null".to_string()),
        });
        fields.push(kv("control_config", obj(&cfg_fields)));

        obj(&fields)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_valid_shape() {
        let snapshot = StatusSnapshot {
            version: CONTROL_VERSION,
            running: true,
            slots: vec![SlotStatus {
                slot: 0,
                state: CardState::Active,
                front: "qti_aidl",
                backend: "softsim",
                atr: vec![0x3b, 0x9f],
                apdu_count: 7,
                error_count: 1,
                retries: 0,
                idle_ms: 42,
                radio_ready: true,
                reconnect_pending: false,
            }],
            policy: Some(PolicyStatus {
                vsim_status: "0".into(),
                softsim_state: "5".into(),
                mobile_data: "1".into(),
            }),
            control_config: ControlStatusConfig {
                slot: 0,
                apdu_idle_timeout_ms: 10_000,
                retry_gap_ms: 3_000,
                max_retries: 3,
                vsim_mode_property: "persist.softsim.vsim.mode".into(),
                vsim_mode: Some(0),
            },
        };
        let json = snapshot.to_json();
        assert!(json.contains("\"state\":\"active\""));
        assert!(json.contains("\"atr\":\"3B9F\""));
        assert!(json.contains("\"vsim_status\":\"0\""));
        assert!(json.contains("\"version\":\"0.1.0\""));
        assert_eq!(json.matches('{').count(), json.matches('}').count());
    }
}
