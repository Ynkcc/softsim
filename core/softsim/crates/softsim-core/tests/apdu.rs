use hex_literal::hex;
use softsim_core::apdu::{Status, parse_command, status};
use softsim_core::{AuthError, Authenticator, RejectAuthenticator, SoftSim};

struct FixedAuth(Vec<u8>);

impl Authenticator for FixedAuth {
    fn authenticate(&self, _rand: &[u8], _autn: &[u8], _csim: bool) -> Result<Vec<u8>, AuthError> {
        Ok(self.0.clone())
    }
}

fn auth_command() -> Vec<u8> {
    let mut apdu = vec![0x00, 0x88, 0x00, 0x81, 34];
    apdu.extend_from_slice(&hex!(
        "1023553CBE9637A89D218AE64DAE47BF3510B607B9B94A99FFAC354DFAFB3FF9BB4D"
    ));
    apdu
}

#[test]
fn umts_authenticate_returns_61_and_get_response() {
    // DB 2B | 08 RES | 10 CK | 10 IK = 45 bytes
    let body = hex!(
        "DB2B08A54211D5E3BA50BF104B9D8B2C7E5F6A8B0C1D2E3F40516273108495A6B7C8D9E0F11213141516171819"
    );
    let mut sim = SoftSim::new(Box::new(FixedAuth(body.to_vec())));
    let resp = sim.transmit(&auth_command());
    assert_eq!(resp, hex!("612D"));
    let get_resp = sim.transmit(&hex!("00C000002D"));
    assert_eq!(&get_resp[..45], &body[..]);
    assert_eq!(&get_resp[45..], &status(Status::Success));
}

#[test]
fn authenticate_without_callback_returns_9862() {
    let mut sim = SoftSim::new(Box::new(RejectAuthenticator));
    assert_eq!(sim.transmit(&auth_command()), hex!("9862"));
}

fn fci(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x62, bytes.len() as u8];
    out.extend_from_slice(bytes);
    out.extend_from_slice(&status(Status::Success));
    out
}

#[test]
fn parses_case_3_command() {
    let apdu = parse_command(&hex!("00A40404022FE2")).unwrap();
    let view = apdu.as_view();
    assert_eq!(u8::from(view.instruction()), 0xA4);
    assert_eq!(view.data(), &hex!("2FE2"));
    assert_eq!(view.expected(), 0);
}

#[test]
fn rejects_extended_length() {
    let mut sim = SoftSim::new(Box::new(RejectAuthenticator));
    assert_eq!(
        sim.transmit(&hex!("00B00000000100")),
        status(Status::IncorrectDataParameter)
    );
}

#[test]
fn selects_and_reads_iccid() {
    let mut sim = SoftSim::new(Box::new(RejectAuthenticator));
    assert_eq!(
        sim.transmit(&hex!("00A40404022FE2")),
        fci(&hex!("8202412183022FE28A01058B032F06018002000A880110"))
    );

    let response = sim.transmit(&hex!("00B000000A"));
    assert_eq!(&response[..10], sim.iccid());
    assert_eq!(&response[10..], &status(Status::Success));
}

#[test]
fn selects_imsi_by_path_and_reads_it() {
    let mut sim = SoftSim::new(Box::new(RejectAuthenticator));
    // 路径 SELECT 7FFF/6F07 必须先匹配末尾 EF，而不是被 7FFF DF 抢先命中
    assert_eq!(
        sim.transmit(&hex!("00A40804047FFF6F07")),
        fci(&hex!("8202412183026F078A01058B036F060480020009880138"))
    );
    let response = sim.transmit(&hex!("00B0000009"));
    assert_eq!(&response[..9], sim.imsi());
    assert_eq!(&response[9..], &status(Status::Success));
}

#[test]
fn pin_commands_report_disabled_and_retry_counts() {
    let mut sim = SoftSim::new(Box::new(RejectAuthenticator));
    // PIN 已禁用：VERIFY CHV 无需验证
    assert_eq!(sim.transmit(&hex!("0020000100")), status(Status::Success));
    assert_eq!(sim.transmit(&hex!("0020008100")), status(Status::Success));
    // RETRY CHV：PIN1 剩 3 次，PUK1 剩 10 次
    assert_eq!(sim.transmit(&hex!("002C000100")), hex!("63C3"));
    assert_eq!(sim.transmit(&hex!("002C008100")), hex!("63CA"));
}

#[test]
fn unsupported_ins_returns_6d00() {
    let mut sim = SoftSim::new(Box::new(RejectAuthenticator));
    assert_eq!(
        sim.transmit(&hex!("00990000")),
        status(Status::InstructionNotSupportedOrInvalid)
    );
}

#[test]
fn selects_directories_used_by_modem() {
    let mut sim = SoftSim::new(Box::new(RejectAuthenticator));
    assert_eq!(
        sim.transmit(&hex!("00A40004023F00")),
        fci(&hex!(
            "8202782183023F00A5038001718A01058B032F0607C60F90017083010183018183010A83010B81040001A0CB"
        ))
    );
    assert_eq!(
        sim.transmit(&hex!("A0A40000027F20")),
        hex!("6F0684027F20A5009000")
    );
    assert_eq!(
        sim.transmit(&hex!("A0A40000027F25")),
        hex!("6F0684027F25A5009000")
    );
    assert_eq!(sim.transmit(&hex!("A0B000000A")), status(Status::Success));
    assert_eq!(
        sim.transmit(&hex!("A0A40000026FB7")),
        fci(&hex!(
            "8205422100140483026FB78A01058B036F060180020050880108"
        ))
    );
    assert_eq!(sim.transmit(&hex!("0070000001")), hex!("019000"));

    // 标准 USIM AID（16 字节，前缀匹配 7 字节 USIM_AID）应被接受
    assert_eq!(
        sim.transmit(&hex!("01A4040010A0000000871002FF86FF0389FFFFFFFF")),
        fci(&hex!(
            "8202782183027FFF8410A0000000871002FF86FF0389FFFFFFFF8A01058B032F0602C60C90016083010183018183010A"
        ))
    );
    // 非 USIM/ISIM/CSIM AID 应返回 6A82
    assert_eq!(
        sim.transmit(&hex!("01A4040009A00000015144414300")),
        status(Status::NotFound)
    );

    // EF_DIR FCI 与记录
    assert_eq!(
        sim.transmit(&hex!("01A40004022F00")),
        fci(&hex!(
            "8205422100300483022F008A01058B032F0601800200C08801F0"
        ))
    );
    assert_eq!(
        sim.transmit(&hex!("01B2010400")),
        hex!("61184F10A0000000871002FF86FFFF89FFFFFFFF50045553494D9000")
    );
    assert_eq!(
        sim.transmit(&hex!("01B2020400")),
        hex!("61184F10A0000000431002FF86FF0389FFFFFFFF50044353494D9000")
    );
    assert_eq!(
        sim.transmit(&hex!("A0A40000027FFF")),
        hex!("6F0684027FFFA5009000")
    );
    assert_eq!(
        sim.transmit(&hex!("A0A40000026FAD")),
        fci(&hex!("8202412183026FAD8A01058B036F060180020004880118"))
    );
}
