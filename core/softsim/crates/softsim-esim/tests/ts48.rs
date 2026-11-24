use softsim_esim::{ActivationCode, ProfileManifest, saip};

fn tlv(tag: u8, value: &[u8]) -> Vec<u8> {
    assert!(value.len() < 0x80);
    let mut out = vec![tag, value.len() as u8];
    out.extend_from_slice(value);
    out
}

fn sample_profile() -> Vec<u8> {
    let iccid = [0x89, 0x00, 0x01, 0x23, 0x45, 0x67, 0x89, 0x01, 0x23, 0x41];
    let mut header = Vec::new();
    header.extend(tlv(0x80, &[0x03]));
    header.extend(tlv(0x81, &[0x03]));
    header.extend(tlv(0x83, &iccid));

    let mut algo = Vec::new();
    algo.extend(tlv(0x80, &[0x01]));
    algo.extend(tlv(0x81, &[0x02]));
    algo.extend(tlv(0x82, &[0x11; 16]));
    algo.extend(tlv(0x83, &[0x22; 16]));

    let mut aka = Vec::new();
    aka.extend(tlv(0xa0, &[0x80, 0x00, 0x81, 0x01, 0x0b]));
    aka.extend(tlv(0xa1, &tlv(0xa1, &algo)));

    let fcp = {
        let mut fcp = Vec::new();
        fcp.extend(tlv(0x83, &[0x6f, 0x07]));
        fcp.extend(tlv(0x82, &[0x41, 0x21]));
        fcp
    };
    let imsi_bytes = [0x08, 0x09, 0x10, 0x10, 0x10, 0x32, 0x54, 0x06, 0x36];
    let mut file = tlv(0xa1, &fcp);
    file.extend(tlv(0x83, &imsi_bytes));
    let usim = tlv(0xa3, &file);

    let mut profile = tlv(0xa0, &header);
    profile.extend(tlv(0xa4, &aka));
    profile.extend(tlv(0xb3, &usim));
    profile.extend(tlv(0xa9, &[]));
    profile
}

#[test]
fn parses_synthetic_profile_end_to_end() {
    let bytes = sample_profile();
    let profile = saip::parse_profile(&bytes).unwrap();
    assert_eq!(profile.iccid.as_deref(), Some("89000123456789012341"));
    assert_eq!(profile.imsi.as_deref(), Some("001010123456063"));
    assert_eq!(profile.aka.len(), 1);
    assert_eq!(profile.aka[0].key, vec![0x11; 16]);
    assert_eq!(profile.aka[0].opc, vec![0x22; 16]);
    let imsi_file = profile.file(0x6f07).unwrap();
    assert_eq!(imsi_file.name.as_deref(), Some("EF.IMSI"));

    let manifest = ProfileManifest::from_saip(&profile, "synthetic.der");
    let json = manifest.to_json().unwrap();
    assert!(json.contains("001010123456063"));
    assert!(json.contains("11111111111111111111111111111111"));
}

#[test]
fn activation_code_from_file_value() {
    let code =
        ActivationCode::parse("LPA:1$rsp.esim.pub$00000000000000000000000000000000").unwrap();
    assert_eq!(code.hostname, "rsp.esim.pub");
    assert!(code.to_qr().starts_with("LPA:1$rsp.esim.pub$"));
}
