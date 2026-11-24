//! TCP backend: forwards APDUs to the physical-card server, optionally over
//! the authenticated `secure_channel` framing.

use std::env;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use rand::RngCore;

use crate::common::{to_hex, ApduTransport};
use crate::secure_channel::Session;

const DEFAULT_SERVER: &str = "192.168.0.104:9999";

struct NetState {
    stream: Option<TcpStream>,
    session: Option<Session>,
    channel: i32,
}

fn server_address() -> String {
    env::var("BRIDGE_SERVER").unwrap_or_else(|_| DEFAULT_SERVER.to_string())
}

fn bridge_password() -> String {
    env::var("BRIDGE_PASSWORD").unwrap_or_default()
}

fn split_address(address: &str) -> (String, u16) {
    // Split on the last colon so `[::1]:9999` and hostnames both work.
    match address.rfind(':') {
        Some(colon) => {
            let mut host = address[..colon].to_string();
            if host.len() >= 2 && host.starts_with('[') && host.ends_with(']') {
                host = host[1..host.len() - 1].to_string();
            }
            let port = address[colon + 1..].parse().unwrap_or(9999);
            (host, port)
        }
        None => (address.to_string(), 9999),
    }
}

fn close_channel(state: &mut NetState) {
    if let Some(stream) = state.stream.take() {
        let _ = stream.shutdown(Shutdown::Both);
    }
    state.session = None;
    state.channel = 2;
}

fn send_line(state: &mut NetState, plain: &str) -> Result<(), String> {
    let stream = state.stream.as_mut().ok_or("socket is closed")?;
    let wire = match &mut state.session {
        Some(session) => hex::encode(session.seal(plain.as_bytes())),
        None => plain.to_string(),
    };
    stream
        .write_all(format!("{wire}\n").as_bytes())
        .map_err(|err| format!("send failed: {err}"))
}

fn read_line(state: &mut NetState) -> Result<String, String> {
    let stream = state.stream.as_mut().ok_or("socket is closed")?;
    let mut line = Vec::new();
    let mut buf = [0_u8; 256];
    loop {
        let n = stream
            .read(&mut buf)
            .map_err(|err| format!("recv failed: {err}"))?;
        if n == 0 {
            break;
        }
        line.extend_from_slice(&buf[..n]);
        if let Some(pos) = line.iter().position(|byte| *byte == b'\n') {
            line.truncate(pos);
            break;
        }
    }
    let wire = String::from_utf8_lossy(&line).into_owned();
    match &mut state.session {
        None => Ok(wire),
        Some(session) => {
            let cipher = hex::decode(wire.trim()).map_err(|err| format!("bad frame: {err}"))?;
            let plain = session.open(&cipher).ok_or("encrypted frame auth failed")?;
            Ok(String::from_utf8_lossy(&plain).into_owned())
        }
    }
}

fn open_channel(state: &mut NetState) -> Result<i32, String> {
    let address = server_address();
    let (host, port) = split_address(&address);
    let mut addresses = format!("{host}:{port}")
        .to_socket_addrs()
        .map_err(|err| format!("resolve {host} failed: {err}"))?;
    let address = addresses.next().ok_or("no resolved address")?;
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
        .map_err(|err| format!("connect {address} failed: {err}"))?;
    state.stream = Some(stream);
    state.session = None;

    let password = bridge_password();
    if !password.is_empty() {
        let mut nonce = [0_u8; 16];
        rand::thread_rng().fill_bytes(&mut nonce);
        let session = Session::new(&password, &nonce);
        let hello = format!(
            "HELLO {} {}\n",
            hex::encode(nonce),
            hex::encode(session.hello_tag(&nonce))
        );
        state.session = Some(session);
        send_line_raw(state, &hello)?;
        eprintln!("[bridge] authenticated handshake sent");
    }

    let greeting = read_line(state)?;
    eprintln!("[bridge] server greeting: {greeting}");
    let channel = greeting
        .strip_prefix("OK ")
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or(2);
    state.channel = if channel > 0 { channel } else { 2 };
    Ok(state.channel)
}

// The HELLO line is always plaintext: the session exists but the server has
// not acknowledged it yet, so send it without the seal() framing.
fn send_line_raw(state: &mut NetState, line: &str) -> Result<(), String> {
    let stream = state.stream.as_mut().ok_or("socket is closed")?;
    stream
        .write_all(line.as_bytes())
        .map_err(|err| format!("send HELLO failed: {err}"))
}

fn reconnect(state: &mut NetState, attempts: usize) -> Result<i32, String> {
    let mut last_error = String::new();
    for i in 0..attempts {
        if i > 0 {
            thread::sleep(Duration::from_millis(400 * i as u64));
        }
        close_channel(state);
        match open_channel(state) {
            Ok(channel) => return Ok(channel),
            Err(err) => last_error = err,
        }
    }
    Err(if last_error.is_empty() {
        "reconnect failed".to_string()
    } else {
        last_error
    })
}

fn parse_rsp(answer: &str) -> Option<Vec<u8>> {
    let hex_value = answer.strip_prefix("RSP ")?;
    hex::decode(hex_value.trim()).ok()
}

pub struct NetTransport {
    state: Mutex<NetState>,
    reconnected: AtomicBool,
}

impl NetTransport {
    /// Connect eagerly, mirroring `g_channel = openNetworkChannel()` in the
    /// C++ client. A failed first attempt is retried on the first APDU.
    pub fn new() -> Self {
        let mut state = NetState {
            stream: None,
            session: None,
            channel: 2,
        };
        match open_channel(&mut state) {
            Ok(channel) => eprintln!("[bridge] using {} channel={channel}", server_address()),
            Err(err) => eprintln!("[bridge] initial connect failed: {err}"),
        }
        Self {
            state: Mutex::new(state),
            reconnected: AtomicBool::new(false),
        }
    }
}

impl ApduTransport for NetTransport {
    fn name(&self) -> &'static str {
        "network"
    }

    fn take_reconnected(&self) -> bool {
        self.reconnected.swap(false, Ordering::SeqCst)
    }

    fn transmit(&self, command: &[u8]) -> Result<Vec<u8>, String> {
        if command.is_empty() {
            return Err("empty APDU".to_string());
        }
        let mut state = self.state.lock().map_err(|err| err.to_string())?;

        for attempt in 0..2 {
            if state.stream.is_none() {
                let channel = reconnect(&mut state, 3)?;
                eprintln!("[bridge] reconnected channel={channel}");
                self.reconnected.store(true, Ordering::SeqCst);
            }

            let mut apdu = command.to_vec();
            apdu[0] = (apdu[0] & 0xFC) | (state.channel as u8 & 0x03);
            let line = format!("APDU {}", to_hex(&apdu));
            let answer = if send_line(&mut state, &line).is_ok() {
                read_line(&mut state).unwrap_or_default()
            } else {
                String::new()
            };

            if let Some(response) = parse_rsp(&answer) {
                return Ok(response);
            }

            eprintln!("[bridge] APDU failed (attempt {}): {answer}", attempt + 1);
            close_channel(&mut state);
        }
        Err("APDU failed after reconnect".to_string())
    }
}
