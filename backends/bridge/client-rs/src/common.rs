//! Shared AIDL session logic used by both bridge backends.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rsbinder::{BinderResult, Client, Interface, Strong, Uri};

use crate::client::{
    BnUimRemoteServiceClientIndication, BnUimRemoteServiceClientResponse, IUimRemoteServiceClient,
    IUimRemoteServiceClientIndication, IUimRemoteServiceClientResponse, UimRemoteEventReqType,
};
use crate::server::{
    BnUimRemoteServiceServerIndication, BnUimRemoteServiceServerResponse, IUimRemoteServiceServer,
    IUimRemoteServiceServerIndication, IUimRemoteServiceServerResponse,
};

pub const EVENT_CONN_UNAVAILABLE: i32 = 0;
pub const EVENT_CONN_AVAILABLE: i32 = 1;
pub const EVENT_CARD_INSERTED: i32 = 2;
pub const EVENT_CARD_RESET: i32 = 5;

pub const CLIENT_DESCRIPTOR: &str =
    "vendor.qti.hardware.radio.uim_remote_client.IUimRemoteServiceClient";
pub const SERVER_DESCRIPTOR: &str =
    "vendor.qti.hardware.radio.uim_remote_server.IUimRemoteServiceServer";

/// ATR reported to the modem for the bridged physical card.
pub const ATR: &[u8] = &[
    0x3B, 0x9F, 0x94, 0x80, 0x1F, 0xC7, 0x80, 0x31, 0xE0, 0x73, 0xFE, 0x21, 0x1B, 0x63, 0x62, 0x13,
    0x4E, 0x83, 0x00, 0x90, 0x00, 0xFA,
];

/// The physical-card access method used by an APDU indication.
pub trait ApduTransport: Send + Sync {
    fn name(&self) -> &'static str;

    /// Send one APDU and return its response. Errors leave the transport in a
    /// state where the next call may reconnect.
    fn transmit(&self, command: &[u8]) -> Result<Vec<u8>, String>;

    /// Network backends set this after reconnecting so the main loop can
    /// re-push the virtual card before the modem marks it absent.
    fn take_reconnected(&self) -> bool {
        false
    }
}

pub fn to_hex(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 2);
    for byte in data {
        out.push_str(&format!("{byte:02X}"));
    }
    out
}

fn event(code: i32) -> UimRemoteEventReqType {
    UimRemoteEventReqType {
        event: code,
        ..Default::default()
    }
}

fn reset_event() -> UimRemoteEventReqType {
    UimRemoteEventReqType {
        event: EVENT_CARD_RESET,
        atr: ATR.to_vec(),
        has_transport: true,
        transport: 2,
        has_usage: true,
        usage: 1,
        ..Default::default()
    }
}

struct ClientResponse;

impl Interface for ClientResponse {}

impl IUimRemoteServiceClientResponse for ClientResponse {
    fn uimRemoteServiceClientApduResp(&self, slot: i32, status: i32) -> BinderResult<()> {
        eprintln!("[resp] apdu slot={slot} status={status}");
        Ok(())
    }

    fn uimRemoteServiceClientEventResp(&self, slot: i32, status: i32) -> BinderResult<()> {
        eprintln!("[resp] event slot={slot} status={status}");
        Ok(())
    }
}

struct ClientIndication {
    service: Strong<dyn IUimRemoteServiceClient>,
    transport: Arc<dyn ApduTransport>,
    slot: i32,
    seen: Arc<AtomicBool>,
    waiting_radio: AtomicBool,
}

impl Interface for ClientIndication {}

impl ClientIndication {
    fn send_event(&self, event: &UimRemoteEventReqType) {
        if let Err(err) = self
            .service
            .uimRemoteServiceClientEventReq(self.slot, event)
        {
            eprintln!("[ind] eventReq({}) failed: {err}", event.event);
        }
    }

    fn send_conn_available(&self) {
        self.send_event(&event(EVENT_CONN_AVAILABLE));
    }

    fn send_card_reset(&self) {
        self.send_event(&reset_event());
    }
}

#[allow(non_snake_case)]
impl IUimRemoteServiceClientIndication for ClientIndication {
    fn uimRemoteServiceClientApduInd(&self, command: &[u8]) -> BinderResult<()> {
        self.seen.store(true, Ordering::SeqCst);
        eprintln!("[ind] apdu {} bytes: {}", command.len(), to_hex(command));
        match self.transport.transmit(command) {
            Ok(response) => {
                eprintln!("[ind] apdu response: {}", to_hex(&response));
                if let Err(err) = self
                    .service
                    .uimRemoteServiceClientApduReq(self.slot, 0, &response)
                {
                    eprintln!("[ind] apduReq failed: {err}");
                }
            }
            Err(err) => eprintln!("[ind] {} transmit failed: {err}", self.transport.name()),
        }
        Ok(())
    }

    fn uimRemoteServiceClientCardInitStatusInd(
        &self,
        status: &crate::client::UimRemoteClientCardInitStatusType,
    ) -> BinderResult<()> {
        self.seen.store(true, Ordering::SeqCst);
        eprintln!(
            "[ind] cardInitStatus slots={} apps={}",
            status.numOfActiveSlots,
            status.appInfo.len()
        );
        for (i, app) in status.appInfo.iter().enumerate() {
            eprintln!(
                "[ind] cardInitStatus app[{i}] type={} state={}",
                app.appType, app.appState
            );
        }
        Ok(())
    }

    fn uimRemoteServiceClientConnectInd(&self) -> BinderResult<()> {
        self.seen.store(true, Ordering::SeqCst);
        eprintln!("[ind] connect");
        self.send_card_reset();
        Ok(())
    }

    fn uimRemoteServiceClientDisconnectInd(&self) -> BinderResult<()> {
        self.seen.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn uimRemoteServiceClientPowerDownInd(
        &self,
        _power_down: bool,
        _mode: i32,
    ) -> BinderResult<()> {
        self.seen.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn uimRemoteServiceClientPowerUpInd(
        &self,
        _power_up: bool,
        slot: i32,
        _has_voltage_class: bool,
        _voltage_class: i32,
    ) -> BinderResult<()> {
        self.seen.store(true, Ordering::SeqCst);
        eprintln!("[ind] powerUp slot={slot}");
        self.send_card_reset();
        Ok(())
    }

    fn uimRemoteServiceClientResetInd(&self) -> BinderResult<()> {
        self.seen.store(true, Ordering::SeqCst);
        eprintln!("[ind] reset");
        self.send_card_reset();
        Ok(())
    }

    fn uimRemoteServiceClientServiceInd(&self, _available: bool) -> BinderResult<()> {
        self.seen.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn uimRemoteServiceClientRadioStateIndication(
        &self,
        _slot: i32,
        state: i32,
    ) -> BinderResult<()> {
        if state == 0 {
            self.waiting_radio.store(true, Ordering::SeqCst);
        } else if self.waiting_radio.swap(false, Ordering::SeqCst) {
            self.send_conn_available();
        }
        Ok(())
    }
}

struct ServerResponse;

impl Interface for ServerResponse {}

#[allow(non_snake_case)]
impl IUimRemoteServiceServerResponse for ServerResponse {
    fn uimRemoteServiceServerApduResponse(
        &self,
        token: i32,
        result: i32,
        _response: &[u8],
    ) -> BinderResult<()> {
        eprintln!("[server] apduResp token={token} result={result}");
        Ok(())
    }

    fn uimRemoteServiceServerConnectResponse(
        &self,
        token: i32,
        sap: i32,
        max: i32,
    ) -> BinderResult<()> {
        eprintln!("[server] connectResp token={token} sap={sap} max={max}");
        Ok(())
    }

    fn uimRemoteServiceServerDisconnectResponse(&self, token: i32) -> BinderResult<()> {
        eprintln!("[server] disconnectResp token={token}");
        Ok(())
    }

    fn uimRemoteServiceServerErrorResponse(&self, token: i32) -> BinderResult<()> {
        eprintln!("[server] errorResp token={token}");
        Ok(())
    }

    fn uimRemoteServiceServerPowerResponse(&self, token: i32, result: i32) -> BinderResult<()> {
        eprintln!("[server] powerResp token={token} result={result}");
        Ok(())
    }

    fn uimRemoteServiceServerResetSimResponse(&self, token: i32, result: i32) -> BinderResult<()> {
        eprintln!("[server] resetResp token={token} result={result}");
        Ok(())
    }

    fn uimRemoteServiceServerTransferAtrResponse(
        &self,
        token: i32,
        result: i32,
        _atr: &[u8],
    ) -> BinderResult<()> {
        eprintln!("[server] atrResp token={token} result={result}");
        Ok(())
    }

    fn uimRemoteServiceServerTransferCardReaderStatusResponse(
        &self,
        _token: i32,
        _result: i32,
        _status: i32,
    ) -> BinderResult<()> {
        Ok(())
    }

    fn uimRemoteServiceServerTransferProtocolResponse(
        &self,
        _token: i32,
        _result: i32,
    ) -> BinderResult<()> {
        Ok(())
    }
}

struct ServerIndication;

impl Interface for ServerIndication {}

#[allow(non_snake_case)]
impl IUimRemoteServiceServerIndication for ServerIndication {
    fn uimRemoteServiceServerDisconnectIndication(&self, disconnect_type: i32) -> BinderResult<()> {
        eprintln!("[server] disconnect type={disconnect_type}");
        Ok(())
    }

    fn uimRemoteServiceServerStatusIndication(&self, status: i32) -> BinderResult<()> {
        eprintln!("[server] status={status}");
        Ok(())
    }
}

fn wait_for_service<T>(client: &Client, name: &str) -> Result<Strong<T>, String>
where
    T: rsbinder::FromIBinder + ?Sized,
{
    for attempt in 0..10 {
        match client.try_get::<T>(name) {
            Ok(Some(service)) => return Ok(service),
            Ok(None) => {}
            Err(err) => return Err(format!("lookup {name} failed: {err}")),
        }
        if attempt < 9 {
            thread::sleep(Duration::from_secs(1));
        }
    }
    Err(format!("service {name} not found"))
}

/// Run one bridge client until the process is killed.
///
/// Arguments mirror the C++ binaries: `argv[1]` is the slot (0 or 1) and an
/// optional `argv[2]` of `no-server` skips driving the server-side HAL.
pub fn run(transport: Arc<dyn ApduTransport>) -> Result<(), String> {
    let slot: i32 = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(0);
    let use_server = std::env::args().nth(2).as_deref() != Some("no-server");

    let client_name = format!(
        "{}/{}",
        CLIENT_DESCRIPTOR,
        if slot == 0 {
            "uimRemoteClient0"
        } else {
            "uimRemoteClient1"
        }
    );
    eprintln!("service={client_name}");

    let client = Client::open(Uri::kernel()).map_err(|err| format!("binder init failed: {err}"))?;
    let service = wait_for_service::<dyn IUimRemoteServiceClient>(&client, &client_name)?;

    eprintln!("[bridge] using {} backend", transport.name());

    let seen = Arc::new(AtomicBool::new(false));
    let response = BnUimRemoteServiceClientResponse::new_binder(ClientResponse);
    let indication = BnUimRemoteServiceClientIndication::new_binder(ClientIndication {
        service: service.clone(),
        transport: transport.clone(),
        slot,
        seen: seen.clone(),
        waiting_radio: AtomicBool::new(false),
    });
    service
        .setCallback(&response, &indication)
        .map_err(|err| format!("setCallback failed: {err}"))?;
    eprintln!("registered, waiting for APDUs");

    if use_server {
        let server_name = format!("{SERVER_DESCRIPTOR}/uimRemoteServer{slot}");
        eprintln!("server={server_name}");
        let server = wait_for_service::<dyn IUimRemoteServiceServer>(&client, &server_name)?;
        let server_response = BnUimRemoteServiceServerResponse::new_binder(ServerResponse);
        let server_indication = BnUimRemoteServiceServerIndication::new_binder(ServerIndication);
        server
            .setCallback(&server_response, &server_indication)
            .map_err(|err| format!("server setCallback failed: {err}"))?;
        server
            .uimRemoteServiceServerSetTransferProtocolReq(0, 1)
            .map_err(|err| format!("setTransferProtocolReq failed: {err}"))?;
        server
            .uimRemoteServiceServerConnectReq(1, 0x1000)
            .map_err(|err| format!("connectReq failed: {err}"))?;
        server
            .uimRemoteServiceServerPowerReq(2, true)
            .map_err(|err| format!("powerReq failed: {err}"))?;
        server
            .uimRemoteServiceServerResetSimReq(3)
            .map_err(|err| format!("resetSimReq failed: {err}"))?;
        server
            .uimRemoteServiceServerTransferAtrReq(4)
            .map_err(|err| format!("transferAtrReq failed: {err}"))?;
        eprintln!("server connect/power/reset/atr sent");
    }

    let conn = {
        let mut value = event(EVENT_CONN_AVAILABLE);
        value.has_transport = true;
        value.transport = 2;
        value.has_usage = true;
        value.usage = 1;
        value
    };
    let inserted = event(EVENT_CARD_INSERTED);
    let reset = reset_event();

    service
        .uimRemoteServiceClientEventReq(slot, &conn)
        .map_err(|err| format!("initial CONN_AVAILABLE failed: {err}"))?;
    let _ = service.uimRemoteServiceClientEventReq(slot, &inserted);
    service
        .uimRemoteServiceClientEventReq(slot, &reset)
        .map_err(|err| format!("initial CARD_RESET failed: {err}"))?;

    let mut last_retry = Instant::now();
    let mut retries = 0;
    loop {
        thread::sleep(Duration::from_secs(1));

        if transport.take_reconnected() {
            eprintln!("[bridge] re-push card after reconnect");
            let _ = service.uimRemoteServiceClientEventReq(slot, &conn);
            let _ = service.uimRemoteServiceClientEventReq(slot, &reset);
            seen.store(false, Ordering::SeqCst);
            last_retry = Instant::now();
        }
        if seen.load(Ordering::SeqCst) || retries >= 3 {
            continue;
        }
        if last_retry.elapsed().as_secs() < 10 {
            continue;
        }

        eprintln!("retry {}: CONN_UNAVAILABLE", retries + 1);
        let _ = service.uimRemoteServiceClientEventReq(slot, &event(EVENT_CONN_UNAVAILABLE));
        thread::sleep(Duration::from_secs(3));
        eprintln!("retry {}: CONN_AVAILABLE", retries + 1);
        let _ = service.uimRemoteServiceClientEventReq(slot, &conn);
        last_retry = Instant::now();
        retries += 1;
    }
}
