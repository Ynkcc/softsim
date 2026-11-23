use hex_literal::hex;
use softsim_core::SoftSim;

const KI: [u8; 16] = hex!("465B5CE8B199B49FAA5F0A2EE238A6BC");
const OPC: [u8; 16] = hex!("CD63CB71954A9F4E48A5994E37A02BAF");
const ATR: &[u8] = &hex!("3B9797801FC78031A073BE2113B6");

fn sim() -> SoftSim {
    let mut s = SoftSim::with_simrs(KI, KI, OPC, ATR);
    s.reset(); // PowerOn before any APDU
    s
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02X}", b)).collect()
}

#[test]
fn simrs_backend_select_mf_returns_get_response() {
    let mut s = sim();
    let r = s.transmit(&hex!("00A40004023F00"));
    // golden MF FCP is 0x2E bytes (physical-card 81 04 00 01 A0 CB).
    assert_eq!(r, hex!("612E"), "SELECT MF: {}", hex_encode(&r));
    let fcp = s.transmit(&hex!("00C000002E"));
    assert!(
        fcp.ends_with(&hex!("9000")),
        "GET RESPONSE: {}",
        hex_encode(&fcp)
    );
}

#[test]
fn simrs_backend_selects_usim_aid_by_short_aid() {
    let mut s = sim();
    // simrs registers the 7-byte A0000000871002; P2=00 means exact/first match.
    let r = s.transmit(&hex!("00A4040007A0000000871002"));
    assert_eq!(r[0], 0x61, "SELECT USIM AID: {}", hex_encode(&r));
}

#[test]
fn simrs_backend_reads_injected_imsi() {
    let mut s = sim();
    // Select ADF.USIM then EF.IMSI by path.
    let r = s.transmit(&hex!("00A4040007A0000000871002"));
    assert_eq!(r[0], 0x61, "SELECT AID: {}", hex_encode(&r));
    let r = s.transmit(&hex!("00A40000026F07"));
    assert_eq!(r[0], 0x61, "SELECT IMSI: {}", hex_encode(&r));
    let r = s.transmit(&hex!("00C0000018"));
    assert!(
        r.ends_with(&hex!("9000")),
        "GET RESPONSE: {}",
        hex_encode(&r)
    );
    let r = s.transmit(&hex!("00B0000009"));
    assert!(r.ends_with(&hex!("9000")), "READ IMSI: {}", hex_encode(&r));
    assert_eq!(
        &r[..9],
        &hex!("BDE7690037ECCF4D07"),
        "IMSI: {}",
        hex_encode(&r)
    );
}

#[test]
fn simrs_backend_selects_padded_usim_aid() {
    let mut s = sim();
    // Modem reads 4F07A0000000871002FFFFFFFFFF from EF.DIR then selects it.
    let r = s.transmit(&hex!("00A4040009A0000000871002FFFFFFFFFF"));
    assert_eq!(r[0], 0x61, "padded AID select: {}", hex_encode(&r));
}

#[test]
fn simrs_backend_reads_iccid_after_get_response() {
    let mut s = sim();
    let r = s.transmit(&hex!("00A40000022FE2"));
    assert!(
        r[0] == 0x61 || r.ends_with(&hex!("9000")),
        "SELECT ICCID: {}",
        hex_encode(&r)
    );
    if r[0] == 0x61 {
        s.transmit(&hex!("00C0000018"));
    }
    let r = s.transmit(&hex!("00B000000A"));
    assert!(r.ends_with(&hex!("9000")), "READ ICCID: {}", hex_encode(&r));
    assert_eq!(r.len(), 12);
}
