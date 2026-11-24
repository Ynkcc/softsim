//! TS.48 / SAIP generic test profile parser.
//!
//! The ASN.1 module is `PEDefinitions` (TCA eUICC profile spec version 3)
//! with AUTOMATIC TAGS. A profile package is a concatenation of
//! `ProfileElement` CHOICE alternatives tagged `[0]..[n]`.

use serde::{Deserialize, Serialize};

use crate::ber::{Tlv, parse_all};
use crate::error::EsimError;

pub const PE_HEADER: u32 = 0xa0;
pub const PE_GENERIC_FILE_MANAGEMENT: u32 = 0xa1;
pub const PE_PIN_CODES: u32 = 0xa2;
pub const PE_PUK_CODES: u32 = 0xa3;
pub const PE_AKA_PARAMETER: u32 = 0xa4;
pub const PE_SECURITY_DOMAIN: u32 = 0xa6;
pub const PE_END: u32 = 0xa9;
pub const PE_MF: u32 = 0xb0;
pub const PE_CD: u32 = 0xb1;
pub const PE_TELECOM: u32 = 0xb2;
pub const PE_USIM: u32 = 0xb3;
pub const PE_OPT_USIM: u32 = 0xb4;
pub const PE_ISIM: u32 = 0xb5;
pub const PE_OPT_ISIM: u32 = 0xb6;

/// Top-level PEs that actually contain a USIM filesystem tree.
pub fn is_filesystem_element(tag: u32) -> bool {
    matches!(
        tag,
        PE_MF
            | PE_CD
            | PE_TELECOM
            | PE_USIM
            | PE_OPT_USIM
            | PE_ISIM
            | PE_OPT_ISIM
            | PE_GENERIC_FILE_MANAGEMENT
            | 0xb7
            | 0xb8
            | 0xb9
            | 0xba
    )
}

pub fn element_name(tag: u32) -> &'static str {
    match tag {
        PE_HEADER => "header",
        PE_GENERIC_FILE_MANAGEMENT => "genericFileManagement",
        PE_PIN_CODES => "pinCodes",
        PE_PUK_CODES => "pukCodes",
        PE_AKA_PARAMETER => "akaParameter",
        0xa5 => "cdmaParameter",
        PE_SECURITY_DOMAIN => "securityDomain",
        0xa7 => "application",
        0xa8 => "nonStandard",
        PE_END => "end",
        PE_MF => "mf",
        PE_CD => "cd",
        PE_TELECOM => "telecom",
        PE_USIM => "usim",
        PE_OPT_USIM => "opt-usim",
        PE_ISIM => "isim",
        PE_OPT_ISIM => "opt-isim",
        _ => "unknown",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AkaParameter {
    /// PE identification number (links the parameter to a USIM/ISIM PE).
    pub identification: Option<u16>,
    pub algorithm_id: Option<u8>,
    pub algorithm_options: Option<u8>,
    /// Milenage K, hex encoded in JSON.
    #[serde(with = "hex::serde")]
    pub key: Vec<u8>,
    /// Milenage OPc, hex encoded in JSON.
    #[serde(with = "hex::serde")]
    pub opc: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChunk {
    pub offset: u16,
    #[serde(with = "hex::serde")]
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileFile {
    pub fid: u16,
    pub fid_hex: String,
    pub name: Option<String>,
    /// Top-level PE this file came from.
    pub source: String,
    #[serde(with = "hex::serde")]
    pub descriptor: Vec<u8>,
    #[serde(with = "hex::serde")]
    pub df_name: Vec<u8>,
    pub size: Option<usize>,
    pub chunks: Vec<FileChunk>,
}

impl ProfileFile {
    /// Concatenated contents, using each chunk's declared offset.
    pub fn flattened(&self) -> Vec<u8> {
        let capacity = self
            .chunks
            .iter()
            .map(|chunk| chunk.offset as usize + chunk.data.len())
            .max()
            .unwrap_or(0);
        let mut out = vec![0xff; capacity];
        for chunk in &self.chunks {
            let start = chunk.offset as usize;
            let end = start + chunk.data.len();
            if end > out.len() {
                out.resize(end, 0xff);
            }
            out[start..end].copy_from_slice(&chunk.data);
        }
        out
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaipProfile {
    pub iccid: Option<String>,
    pub imsi: Option<String>,
    pub profile_type: Option<String>,
    pub aka: Vec<AkaParameter>,
    pub files: Vec<ProfileFile>,
    pub elements: Vec<String>,
}

impl SaipProfile {
    pub fn file(&self, fid: u16) -> Option<&ProfileFile> {
        self.files.iter().find(|file| file.fid == fid)
    }

    pub fn files_named(&self, name: &str) -> impl Iterator<Item = &ProfileFile> {
        self.files
            .iter()
            .filter(move |file| file.name.as_deref() == Some(name))
    }
}

/// Parse a DER-encoded SAIP profile package.
pub fn parse_profile(data: &[u8]) -> Result<SaipProfile, EsimError> {
    let elements = parse_all(data)?;
    if elements.is_empty() {
        return Err(EsimError::Structure("empty profile package".into()));
    }
    let mut profile = SaipProfile {
        elements: elements
            .iter()
            .map(|node| element_name(node.tag).to_owned())
            .collect(),
        ..Default::default()
    };

    for node in &elements {
        match node.tag {
            PE_HEADER => parse_header(node, &mut profile),
            PE_AKA_PARAMETER => {
                if let Some(aka) = parse_aka(node)? {
                    profile.aka.push(aka);
                }
            }
            PE_END => break,
            tag if is_filesystem_element(tag) => {
                collect_files(node, element_name(tag), &mut profile.files)
            }
            // PIN/PUK, security domain, application and unknown elements are
            // not USIM file trees; treating them as such yields phantom EFs.
            _ => {}
        }
    }

    if let Some(imsi_file) = profile.file(0x6f07) {
        profile.imsi = decode_imsi(&imsi_file.flattened());
    }
    Ok(profile)
}

fn parse_header(node: &Tlv<'_>, profile: &mut SaipProfile) {
    if let Some(value) = node.child(0x82) {
        profile.profile_type = Some(String::from_utf8_lossy(value.value).into_owned());
    }
    if let Some(iccid) = node.child(0x83) {
        profile.iccid = Some(decode_iccid_plain(iccid.value));
    }
}

fn parse_aka(node: &Tlv<'_>) -> Result<Option<AkaParameter>, EsimError> {
    // akaParameter ::= SEQUENCE { aka-header PEHeader, algoConfiguration CHOICE }
    // With AUTOMATIC TAGS: aka-header [0], algoConfiguration [1]; inside
    // algoConfiguration the algoParameter alternative is [1].
    let header = node.child(0xa0);
    let identification = header
        .and_then(|header| header.child(0x81))
        .and_then(|value| as_u16(value.value));
    let algo = node
        .child(0xa1)
        .and_then(|configuration| configuration.child(0xa1));
    let Some(algo) = algo else {
        return Ok(None);
    };
    let mut result = AkaParameter {
        identification,
        algorithm_id: algo.child(0x80).and_then(|v| v.value.first()).copied(),
        algorithm_options: algo.child(0x81).and_then(|v| v.value.first()).copied(),
        ..Default::default()
    };
    if let Some(key) = algo.child(0x82) {
        result.key = key.value.to_vec();
    }
    if let Some(opc) = algo.child(0x83) {
        result.opc = opc.value.to_vec();
    }
    Ok(Some(result))
}

/// Walk a PE tree and collect every `File ::= SEQUENCE OF CHOICE` node that
/// carries an Fcp (`[1]`) with a two-byte `fileID` (`[3]`).
fn collect_files<'a>(node: &Tlv<'a>, source: &str, out: &mut Vec<ProfileFile>) {
    if let Some(fcp) = node.child(0xa1) {
        if let Some(fid) = fcp
            .child(0x83)
            .filter(|value| value.value.len() == 2)
            .map(|value| u16::from_be_bytes([value.value[0], value.value[1]]))
        {
            let mut chunks = Vec::new();
            let mut pending_offset = 0u16;
            for child in &node.children {
                match child.tag {
                    0x82 => {
                        if let Some(offset) = as_u16(child.value) {
                            pending_offset = offset;
                        }
                    }
                    0x83 => chunks.push(FileChunk {
                        offset: pending_offset,
                        data: child.value.to_vec(),
                    }),
                    _ => {}
                }
            }
            if !chunks.is_empty() {
                out.push(ProfileFile {
                    fid,
                    fid_hex: format!("{fid:04x}"),
                    name: file_name(fid).map(str::to_owned),
                    source: source.to_owned(),
                    descriptor: fcp
                        .child(0x82)
                        .map(|v| v.value.to_vec())
                        .unwrap_or_default(),
                    df_name: fcp
                        .child(0x84)
                        .map(|v| v.value.to_vec())
                        .unwrap_or_default(),
                    size: fcp.child(0x80).and_then(|v| as_usize(v.value)),
                    chunks,
                });
            }
        }
    }
    for child in &node.children {
        collect_files(child, source, out);
    }
}

fn as_u16(value: &[u8]) -> Option<u16> {
    match value.len() {
        1 => Some(value[0] as u16),
        2 => Some(u16::from_be_bytes([value[0], value[1]])),
        _ => None,
    }
}

fn as_usize(value: &[u8]) -> Option<usize> {
    if value.len() > 4 || value.is_empty() {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0usize, |acc, byte| (acc << 8) | *byte as usize),
    )
}

fn file_name(fid: u16) -> Option<&'static str> {
    Some(match fid {
        0x3f00 => "MF",
        0x2f00 => "EF.DIR",
        0x2f05 => "EF.PL",
        0x2fe2 => "EF.ICCID",
        0x6f05 => "EF.LI",
        0x6f06 => "EF.ARR",
        0x6f07 => "EF.IMSI",
        0x6f0c => "EF.ACMmax",
        0x6f13 => "EF.FDN",
        0x6f14 => "EF.SMS",
        0x6f15 => "EF.SMSP",
        0x6f16 => "EF.SMSS",
        0x6f17 => "EF.SMSP",
        0x6f18 => "EF.SMSS",
        0x6f19 => "EF.ECC",
        0x6f1d => "EF.EPSLOCI",
        0x6f20 => "EF.Kc",
        0x6f2c => "EF.SPN",
        0x6f30 => "EF.OPLMN",
        0x6f31 => "EF.HPPLMN",
        0x6f32 => "EF.CNL",
        0x6f37 => "EF.ACM",
        0x6f38 => "EF.UST",
        0x6f39 => "EF.SST",
        0x6f3e => "EF.EPSNSC",
        0x6f41 => "EF.PUCT",
        0x6f44 => "EF.MSISDN",
        0x6f45 => "EF.CBMID",
        0x6f46 => "EF.CBMIR",
        0x6f48 => "EF.CMI",
        0x6f4d => "EF.CF",
        0x6f4e => "EF.ECC",
        0x6f50 => "EF.NETPAR",
        0x6f53 => "EF.LOCI",
        0x6f54 => "EF.PSLOCI",
        0x6f56 => "EF.EST",
        0x6f57 => "EF.ACL",
        0x6f58 => "EF.CMRU",
        0x6f59 => "EF.CMTU",
        0x6f5b => "EF.ePLOCI",
        0x6f62 => "EF.START-HFN",
        0x6f63 => "EF.THRESHOLD",
        0x6f73 => "EF.START-HFN",
        0x6f78 => "EF.ACC",
        0x6f7b => "EF.FPLMN",
        0x6f7e => "EF.LOCI",
        0x6f80 => "EF.EPSLOCI",
        0x6fb7 => "EF.ECC",
        0x6fc3 => "EF.AD",
        0x6fca => "EF.HPLMN",
        0x7f20 => "DF.GSM",
        0x7f25 => "DF.ISIM",
        0x7fd0 => "ADF.USIM",
        0x7fd1 => "ADF.ISIM",
        _ => return None,
    })
}

/// Decode TS 31.102 EF_IMSI: first octet is the byte count, remaining digits
/// are nibble-swapped BCD with the odd/even indicator in the first nibble.
pub fn decode_imsi(data: &[u8]) -> Option<String> {
    if data.len() < 2 {
        return None;
    }
    let byte_count = data[0] as usize;
    if byte_count == 0 || byte_count > data.len() - 1 {
        return None;
    }
    let swapped: String = data[1..=byte_count]
        .iter()
        .flat_map(|byte| [byte & 0x0f, byte >> 4])
        .map(|nibble| char::from(b'0' + nibble))
        .collect();
    let swapped = swapped.trim_end_matches('f');
    if swapped.len() < 2 {
        return None;
    }
    let odd = (swapped.as_bytes()[0] - b'0') >> 3 & 1 == 1;
    let expected = byte_count * 2 - if odd { 1 } else { 2 };
    if swapped.len() - 1 != expected {
        return None;
    }
    Some(swapped[1..].to_owned())
}

/// Decode swapped BCD ICCID as stored in EF.ICCID (trailing 'f' padding removed).
pub fn decode_iccid(data: &[u8]) -> String {
    data.iter()
        .flat_map(|byte| [byte & 0x0f, byte >> 4])
        .map(|nibble| {
            if nibble <= 9 {
                char::from(b'0' + nibble)
            } else {
                'f'
            }
        })
        .collect::<String>()
        .trim_end_matches('f')
        .to_owned()
}

/// Decode the ProfileHeader ICCID, which is plain BCD (not nibble-swapped).
pub fn decode_iccid_plain(data: &[u8]) -> String {
    data.iter()
        .flat_map(|byte| [byte >> 4, byte & 0x0f])
        .map(|nibble| {
            if nibble <= 9 {
                char::from(b'0' + nibble)
            } else {
                'f'
            }
        })
        .collect::<String>()
        .trim_end_matches('f')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_imsi_bytes() {
        let bytes = [0x08, 0x09, 0x10, 0x10, 0x10, 0x32, 0x54, 0x06, 0x36];
        assert_eq!(decode_imsi(&bytes).as_deref(), Some("001010123456063"));
    }

    #[test]
    fn decodes_iccid_bytes() {
        let swapped = [0x98, 0x00, 0x10, 0x32, 0x54, 0x76, 0x98, 0x10, 0x32, 0x14];
        assert_eq!(decode_iccid(&swapped), "89000123456789012341");
        let plain = [0x89, 0x00, 0x01, 0x23, 0x45, 0x67, 0x89, 0x01, 0x23, 0x41];
        assert_eq!(decode_iccid_plain(&plain), "89000123456789012341");
    }
}
