mod secure_channel;

use futures::executor::block_on;
use rm_client_core::LocalUim;
use rm_qmi::{BusSocket, QmiClient, QrtrTransport};
use secure_channel::Session;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type Client = QmiClient<QrtrTransport<BusSocket>>;

const PID_PATH: &str = "/data/adb/modules/softsim/run/server.pid";
const LOG_PATH_C: &core::ffi::CStr = c"/data/adb/modules/softsim/run/server.log";
const DEFAULT_AID: &str = "A0000000871002FF86FFFF89FFFFFFFF";
const MAX_LINE: usize = 1024 * 1024;

static LOG_MUTEX: Mutex<()> = Mutex::new(());

struct Config {
    port: u16,
    slot: u8,
    aid: Vec<u8>,
    channel: u8,
    password: String,
}

impl Config {
    fn from_env() -> Self {
        Self {
            port: first_env(&["QMI_PORT", "LMI_SERVER_PORT", "ONEPLUS_SERVER_PORT"])
                .and_then(|v| v.parse().ok())
                .unwrap_or(9999),
            slot: parse_slot(
                &first_env(&["QMI_SLOT", "LMI_CARD_SLOT", "ONEPLUS_CARD_SLOT"])
                    .unwrap_or_else(|| "auto".to_string()),
            )
            .unwrap_or(0),
            aid: first_env(&["QMI_AID", "LMI_AID", "ONEPLUS_AID"])
                .and_then(|v| decode_hex(&v).ok())
                .unwrap_or_else(|| decode_hex(DEFAULT_AID).expect("default AID is valid hex")),
            channel: first_env(&["QMI_CHANNEL"])
                .and_then(|v| v.parse().ok())
                .unwrap_or(1),
            password: first_env(&["QMI_PASSWORD", "SOFTSIM_PASSWORD"]).unwrap_or_default(),
        }
    }
}

struct AppState {
    client: Mutex<Client>,
    slot: u8,
    channel: u8,
    password: String,
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut command = "run";
    let mut arg_start = 1;
    if args.len() > 1 && matches!(args[1].as_str(), "run" | "start" | "status" | "stop") {
        command = &args[1];
        arg_start = 2;
    }

    let mut config = Config::from_env();
    let mut i = arg_start;
    while i < args.len() {
        let arg = args[i].as_str();
        let next = |i: &mut usize| -> String {
            *i += 1;
            args.get(*i).cloned().unwrap_or_default()
        };
        match arg {
            "--port" => config.port = next(&mut i).parse().unwrap_or(config.port),
            "--slot" => config.slot = parse_slot(&next(&mut i)).unwrap_or(config.slot),
            "--aid" => {
                if let Ok(aid) = decode_hex(&next(&mut i)) {
                    config.aid = aid;
                }
            }
            "--channel" => config.channel = next(&mut i).parse().unwrap_or(config.channel),
            "--password" => config.password = next(&mut i),
            "--uri" | "--qmicli" | "--libpath" | "--timeout" => {
                let value = next(&mut i);
                eprintln!("[!] {arg} {value} ignored: Rust backend uses QRTR lookup directly");
            }
            "-h" | "--help" => {
                usage();
                return;
            }
            other => {
                eprintln!("unknown option: {other}");
                usage();
                std::process::exit(1);
            }
        }
        i += 1;
    }

    let result = match command {
        "start" => daemonize(config),
        "stop" => stop_daemon(),
        "status" => {
            match read_pid() {
                Some(pid) => println!("running pid={pid}"),
                None => println!("stopped"),
            }
            Ok(())
        }
        _ => run_server(config),
    };

    if let Err(err) = result {
        eprintln!("qmi-card-server: {err}");
        std::process::exit(1);
    }
}

fn usage() {
    eprintln!(
        "Usage: qmi-card-server [run|start|status|stop] [options]\n\
         \n\
         Options (env QMI_* > defaults):\n\
         \x20 --port N          TCP port (QMI_PORT, default 9999)\n\
         \x20 --slot N|auto     physical slot (QMI_SLOT, default: auto-detect)\n\
         \x20 --aid AID         USIM AID (QMI_AID, default {DEFAULT_AID})\n\
         \x20 --channel N       reuse channel N (default 1; 0=open new, QMI_CHANNEL)\n\
         \x20 --password P      require encrypted HELLO (QMI_PASSWORD/SOFTSIM_PASSWORD)\n\
         \n\
         Legacy --uri/--qmicli/--libpath/--timeout are accepted but ignored."
    );
}

fn run_server(config: Config) -> Result<(), Box<dyn Error>> {
    let transport = QrtrTransport::open_socket().map_err(|e| format!("open QRTR socket: {e}"))?;
    let mut client = QmiClient::new(transport);

    let slot = if config.slot == 0 {
        let state = block_on(client.state()).map_err(|e| format!("UIM state: {e}"))?;
        find_ready_slot(&state).unwrap_or_else(|| {
            log_line("[!] no ready USIM found; using slot=2 (override with --slot)");
            2
        })
    } else {
        config.slot
    };

    let channel = if config.channel > 0 {
        config.channel
    } else {
        match block_on(client.open_channel(slot, &config.aid)) {
            Ok(channel) if channel > 0 => channel,
            Ok(_) => {
                log_line("[!] open logical channel returned 0; falling back to channel=1");
                1
            }
            Err(err) => {
                log_line(&format!(
                    "[!] open logical channel failed ({err}); using channel=1"
                ));
                1
            }
        }
    };

    log_line(&format!(
        "[*] qmi-card-server slot={slot} channel={channel} port={}",
        config.port
    ));

    let state = Arc::new(AppState {
        client: Mutex::new(client),
        slot,
        channel,
        password: config.password,
    });

    let listener = bind_dual_stack(config.port)?;
    log_line(&format!(
        "[*] listening on [::]:{} (dual-stack)",
        config.port
    ));

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let state = Arc::clone(&state);
                thread::spawn(move || handle_client(stream, state));
            }
            Err(err) => log_line(&format!("[!] accept failed: {err}")),
        }
    }
    Ok(())
}

fn handle_client(mut stream: TcpStream, state: Arc<AppState>) {
    let peer = stream
        .peer_addr()
        .map(|addr| addr.to_string())
        .unwrap_or_else(|_| "?".to_string());
    log_line(&format!("[+] client {peer}"));

    let mut pending = Vec::new();
    let mut session = if state.password.is_empty() {
        None
    } else {
        Some(
            match authenticate(&mut stream, &mut pending, &state.password) {
                Some(session) => session,
                None => return,
            },
        )
    };

    let greeting = format!("OK {}", state.channel);
    if let Err(err) = send_frame(&mut stream, session.as_mut(), &greeting) {
        log_line(&format!("[!] greeting to {peer} failed: {err}"));
        return;
    }

    loop {
        let line = match read_line(&mut stream, &mut pending) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(err) => {
                log_line(&format!("[!] read from {peer} failed: {err}"));
                break;
            }
        };

        let plain = match session.as_mut() {
            Some(session) => match session.open(&line) {
                Ok(plain) => plain,
                Err(err) => {
                    log_line(&format!("[!] bad encrypted frame from {peer}: {err}"));
                    break;
                }
            },
            None => line,
        };

        if let Some(hex) = plain.strip_prefix("APDU ") {
            let reply = match decode_hex(hex.trim()) {
                Ok(apdu) => {
                    let mut client = state.client.lock().unwrap();
                    match block_on(client.transmit(state.slot, state.channel, &apdu)) {
                        Ok(response) => format!("RSP {}", upper_hex(&response)),
                        Err(err) => format!("ERR {}", flat_error(err.to_string())),
                    }
                }
                Err(err) => format!("ERR {}", flat_error(err)),
            };
            if let Err(err) = send_frame(&mut stream, session.as_mut(), &reply) {
                log_line(&format!("[!] reply to {peer} failed: {err}"));
                break;
            }
        } else if plain == "PING" {
            if let Err(err) = send_frame(&mut stream, session.as_mut(), "PONG") {
                log_line(&format!("[!] PONG to {peer} failed: {err}"));
                break;
            }
        } else if plain == "BYE" {
            break;
        }
    }
}

fn authenticate(stream: &mut TcpStream, pending: &mut Vec<u8>, password: &str) -> Option<Session> {
    let hello = read_line(stream, pending).ok().flatten()?;
    let fields: Vec<&str> = hello.split_whitespace().collect();
    if fields.len() != 3 || fields[0] != "HELLO" {
        log_line("[!] client did not send HELLO (encrypted mode)");
        return None;
    }

    let nonce_bytes = decode_hex(fields[1]).ok()?;
    let tag = decode_hex(fields[2]).ok()?;
    if nonce_bytes.len() != 16 || tag.len() != 32 {
        log_line("[!] malformed HELLO");
        return None;
    }

    let mut nonce = [0u8; 16];
    nonce.copy_from_slice(&nonce_bytes);
    let session = Session::new(password, &nonce);
    if !session.verify_hello_tag(&nonce, &tag) {
        log_line("[!] HELLO auth failed (wrong password)");
        return None;
    }
    log_line("[+] client authenticated");
    Some(session)
}

fn find_ready_slot(state: &BTreeMap<u8, rm_client_core::SlotState>) -> Option<u8> {
    state
        .iter()
        .find(|(_, slot)| slot.present && slot.ready)
        .map(|(slot, _)| *slot)
}

fn bind_dual_stack(port: u16) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
    socket.set_reuse_address(true)?;
    socket.set_only_v6(false)?;
    let address = SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), port);
    socket.bind(&address.into())?;
    socket.listen(8)?;
    Ok(socket.into())
}

fn send_frame(
    stream: &mut TcpStream,
    session: Option<&mut Session>,
    plain: &str,
) -> io::Result<()> {
    let wire = match session {
        Some(session) => session.seal(plain),
        None => plain.to_string(),
    };
    stream.write_all(wire.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()
}

fn read_line(stream: &mut TcpStream, pending: &mut Vec<u8>) -> io::Result<Option<String>> {
    loop {
        if let Some(position) = pending.iter().position(|&byte| byte == b'\n') {
            let mut bytes: Vec<u8> = pending.drain(..=position).collect();
            bytes.pop();
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
            return Ok(Some(String::from_utf8_lossy(&bytes).into_owned()));
        }
        if pending.len() > MAX_LINE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
        }
        let mut buffer = [0u8; 8192];
        match stream.read(&mut buffer)? {
            0 => return Ok(None),
            count => pending.extend_from_slice(&buffer[..count]),
        }
    }
}

fn decode_hex(value: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = value
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .collect();
    hex::decode(cleaned).map_err(|err| format!("invalid hex: {err}"))
}

fn upper_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02X}"));
    }
    out
}

fn flat_error(message: String) -> String {
    message
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .take(160)
        .collect()
}

fn log_line(line: &str) {
    let _guard = LOG_MUTEX.lock().unwrap();
    let mut stdout = io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn first_env(keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| env::var(key).ok().filter(|value| !value.is_empty()))
}

fn parse_slot(value: &str) -> Option<u8> {
    if value.eq_ignore_ascii_case("auto") || value.is_empty() {
        return Some(0);
    }
    value.parse().ok()
}

fn read_pid() -> Option<i32> {
    let text = fs::read_to_string(PID_PATH).ok()?;
    let pid: i32 = text.trim().parse().ok()?;
    if pid <= 0 || !Path::new(&format!("/proc/{pid}")).exists() {
        return None;
    }
    Some(pid)
}

fn daemonize(config: Config) -> Result<(), Box<dyn Error>> {
    if let Some(pid) = read_pid() {
        println!("server already running (pid={pid})");
        return Ok(());
    }

    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err(io::Error::last_os_error().into());
    }
    if pid == 0 {
        unsafe {
            libc::setsid();
            let input = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY);
            if input >= 0 {
                libc::dup2(input, libc::STDIN_FILENO);
                if input > 2 {
                    libc::close(input);
                }
            }
            let log = libc::open(
                LOG_PATH_C.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND,
                0o644,
            );
            if log >= 0 {
                libc::dup2(log, libc::STDOUT_FILENO);
                libc::dup2(log, libc::STDERR_FILENO);
                if log > 2 {
                    libc::close(log);
                }
            }
            for fd in 3..256 {
                libc::close(fd);
            }
        }
        if let Err(err) = run_server(config) {
            eprintln!("qmi-card-server: {err}");
        }
        std::process::exit(0);
    }

    if let Some(parent) = Path::new(PID_PATH).parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(PID_PATH, format!("{pid}\n"))?;
    println!("server started pid={pid}");
    Ok(())
}

fn stop_daemon() -> Result<(), Box<dyn Error>> {
    let Some(pid) = read_pid() else {
        let _ = fs::remove_file(PID_PATH);
        println!("server not running");
        return Ok(());
    };

    unsafe {
        if libc::kill(pid, libc::SIGTERM) != 0 {
            let err = io::Error::last_os_error();
            let _ = fs::remove_file(PID_PATH);
            return Err(err.into());
        }
    }
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(100));
        if unsafe { libc::kill(pid, 0) } != 0 {
            break;
        }
    }
    if unsafe { libc::kill(pid, 0) } == 0 {
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
    let _ = fs::remove_file(PID_PATH);
    println!("server stopped pid={pid}");
    Ok(())
}
