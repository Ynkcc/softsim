use softsim_core::{RuntimeProfile, SoftSim};
use softsim_esim::ProfileManifest;

const IMSI_EF: &[u8] = &[0x08, 0x09, 0x10, 0x10, 0x10, 0x32, 0x54, 0x06, 0x36];
const ICCID_EF: &[u8] = &[0x98, 0x00, 0x10, 0x32, 0x54, 0x76, 0x98, 0x10, 0x32, 0x14];

fn manifest() -> ProfileManifest {
    serde_json::from_str(&format!(
        r#"{{
          "source": "test",
          "format": "ts48-saip",
          "credentials": {{
            "iccid": "89000123456789012341",
            "imsi": "001010123456063",
            "key": "000102030405060708090a0b0c0d0e0f",
            "opc": "11111111111111111111111111111111",
            "algorithm_id": 1
          }},
          "files": [
            {{"fid": "6f07", "name": "EF.IMSI", "source": "usim", "data": "{}"}},
            {{"fid": "2fe2", "name": "EF.ICCID", "source": "mf", "data": "{}"}}
          ]
        }}"#,
        hex::encode(IMSI_EF),
        hex::encode(ICCID_EF)
    ))
    .unwrap()
}

/// SELECT MF then read the requested EF (by path for ADF files).
fn read_ef(sim: &mut SoftSim, path: &[u8], len: usize) -> Vec<u8> {
    sim.transmit(&[0x00, 0xa4, 0x00, 0x04, 0x02, 0x3f, 0x00]);
    let mut select = vec![
        0x00,
        0xa4,
        if path.len() == 2 { 0x00 } else { 0x08 },
        0x04,
        path.len() as u8,
    ];
    select.extend_from_slice(path);
    let response = sim.transmit(&select);
    assert!(
        response.ends_with(&[0x90, 0x00]) || response[0] == 0x61,
        "SELECT failed: {response:02x?}"
    );
    // Drain the queued FCP with GET RESPONSE when SELECT returned 61xx.
    if response[0] == 0x61 {
        sim.transmit(&[0x00, 0xc0, 0x00, 0x00, response[1]]);
    }
    let read = vec![0x00, 0xb0, 0x00, 0x00, len as u8];
    let result = sim.transmit(&read);
    assert!(
        result.ends_with(&[0x90, 0x00]),
        "READ failed: {result:02x?}"
    );
    result[..result.len() - 2].to_vec()
}

#[test]
fn manifest_drives_simrs_reads() {
    let mut sim = SoftSim::with_esim_manifest(&manifest()).expect("manifest should build a card");

    let iccid = read_ef(&mut sim, &[0x2f, 0xe2], ICCID_EF.len());
    assert_eq!(iccid, ICCID_EF);

    let imsi = read_ef(&mut sim, &[0x7f, 0xff, 0x6f, 0x07], IMSI_EF.len());
    assert_eq!(imsi, IMSI_EF);
}

#[test]
fn runtime_profile_setters_and_patches() {
    let mut profile = RuntimeProfile::new();
    assert!(profile.set_key(&[0x42; 16]));
    assert!(profile.set_opc(&[0x43; 16]));
    assert!(profile.set_imsi(IMSI_EF));
    assert!(profile.set_iccid(ICCID_EF));
    assert!(profile.add_ef(0x1234, &[0x01, 0x02]));

    let mut sim = SoftSim::with_runtime_profile(&mut profile);
    let _ = sim.transmit(&[0x00, 0xa4, 0x00, 0x04, 0x02, 0x3f, 0x00]);
    assert!(profile.skipped.contains(&0x1234));
}

#[test]
fn c_abi_profile_session_round_trip() {
    use softsim_core::{
        SOFTSIM_OK, softsim_apdu_transmit, softsim_profile_add_ef, softsim_profile_create,
        softsim_profile_destroy, softsim_profile_set_iccid, softsim_profile_set_imsi,
        softsim_profile_set_key, softsim_profile_set_opc, softsim_session_create_with_profile,
        softsim_session_destroy,
    };

    unsafe {
        let mut profile = std::ptr::null_mut();
        assert_eq!(softsim_profile_create(&mut profile), SOFTSIM_OK);
        assert_eq!(
            softsim_profile_set_key(profile, [1u8; 16].as_ptr(), 16),
            SOFTSIM_OK
        );
        assert_eq!(
            softsim_profile_set_opc(profile, [2u8; 16].as_ptr(), 16),
            SOFTSIM_OK
        );
        assert_eq!(
            softsim_profile_set_imsi(profile, IMSI_EF.as_ptr(), IMSI_EF.len()),
            SOFTSIM_OK
        );
        assert_eq!(
            softsim_profile_set_iccid(profile, ICCID_EF.as_ptr(), ICCID_EF.len()),
            SOFTSIM_OK
        );
        assert_eq!(
            softsim_profile_add_ef(profile, 0x6f07, IMSI_EF.as_ptr(), IMSI_EF.len()),
            SOFTSIM_OK
        );

        let mut session = std::ptr::null_mut();
        assert_eq!(
            softsim_session_create_with_profile(profile, &mut session),
            SOFTSIM_OK
        );
        let mut out = [0u8; 64];
        let mut out_len = 0usize;
        let select_mf = [0x00, 0xa4, 0x00, 0x04, 0x02, 0x3f, 0x00];
        assert_eq!(
            softsim_apdu_transmit(
                session,
                select_mf.as_ptr(),
                select_mf.len(),
                out.as_mut_ptr(),
                out.len(),
                &mut out_len
            ),
            SOFTSIM_OK
        );
        let select = [0x00, 0xa4, 0x00, 0x04, 0x02, 0x2f, 0xe2];
        assert_eq!(
            softsim_apdu_transmit(
                session,
                select.as_ptr(),
                select.len(),
                out.as_mut_ptr(),
                out.len(),
                &mut out_len
            ),
            SOFTSIM_OK
        );
        let read = [0x00, 0xb0, 0x00, 0x00, 0x0a];
        assert_eq!(
            softsim_apdu_transmit(
                session,
                read.as_ptr(),
                read.len(),
                out.as_mut_ptr(),
                out.len(),
                &mut out_len
            ),
            SOFTSIM_OK
        );
        assert_eq!(&out[..out_len - 2], ICCID_EF);
        softsim_session_destroy(session);
        softsim_profile_destroy(profile);
    }
}

fn tlv(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![tag, value.len() as u8];
    out.extend_from_slice(value);
    out
}

fn sample_der_profile() -> Vec<u8> {
    let mut header = Vec::new();
    header.extend(tlv(0x80, &[0x03]));
    header.extend(tlv(
        0x83,
        &[0x89, 0x00, 0x01, 0x23, 0x45, 0x67, 0x89, 0x01, 0x23, 0x41],
    ));

    let mut algo = Vec::new();
    algo.extend(tlv(0x80, &[0x01]));
    algo.extend(tlv(
        0x82,
        &[
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ],
    ));
    algo.extend(tlv(0x83, &[0x11; 16]));
    let mut aka = Vec::new();
    aka.extend(tlv(0xa0, &[0x80, 0x00, 0x81, 0x01, 0x0b]));
    aka.extend(tlv(0xa1, &tlv(0xa1, &algo)));

    let mut fcp = Vec::new();
    fcp.extend(tlv(0x83, &[0x6f, 0x07]));
    fcp.extend(tlv(0x82, &[0x41, 0x21]));
    let mut file = tlv(0xa1, &fcp);
    file.extend(tlv(0x83, IMSI_EF));

    let mut profile = tlv(0xa0, &header);
    profile.extend(tlv(0xa4, &aka));
    profile.extend(tlv(0xb3, &tlv(0xa3, &file)));
    profile.extend(tlv(0xa9, &[]));
    profile
}

#[test]
fn der_profile_to_card_end_to_end() {
    let bytes = sample_der_profile();
    let saip = softsim_esim::parse_profile(&bytes).expect("DER should parse");
    let manifest = softsim_esim::ProfileManifest::from_saip(&saip, "synthetic.der");
    let mut sim = SoftSim::with_esim_manifest(&manifest).expect("card should build");
    let imsi = read_ef(&mut sim, &[0x7f, 0xff, 0x6f, 0x07], IMSI_EF.len());
    assert_eq!(imsi, IMSI_EF);
}

#[test]
fn real_ts48_profile_if_available() {
    let path =
        "/home/ynk/Projects/cloud_sim/refs-maybe/pysim/smdpp-data/upp/TS48v2_SAIP2.3_BERTLV.der";
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let saip = softsim_esim::parse_profile(&bytes).expect("TS.48 DER should parse");
    let manifest = softsim_esim::ProfileManifest::from_saip(&saip, "TS48v2_SAIP2.3_BERTLV.der");
    assert_eq!(
        manifest.credentials.imsi.as_deref(),
        Some("001010123456063")
    );
    let mut sim = SoftSim::with_esim_manifest(&manifest).expect("TS.48 card should build");
    let iccid = read_ef(&mut sim, &[0x2f, 0xe2], 10);
    assert_eq!(hex::encode(&iccid), "98001032547698103214");
    let imsi = read_ef(&mut sim, &[0x7f, 0xff, 0x6f, 0x07], IMSI_EF.len());
    assert_eq!(imsi, IMSI_EF);
}
