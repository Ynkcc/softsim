//! Device-side backend that talks to the physical card through `qmicli`.

use std::process::Command;

use crate::common::{to_hex, ApduTransport};

const QMICLI: &str = "/data/local/tmp/libqmi-android/bin/qmicli";
const LD_LIBRARY_PATH: &str = "/data/local/tmp/libqmi-android/lib";
const PHYS_SLOT: i32 = 2;
const USIM_AID: &str = "A0000000871002FF86FFFF89FFFFFFFF";

fn run_qmicli(args: &[String]) -> Result<String, String> {
    let output = Command::new(QMICLI)
        .env("LD_LIBRARY_PATH", LD_LIBRARY_PATH)
        .args(args)
        .output()
        .map_err(|err| format!("failed to run {QMICLI}: {err}"))?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn completed_value(text: &str) -> Option<&str> {
    let pos = text.find("completed:")?;
    Some(text[pos + "completed:".len()..].trim())
}

fn open_logical_channel() -> i32 {
    let arg = format!("--uim-open-logical-channel={PHYS_SLOT},{USIM_AID}");
    let args = vec!["-d".to_string(), "qrtr://0".to_string(), arg];
    match run_qmicli(&args) {
        Ok(out) => {
            eprintln!("[bridge] open channel: {out}");
            completed_value(&out)
                .and_then(|value| value.split_whitespace().next())
                .and_then(|value| value.parse::<i32>().ok())
                .filter(|channel| *channel > 0)
                .unwrap_or(1)
        }
        Err(err) => {
            eprintln!("[bridge] open channel failed: {err}");
            1
        }
    }
}

pub struct QmiTransport {
    channel: i32,
}

impl QmiTransport {
    pub fn new() -> Self {
        let channel = open_logical_channel();
        eprintln!("[bridge] using physical slot={PHYS_SLOT} channel={channel}");
        Self { channel }
    }
}

impl ApduTransport for QmiTransport {
    fn name(&self) -> &'static str {
        "qmicli"
    }

    fn transmit(&self, command: &[u8]) -> Result<Vec<u8>, String> {
        if command.is_empty() {
            return Err("empty APDU".to_string());
        }
        let mut apdu = command.to_vec();
        apdu[0] = (apdu[0] & 0xFC) | (self.channel as u8 & 0x03);

        let arg = format!(
            "--uim-send-apdu={PHYS_SLOT},{},{}",
            self.channel,
            to_hex(&apdu)
        );
        let args = vec!["-d".to_string(), "qrtr://0".to_string(), arg];
        let out = run_qmicli(&args)?;
        let Some(value) = completed_value(&out) else {
            return Err(format!("APDU failed: {out}"));
        };

        let mut response = Vec::new();
        let bytes = value.as_bytes();
        let mut i = 0;
        while i + 1 < bytes.len() {
            while i < bytes.len() && matches!(bytes[i], b' ' | b':' | b'\t' | b'\n' | b'\r') {
                i += 1;
            }
            if i + 1 >= bytes.len() {
                break;
            }
            let hi = (bytes[i] as char).to_digit(16);
            let lo = (bytes[i + 1] as char).to_digit(16);
            match (hi, lo) {
                (Some(hi), Some(lo)) => response.push((hi as u8) << 4 | lo as u8),
                _ => break,
            }
            i += 2;
        }
        Ok(response)
    }
}
