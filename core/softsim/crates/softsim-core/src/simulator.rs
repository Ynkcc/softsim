use std::os::raw::c_int;

#[path = "golden_profile.rs"]
pub(crate) mod golden_profile;

use iso7816_tlv::ber::{Tag, Tlv, Value};

use crate::apdu::{self, Command, Instruction, Status};
use crate::error::{ApduError, ParseError};

pub const DEFAULT_ICCID: [u8; 10] = [0x98, 0x58, 0x02, 0x00, 0x41, 0x36, 0x12, 0x97, 0x75, 0xF1];
// 中国电信 IMSI 460110000000000（15 位），swapped-BCD：首字节 0x08 表示 8 字节数据
pub const DEFAULT_IMSI: [u8; 9] = [0x08, 0x64, 0x01, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00];

const INS_MANAGE_CHANNEL: u8 = 0x70;
const INS_READ_RECORD: u8 = 0xB2;
const INS_AUTHENTICATE_GSM: u8 = 0x88;
const INS_GET_DATA: u8 = 0xCA;
const INS_GET_STATUS: u8 = 0xF2;
const INS_VERIFY_CHV: u8 = 0x20;
const INS_RETRY_CHV: u8 = 0x2C;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectedFile {
    None,
    Mf,
    DfUsim,
    DfIsim,
    Iccid,
    Imsi,
    EfDir,
    EfGeneric,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuthError {
    NotConfigured,
    CallbackFailed(c_int),
    InvalidResponse,
}

pub trait Authenticator: Send + Sync {
    fn authenticate(&self, rand: &[u8], autn: &[u8], csim: bool) -> Result<Vec<u8>, AuthError>;
}

pub struct RejectAuthenticator;

impl Authenticator for RejectAuthenticator {
    fn authenticate(&self, _rand: &[u8], _autn: &[u8], _csim: bool) -> Result<Vec<u8>, AuthError> {
        Err(AuthError::NotConfigured)
    }
}

pub struct SoftSim {
    authenticator: Box<dyn Authenticator>,
    iccid: Vec<u8>,
    imsi: Vec<u8>,
    selected: SelectedFile,
    selected_fid: Option<[u8; 2]>,
    response_queue: Vec<u8>,
    /// When present, the full simrs GSM+USIM stack handles APDUs.
    simrs: Option<crate::simrs_backend::SimrsCard>,
}

impl SoftSim {
    pub fn new(authenticator: Box<dyn Authenticator>) -> Self {
        Self::with_files(authenticator, DEFAULT_ICCID.to_vec(), DEFAULT_IMSI.to_vec())
    }

    pub fn with_files(
        authenticator: Box<dyn Authenticator>,
        iccid: Vec<u8>,
        imsi: Vec<u8>,
    ) -> Self {
        Self {
            authenticator,
            iccid,
            imsi,
            selected: SelectedFile::None,
            selected_fid: None,
            response_queue: Vec::new(),
            simrs: None,
        }
    }

    /// Build a full GSM+USIM card backed by the simrs protocol stack.
    pub fn with_simrs(ki: [u8; 16], k: [u8; 16], opc: [u8; 16], atr: &[u8]) -> Self {
        let mut sim = Self::new(Box::new(RejectAuthenticator));
        let mut card = crate::simrs_backend::SimrsCard::new(ki, k, opc, atr);
        // simrs `Sim::new` starts in CardState::Off and every APDU is Ignored
        // (surfaced as 6F00) until PowerOn. The old APDU-level interception
        // masked this; with a real filesystem the card must be powered here.
        let _ = card.reset();
        sim.simrs = Some(card);
        sim
    }

    /// Build a card from a runtime eSIM profile (credentials + EF overrides).
    pub fn with_runtime_profile(profile: &mut crate::runtime_profile::RuntimeProfile) -> Self {
        let mut sim = Self::new(Box::new(RejectAuthenticator));
        let mut card = crate::simrs_backend::SimrsCard::with_runtime_profile(profile);
        let _ = card.reset();
        sim.iccid = profile.iccid.clone();
        sim.imsi = profile.imsi.clone();
        sim.simrs = Some(card);
        sim
    }

    /// Build a card directly from a normalised eSIM manifest.
    pub fn with_esim_manifest(
        manifest: &softsim_esim::ProfileManifest,
    ) -> Result<Self, &'static str> {
        let mut profile = crate::runtime_profile::RuntimeProfile::from_manifest(manifest)?;
        Ok(Self::with_runtime_profile(&mut profile))
    }

    /// Reset card state on CARD_RESET: clear selected file, logical channels
    /// state and any pending GET RESPONSE data. Mirrors RedTea Card.reset().
    pub fn reset(&mut self) {
        if let Some(card) = &mut self.simrs {
            card.reset();
            return;
        }
        self.selected = SelectedFile::None;
        self.selected_fid = None;
        self.response_queue.clear();
    }

    pub fn iccid(&self) -> &[u8] {
        &self.iccid
    }

    pub fn imsi(&self) -> &[u8] {
        &self.imsi
    }

    pub fn transmit(&mut self, command: &[u8]) -> Vec<u8> {
        if let Some(card) = &mut self.simrs {
            // vendor simrs treats CLA=0x80 exclusively as the ETSI CAT class
            // (only TERMINAL PROFILE / FETCH / TERMINAL RESPONSE / ENVELOPE).
            // Modems send STATUS as `80 F2 00 0C 00`; without this rewrite it
            // falls through to InsNotSupported and the modem stalls at
            // `80F2000C00 -> 6F00`. Rewriting CLA to 0x00 routes it through
            // simrs's standard STATUS handler (P2=0C -> 90 00). Remove this
            // once the vendor CLA semantics are fixed.
            if command.len() >= 2 && command[0] == 0x80 && command[1] == INS_GET_STATUS {
                let mut rewritten = Vec::with_capacity(command.len());
                rewritten.push(0x00);
                rewritten.extend_from_slice(&command[1..]);
                return card.transmit(&rewritten);
            }
            return card.transmit(command);
        }
        let command = match apdu::parse_command(command) {
            Ok(command) => command,
            Err(ApduError::Parse(ParseError::InvalidClass)) => {
                return apdu::status(Status::ClassNotSupported);
            }
            Err(_) => return apdu::status(Status::WrongLength),
        };
        if command.extended {
            return apdu::status(Status::IncorrectDataParameter);
        }

        let (ins, p2) = {
            let view = command.as_view();
            (u8::from(view.instruction()), view.p2)
        };
        match ins {
            value if value == u8::from(Instruction::Select) => self.select(&command),
            value if value == u8::from(Instruction::ReadBinary) => self.read_binary(&command),
            INS_READ_RECORD => self.read_record(&command),
            INS_MANAGE_CHANNEL => apdu::response(&[0x01], Status::Success),
            INS_GET_DATA => apdu::status(Status::Success),
            INS_GET_STATUS => {
                let p1 = command.as_view().p1;
                if p1 == 0x02 {
                    apdu::status(Status::Success)
                } else {
                    self.get_status()
                }
            }
            INS_VERIFY_CHV => apdu::status(Status::Success), // PIN disabled: no verification needed
            INS_RETRY_CHV => {
                // 3GPP TS 51.011: RETRY CHV returns 63 Cx (x = remaining attempts).
                let p2 = command.as_view().p2;
                let remaining = if p2 == 0x81 { 0x0A } else { 0x03 }; // PUK1=10, PIN1=3
                apdu::status(Status::RemainingRetries(remaining))
            }
            value if value == u8::from(Instruction::GetResponse) => {
                let expected = command.as_view().expected();
                self.get_response(expected)
            }
            INS_AUTHENTICATE_GSM => match p2 {
                0x81 => self.handle_auth(&command, false), // UMTS AKA
                0x00 => self.handle_auth_gsm(&command),    // GSM AKA
                _ => apdu::status(Status::IncorrectP1OrP2Parameter),
            },
            _ => apdu::status(Status::InstructionNotSupportedOrInvalid),
        }
    }

    fn select(&mut self, command: &Command) -> Vec<u8> {
        let data = command.as_view().data();
        if is_known_aid(data) {
            self.selected = SelectedFile::EfGeneric;
            self.selected_fid = Some([0x7F, 0xFF]);
            return fci_for_aid(data);
        }
        if data.len() >= 5 && data.starts_with(&[0xA0, 0x00, 0x00]) {
            return apdu::status(Status::NotFound);
        }
        if contains_pair(data, [0x2F, 0x00]) {
            self.selected = SelectedFile::EfDir;
            return fci_for_ef_dir();
        }
        const GENERIC_EFS: [[u8; 2]; 26] = [
            [0x6F, 0xAD],
            [0x6F, 0xC6],
            [0x6F, 0x38],
            [0x6F, 0x78],
            [0x6F, 0x7E],
            [0x6F, 0xE7],
            [0x6F, 0x31],
            [0x6F, 0x08],
            [0x6F, 0x09],
            [0x6F, 0x60],
            [0x6F, 0x61],
            [0x6F, 0x62],
            [0x6F, 0xD9],
            [0x6F, 0x46],
            [0x6F, 0x3E],
            [0x6F, 0x3F],
            [0x6F, 0x4D],
            [0x6F, 0x44],
            [0x6F, 0x41],
            [0x6F, 0x3C],
            [0x6F, 0x3A],
            [0x6F, 0x28],
            [0x6F, 0x22],
            [0x6F, 0x17],
            [0x6F, 0x07],
            [0x6F, 0x05],
        ];
        let ef_fid = if contains_pair(data, [0x2F, 0xE2]) {
            Some([0x2F, 0xE2])
        } else if contains_pair(data, [0x6F, 0x07]) {
            Some([0x6F, 0x07])
        } else if contains_pair(data, [0x2F, 0x05]) {
            Some([0x2F, 0x05])
        } else if contains_pair(data, [0x6F, 0x05]) {
            Some([0x6F, 0x05])
        } else if contains_pair(data, [0x6F, 0xB7]) {
            Some([0x6F, 0xB7])
        } else if contains_pair(data, [0x50, 0x31]) {
            Some([0x50, 0x31])
        } else {
            data.windows(2).find_map(|window| {
                let fid = [window[0], window[1]];
                GENERIC_EFS.contains(&fid).then_some(fid)
            })
        };
        let fid = match ef_fid {
            Some(fid) => fid,
            None => {
                let df = if contains_pair(data, [0x3F, 0x00]) {
                    Some(([0x3F, 0x00], SelectedFile::Mf))
                } else if contains_pair(data, [0x7F, 0x20]) {
                    Some(([0x7F, 0x20], SelectedFile::DfUsim))
                } else if contains_pair(data, [0x7F, 0x25]) {
                    Some(([0x7F, 0x25], SelectedFile::DfIsim))
                } else if contains_pair(data, [0x7F, 0xFF]) {
                    Some(([0x7F, 0xFF], SelectedFile::DfUsim))
                } else {
                    None
                };
                if let Some((fid, file)) = df {
                    self.selected = file;
                    self.selected_fid = None;
                    return fci_for_ef(fid).unwrap_or_else(|| fci_for_df(fid));
                }
                return apdu::status(Status::NotFound);
            }
        };
        self.selected = match fid {
            [0x2F, 0xE2] => SelectedFile::Iccid,
            [0x6F, 0x07] => SelectedFile::Imsi,
            _ => SelectedFile::EfGeneric,
        };
        self.selected_fid = Some(fid);
        fci_for_ef(fid).unwrap_or_else(|| apdu::status(Status::Success))
    }

    fn read_binary(&self, command: &Command) -> Vec<u8> {
        let view = command.as_view();
        let offset = (usize::from(view.p1) << 8) | usize::from(view.p2);
        let wanted = match view.expected() {
            0 => 256,
            len => len,
        };
        let file = match self.selected {
            SelectedFile::Iccid => &self.iccid,
            SelectedFile::Imsi => &self.imsi,
            SelectedFile::EfDir => {
                let record = dir_record_usim();
                return apdu::response(&record, Status::Success);
            }
            SelectedFile::EfGeneric => {
                let data = self.selected_fid.map(default_ef_data).unwrap_or_default();
                return apdu::response(&data, Status::Success);
            }
            SelectedFile::Mf | SelectedFile::DfUsim | SelectedFile::DfIsim => {
                return apdu::response(&[], Status::Success);
            }
            SelectedFile::None => return apdu::status(Status::NotFound),
        };
        if offset >= file.len() {
            return apdu::status(Status::WrongParameters);
        }
        let end = offset.saturating_add(wanted).min(file.len());
        apdu::response(&file[offset..end], Status::Success)
    }

    fn read_record(&self, command: &Command) -> Vec<u8> {
        let view = command.as_view();
        match self.selected {
            SelectedFile::EfDir => match view.p1 {
                1 => apdu::response(&dir_record_usim(), Status::Success),
                2 => apdu::response(&dir_record_csim(), Status::Success),
                3 => apdu::response(&dir_record_isim(), Status::Success),
                4 => apdu::response(&dir_record_hpsim(), Status::Success),
                _ => apdu::status(Status::NotFound),
            },
            SelectedFile::EfGeneric => {
                let fid = self.selected_fid.unwrap_or([0, 0]);
                let data = default_ef_data(fid);
                if data.is_empty() {
                    apdu::status(Status::NotFound)
                } else {
                    apdu::response(&data, Status::Success)
                }
            }
            _ => apdu::status(Status::NotFound),
        }
    }

    fn get_status(&self) -> Vec<u8> {
        if let Some(fid) = self.selected_fid {
            if let Some(fci) = fci_for_ef(fid) {
                return fci;
            }
            return fci_for_df(fid);
        }
        let df_fid = match self.selected {
            SelectedFile::Mf => [0x3F, 0x00],
            SelectedFile::DfUsim | SelectedFile::DfIsim => [0x7F, 0xFF],
            SelectedFile::EfDir => [0x2F, 0x00],
            _ => return apdu::response(&[0x62, 0x03, 0x82, 0x01, 0x01], Status::Success),
        };
        fci_for_ef(df_fid).unwrap_or_else(|| fci_for_df(df_fid))
    }

    fn get_response(&mut self, expected: usize) -> Vec<u8> {
        if self.response_queue.is_empty() {
            return apdu::status(Status::NotFound);
        }
        let len = if expected == 0 {
            self.response_queue.len()
        } else {
            expected.min(self.response_queue.len())
        };
        let data = self.response_queue[..len].to_vec();
        self.response_queue.drain(..len);
        apdu::response(&data, Status::Success)
    }

    /// UMTS AKA (3GPP TS 31.102): INS=88 P2=81,
    /// data = 10 RAND[16] 10 AUTN[16], response via 61xx + GET RESPONSE:
    /// DB 2B | 08 RES[8] | 10 CK[16] | 10 IK[16].
    fn handle_auth(&mut self, command: &Command, csim: bool) -> Vec<u8> {
        let data = command.as_view().data();
        if data.len() != 34 || data[0] != 0x10 || data[17] != 0x10 {
            return apdu::status(Status::WrongLength);
        }
        match self
            .authenticator
            .authenticate(&data[1..17], &data[18..34], csim)
        {
            Ok(result) => {
                let body = if result.first() == Some(&0xDB) {
                    result
                } else if result.len() == 43 {
                    let mut wrapped = vec![0xDB, 0x2B];
                    wrapped.extend_from_slice(&result);
                    wrapped
                } else {
                    result
                };
                if body.len() > u8::MAX as usize {
                    return apdu::status(Status::WrongLength);
                }
                self.response_queue = body;
                apdu::status(Status::MoreAvailable(self.response_queue.len() as u8))
            }
            Err(AuthError::NotConfigured) => apdu::sw(0x98, 0x62),
            Err(AuthError::CallbackFailed(code)) => {
                apdu::status(Status::from_u16(u16::from_be_bytes([0x64, code as u8])))
            }
            Err(AuthError::InvalidResponse) => apdu::sw(0x98, 0x62),
        }
    }

    /// GSM AKA (3GPP TS 51.011): INS=88 P2=00, data = 10 RAND[16],
    /// response = 04 SRES[4] 08 Kc[8] (14 bytes) via 61 0E + GET RESPONSE.
    fn handle_auth_gsm(&mut self, command: &Command) -> Vec<u8> {
        let data = command.as_view().data();
        if data.len() != 17 || data[0] != 0x10 {
            return apdu::status(Status::WrongLength);
        }
        match self.authenticator.authenticate(&data[1..17], &[], false) {
            Ok(result) => {
                self.response_queue = result;
                if self.response_queue.len() > u8::MAX as usize {
                    return apdu::status(Status::WrongLength);
                }
                apdu::status(Status::MoreAvailable(self.response_queue.len() as u8))
            }
            Err(AuthError::NotConfigured) => apdu::sw(0x98, 0x62),
            Err(AuthError::CallbackFailed(code)) => {
                apdu::status(Status::from_u16(u16::from_be_bytes([0x64, code as u8])))
            }
            Err(AuthError::InvalidResponse) => apdu::sw(0x98, 0x62),
        }
    }
}

fn tlv_tag(tag: u8) -> Tag {
    Tag::try_from(tag).expect("single-byte ISO 7816 tag")
}

fn primitive(tag: u8, value: &[u8]) -> Tlv {
    Tlv::new(tlv_tag(tag), Value::Primitive(value.to_vec())).expect("primitive BER-TLV object")
}

fn constructed(tag: u8, children: Vec<Tlv>) -> Tlv {
    Tlv::new(tlv_tag(tag), Value::Constructed(children)).expect("constructed BER-TLV object")
}

fn primitive_bytes(tag: u8, value: &[u8]) -> Vec<u8> {
    primitive(tag, value).to_vec()
}

fn fci_response(template: Tlv) -> Vec<u8> {
    let mut out = template.to_vec();
    out.extend_from_slice(&<[u8; 2]>::from(Status::Success));
    out
}

fn transparent_fci(
    fid: [u8; 2],
    file_size: &[u8],
    security: [u8; 3],
    max_len: [u8; 2],
    usage: u8,
) -> Tlv {
    constructed(
        0x62,
        vec![
            primitive(0x82, file_size),
            primitive(0x83, &fid),
            primitive(0x8A, &[0x05]),
            primitive(0x8B, &security),
            primitive(0x80, &max_len),
            primitive(0x88, &[usage]),
        ],
    )
}

fn fci_mf() -> Tlv {
    let security = [
        primitive_bytes(0x90, &[0x70]),
        primitive_bytes(0x83, &[0x01]),
        primitive_bytes(0x83, &[0x81]),
        primitive_bytes(0x83, &[0x0A]),
        primitive_bytes(0x83, &[0x0B]),
    ]
    .concat();
    constructed(
        0x62,
        vec![
            primitive(0x82, &[0x78, 0x21]),
            primitive(0x83, &[0x3F, 0x00]),
            constructed(0xA5, vec![primitive(0x80, &[0x71])]),
            primitive(0x8A, &[0x05]),
            primitive(0x8B, &[0x2F, 0x06, 0x07]),
            primitive(0xC6, &security),
            // 一加实体卡 MF FCI：81 04 00 01 A0 CB（此前误用 F1 62，导致 GET RESPONSE 长度 0x18 而非 0x2E）
            primitive(0x81, &[0x00, 0x01, 0xA0, 0xCB]),
        ],
    )
}

fn fci_usim() -> Tlv {
    let security = [
        primitive_bytes(0x90, &[0x60]),
        primitive_bytes(0x83, &[0x01]),
        primitive_bytes(0x83, &[0x81]),
        primitive_bytes(0x83, &[0x0A]),
    ]
    .concat();
    constructed(
        0x62,
        vec![
            primitive(0x82, &[0x78, 0x21]),
            primitive(0x83, &[0x7F, 0xF0]),
            primitive(
                0x84,
                &[
                    0xA0, 0x00, 0x00, 0x00, 0x87, 0x10, 0x02, 0xFF, 0x86, 0xFF, 0xFF, 0x89, 0xFF,
                    0xFF, 0xFF, 0xFF,
                ],
            ),
            primitive(0x8A, &[0x05]),
            primitive(0x8B, &[0x2F, 0x06, 0x02]),
            primitive(0xC6, &security),
        ],
    )
}

fn fci_for_aid(aid: &[u8]) -> Vec<u8> {
    let security = [
        primitive_bytes(0x90, &[0x60]),
        primitive_bytes(0x83, &[0x01]),
        primitive_bytes(0x83, &[0x81]),
        primitive_bytes(0x83, &[0x0A]),
    ]
    .concat();
    let template = constructed(
        0x62,
        vec![
            primitive(0x82, &[0x78, 0x21]),
            primitive(0x83, &[0x7F, 0xFF]),
            primitive(0x84, aid),
            primitive(0x8A, &[0x05]),
            primitive(0x8B, &[0x2F, 0x06, 0x02]),
            primitive(0xC6, &security),
        ],
    );
    fci_response(template)
}

fn fci_for_ef(fid: [u8; 2]) -> Option<Vec<u8>> {
    let template = match fid {
        [0x3F, 0x00] => fci_mf(),
        [0x7F, 0xF0] => fci_usim(),
        [0x2F, 0xE2] => transparent_fci(fid, &[0x41, 0x21], [0x2F, 0x06, 0x01], [0x00, 0x0A], 0x10),
        [0x6F, 0x07] => transparent_fci(fid, &[0x41, 0x21], [0x6F, 0x06, 0x04], [0x00, 0x09], 0x38),
        [0x6F, 0x38] => transparent_fci(fid, &[0x41, 0x21], [0x6F, 0x06, 0x01], [0x00, 0x13], 0x08),
        [0x6F, 0xAD] => transparent_fci(fid, &[0x41, 0x21], [0x6F, 0x06, 0x01], [0x00, 0x04], 0x18),
        [0x6F, 0x05] => transparent_fci(fid, &[0x41, 0x21], [0x6F, 0x06, 0x03], [0x00, 0x04], 0x10),
        [0x2F, 0x05] => transparent_fci(fid, &[0x41, 0x21], [0x2F, 0x06, 0x03], [0x00, 0x04], 0x10),
        [0x50, 0x31] => transparent_fci(fid, &[0x41, 0x21], [0x6F, 0x06, 0x03], [0x00, 0x02], 0x10),
        [0x6F, 0xB7] => transparent_fci(
            fid,
            &[0x42, 0x21, 0x00, 0x14, 0x04],
            [0x6F, 0x06, 0x01],
            [0x00, 0x50],
            0x08,
        ),
        // 其余 ADF.USIM 下的线性固定/透明文件：按 betosim 真实 profile 的通用 FCI
        [0x6F, 0x3E] => transparent_fci(
            fid,
            &[0x42, 0x21, 0x00, 0x04, 0x04],
            [0x6F, 0x06, 0x01],
            [0x00, 0x0A],
            0x0E,
        ),
        [0x6F, 0x3F] => transparent_fci(
            fid,
            &[0x42, 0x21, 0x00, 0x04, 0x04],
            [0x6F, 0x06, 0x01],
            [0x00, 0x0A],
            0x0F,
        ),
        [0x6F, 0x46] => transparent_fci(fid, &[0x41, 0x21], [0x6F, 0x06, 0x01], [0x00, 0x17], 0x08),
        [0x6F, 0xC6]
        | [0x6F, 0x78]
        | [0x6F, 0x7E]
        | [0x6F, 0xE7]
        | [0x6F, 0x31]
        | [0x6F, 0x08]
        | [0x6F, 0x09]
        | [0x6F, 0x60]
        | [0x6F, 0x61]
        | [0x6F, 0x62]
        | [0x6F, 0xD9]
        | [0x6F, 0x4D]
        | [0x6F, 0x44]
        | [0x6F, 0x41]
        | [0x6F, 0x3C]
        | [0x6F, 0x3A]
        | [0x6F, 0x28]
        | [0x6F, 0x22]
        | [0x6F, 0x17] => {
            transparent_fci(fid, &[0x41, 0x21], [0x6F, 0x06, 0x01], [0x00, 0x0A], 0x08)
        }
        _ => return None,
    };
    Some(fci_response(template))
}

fn fci_for_df(fid: [u8; 2]) -> Vec<u8> {
    let template = constructed(0x6F, vec![primitive(0x84, &fid), constructed(0xA5, vec![])]);
    apdu::response(&template.to_vec(), Status::Success)
}

fn fci_for_ef_dir() -> Vec<u8> {
    // 与 betosim `iccprofile_for_sim_tel_alaska.xml` 中真实 EF.DIR 的 FCI 一致：
    // linear-fixed（记录长度 0x30），SFI=0x1E。
    let template = constructed(
        0x62,
        vec![
            primitive(0x82, &[0x42, 0x21, 0x00, 0x30, 0x04]),
            primitive(0x83, &[0x2F, 0x00]),
            primitive(0x8A, &[0x05]),
            primitive(0x8B, &[0x2F, 0x06, 0x01]),
            primitive(0x80, &[0x00, 0xC0]),
            primitive(0x88, &[0xF0]),
        ],
    );
    fci_response(template)
}

const USIM_AID: [u8; 7] = [0xA0, 0x00, 0x00, 0x00, 0x87, 0x10, 0x02];
const ISIM_AID: [u8; 7] = [0xA0, 0x00, 0x00, 0x00, 0x87, 0x10, 0x04];
const HPSIM_AID: [u8; 7] = [0xA0, 0x00, 0x00, 0x00, 0x87, 0x10, 0x0A];
const CSIM_AID: [u8; 7] = [0xA0, 0x00, 0x00, 0x00, 0x43, 0x10, 0x02];

fn is_known_aid(data: &[u8]) -> bool {
    [USIM_AID, ISIM_AID, HPSIM_AID, CSIM_AID]
        .iter()
        .any(|aid| data.len() >= aid.len() && data.starts_with(aid))
}

fn dir_record_usim() -> Vec<u8> {
    constructed(
        0x61,
        vec![
            primitive(
                0x4F,
                &[
                    0xA0, 0x00, 0x00, 0x00, 0x87, 0x10, 0x02, 0xFF, 0x86, 0xFF, 0xFF, 0x89, 0xFF,
                    0xFF, 0xFF, 0xFF,
                ],
            ),
            primitive(0x50, b"USIM"),
        ],
    )
    .to_vec()
}

fn dir_record_csim() -> Vec<u8> {
    constructed(
        0x61,
        vec![
            primitive(
                0x4F,
                &[
                    0xA0, 0x00, 0x00, 0x00, 0x43, 0x10, 0x02, 0xFF, 0x86, 0xFF, 0x03, 0x89, 0xFF,
                    0xFF, 0xFF, 0xFF,
                ],
            ),
            primitive(0x50, b"CSIM"),
        ],
    )
    .to_vec()
}

const EF_UST: [u8; 19] = [
    0xFF, 0xFF, 0xFF, 0x29, 0x00, 0x00, 0x00, 0x00, 0x08, 0x02, 0x00, 0x00, 0x00, 0x66, 0xBC, 0x2F,
    0x6B, 0x7F, 0xEE,
];

fn dir_record_isim() -> Vec<u8> {
    constructed(
        0x61,
        vec![
            primitive(
                0x4F,
                &[
                    0xA0, 0x00, 0x00, 0x00, 0x87, 0x10, 0x04, 0xFF, 0x86, 0xFF, 0x03, 0x89, 0xFF,
                    0xFF, 0xFF, 0xFF,
                ],
            ),
            primitive(0x50, b"ISIM"),
        ],
    )
    .to_vec()
}

fn dir_record_hpsim() -> Vec<u8> {
    constructed(
        0x61,
        vec![
            primitive(
                0x4F,
                &[
                    0xA0, 0x00, 0x00, 0x00, 0x87, 0x10, 0x0A, 0xFF, 0x86, 0xFF, 0x03, 0x89, 0xFF,
                    0xFF, 0xFF, 0xFF,
                ],
            ),
            primitive(0x50, b"HPSIM"),
        ],
    )
    .to_vec()
}

fn default_ef_data(fid: [u8; 2]) -> Vec<u8> {
    match fid {
        [0x6F, 0x38] => EF_UST.to_vec(),
        [0x6F, 0xAD] => vec![0x00, 0x00, 0x00, 0x02],
        [0x6F, 0x05] => vec![0x7A, 0x68, 0x65, 0x6E],
        [0x6F, 0xB7] => vec![0x62, 0xF0, 0x00, 0x00, 0x10], // EHPLMN: 460-00 (swapped BCD)
        [0x2F, 0x05] => vec![0xFF, 0xFF, 0xFF, 0xFF],
        _ => Vec::new(),
    }
}

fn contains_pair(haystack: &[u8], pair: [u8; 2]) -> bool {
    haystack
        .windows(2)
        .any(|window| window[0] == pair[0] && window[1] == pair[1])
}
