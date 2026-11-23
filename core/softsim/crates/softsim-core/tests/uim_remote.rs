use std::os::raw::{c_int, c_void};
use std::sync::Mutex;

use softsim_core::uim_remote::{UimRemoteCallbacks, UimRemoteEvent};
use softsim_core::{
    EVENT_CONN_AVAILABLE, SLOT_0, SOFTSIM_OK, softsim_session_create, softsim_session_destroy,
    softsim_uim_remote_on_apdu_indication, softsim_uim_remote_send_event,
    softsim_uim_remote_set_transport,
};

struct Sink {
    apdu: Mutex<Vec<u8>>,
    events: Mutex<Vec<i32>>,
}

unsafe extern "C" fn send_apdu(
    ctx: *mut c_void,
    _slot: c_int,
    status: c_int,
    data: *const u8,
    data_len: usize,
) -> c_int {
    assert_eq!(status, softsim_core::APDU_STATUS_OK);
    unsafe {
        let sink = &*(ctx as *const Sink);
        let bytes = if data_len == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(data, data_len)
        };
        *sink.apdu.lock().unwrap() = bytes.to_vec();
    }
    SOFTSIM_OK
}

unsafe extern "C" fn send_event(ctx: *mut c_void, event: *const UimRemoteEvent) -> c_int {
    unsafe {
        let sink = &*(ctx as *const Sink);
        sink.events.lock().unwrap().push((*event).event);
    }
    SOFTSIM_OK
}

#[test]
fn apdu_indication_and_event_use_installed_transport() {
    unsafe {
        let mut session = std::ptr::null_mut();
        assert_eq!(softsim_session_create(&mut session), SOFTSIM_OK);

        let sink = Box::new(Sink {
            apdu: Mutex::new(Vec::new()),
            events: Mutex::new(Vec::new()),
        });
        let ctx = Box::into_raw(sink) as *mut c_void;
        let callbacks = UimRemoteCallbacks {
            ctx,
            send_apdu: Some(send_apdu),
            send_event: Some(send_event),
        };
        assert_eq!(
            softsim_uim_remote_set_transport(session, &callbacks),
            SOFTSIM_OK
        );

        let select = [0x00, 0xA4, 0x04, 0x04, 0x02, 0x2F, 0xE2];
        assert_eq!(
            softsim_uim_remote_on_apdu_indication(session, SLOT_0, select.as_ptr(), select.len()),
            SOFTSIM_OK
        );
        let read = [0x00, 0xB0, 0x00, 0x00, 0x0A];
        assert_eq!(
            softsim_uim_remote_on_apdu_indication(session, SLOT_0, read.as_ptr(), read.len()),
            SOFTSIM_OK
        );

        let sink_ref = &*(ctx as *const Sink);
        assert_eq!(
            *sink_ref.apdu.lock().unwrap(),
            vec![
                0x98, 0x58, 0x02, 0x00, 0x41, 0x36, 0x12, 0x97, 0x75, 0xF1, 0x90, 0x00
            ]
        );

        let event = UimRemoteEvent {
            slot: SLOT_0,
            event: EVENT_CONN_AVAILABLE,
            data: std::ptr::null(),
            data_len: 0,
            err_code: 0,
            transport: 0,
            has_transport: 0,
            usage: 0,
            has_usage: 0,
            apdu_timeout: 0,
            has_apdu_timeout: 0,
            disable_all_polling: 0,
            has_disable_all_polling: 0,
            poll_timer: 0,
            has_poll_timer: 0,
        };
        assert_eq!(softsim_uim_remote_send_event(session, &event), SOFTSIM_OK);
        assert_eq!(*sink_ref.events.lock().unwrap(), vec![EVENT_CONN_AVAILABLE]);

        assert_eq!(softsim_session_destroy(session), SOFTSIM_OK);
        drop(Box::from_raw(ctx as *mut Sink));
    }
}
