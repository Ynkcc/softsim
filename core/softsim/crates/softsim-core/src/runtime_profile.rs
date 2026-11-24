//! Runtime eSIM profile: credentials + EF overrides supplied after build time.
//!
//! The generated golden tree stays the structural template (its FCP bytes and
//! channel behaviour are modem-validated). A downloaded profile overrides EF
//! contents by FID via `UsimApp::patch_ef`; FIDs absent from the template are
//! reported by `apply_report` rather than aborting card construction.

use softsim_esim::ProfileManifest;

/// ATR used when a profile does not carry one (RedTea reference card).
pub const DEFAULT_ESIM_ATR: &[u8] = &[
    0x3B, 0x97, 0x97, 0x80, 0x1F, 0xC7, 0x80, 0x31, 0xA0, 0x73, 0xBE, 0x21, 0x13, 0x6B, 0x62, 0x13,
    0x4E, 0x83, 0x00, 0x90, 0x00,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EfPatch {
    Transparent { fid: u16, data: Vec<u8> },
    Record { fid: u16, record: u8, data: Vec<u8> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeProfile {
    pub ki: [u8; 16],
    pub k: [u8; 16],
    pub opc: [u8; 16],
    pub imsi: Vec<u8>,
    pub iccid: Vec<u8>,
    pub atr: Vec<u8>,
    pub patches: Vec<EfPatch>,
    /// FIDs that could not be applied to the golden template (not present or
    /// larger than the template EF). Kept for diagnostics.
    pub skipped: Vec<u16>,
}

impl Default for RuntimeProfile {
    fn default() -> Self {
        Self {
            ki: [0; 16],
            k: [0; 16],
            opc: [0; 16],
            imsi: Vec::new(),
            iccid: Vec::new(),
            atr: DEFAULT_ESIM_ATR.to_vec(),
            patches: Vec::new(),
            skipped: Vec::new(),
        }
    }
}

impl RuntimeProfile {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_key(&mut self, key: &[u8]) -> bool {
        if key.len() != 16 {
            return false;
        }
        self.k.copy_from_slice(key);
        self.ki = self.k;
        true
    }

    pub fn set_opc(&mut self, opc: &[u8]) -> bool {
        if opc.len() != 16 {
            return false;
        }
        self.opc.copy_from_slice(opc);
        true
    }

    pub fn set_imsi(&mut self, imsi: &[u8]) -> bool {
        if imsi.is_empty() || imsi.len() > 9 {
            return false;
        }
        self.imsi = imsi.to_vec();
        true
    }

    pub fn set_iccid(&mut self, iccid: &[u8]) -> bool {
        if iccid.is_empty() || iccid.len() > 10 {
            return false;
        }
        self.iccid = iccid.to_vec();
        true
    }

    pub fn set_atr(&mut self, atr: &[u8]) -> bool {
        if atr.is_empty() || atr.len() > 33 {
            return false;
        }
        self.atr = atr.to_vec();
        true
    }

    pub fn add_ef(&mut self, fid: u16, data: &[u8]) -> bool {
        if data.is_empty() {
            return false;
        }
        self.patches.push(EfPatch::Transparent {
            fid,
            data: data.to_vec(),
        });
        true
    }

    pub fn add_record(&mut self, fid: u16, record: u8, data: &[u8]) -> bool {
        if record == 0 || data.is_empty() {
            return false;
        }
        self.patches.push(EfPatch::Record {
            fid,
            record,
            data: data.to_vec(),
        });
        true
    }

    /// Build a runtime profile from a normalised eSIM manifest.
    ///
    /// Credentials come from `manifest.credentials`; transparent EF contents
    /// are taken from the manifest file table. `EF.IMSI` / `EF.ICCID` from the
    /// profile take precedence over the decimal credential strings.
    pub fn from_manifest(manifest: &ProfileManifest) -> Result<Self, &'static str> {
        let mut profile = Self::new();
        let credentials = &manifest.credentials;

        let key = credentials.key.as_deref().ok_or("manifest has no K")?;
        let key = hex::decode(key).map_err(|_| "manifest K is not hex")?;
        if !profile.set_key(&key) {
            return Err("manifest K must be 16 bytes");
        }
        if let Some(opc) = credentials.opc.as_deref() {
            let opc = hex::decode(opc).map_err(|_| "manifest OPc is not hex")?;
            if !profile.set_opc(&opc) {
                return Err("manifest OPc must be 16 bytes");
            }
        }

        // A profile can carry the same FID in several PEs (e.g. EF.IMSI in
        // USIM and ISIM). Keep the most relevant one instead of letting the
        // last occurrence overwrite the correct contents.
        let mut by_fid: std::collections::BTreeMap<u16, &softsim_esim::manifest::EfEntry> =
            std::collections::BTreeMap::new();
        for file in &manifest.files {
            if file.data.iter().all(|byte| *byte == 0xff) {
                continue;
            }
            let fid = u16::from_str_radix(&file.fid, 16).map_err(|_| "bad FID in manifest")?;
            let rank = source_rank(fid, Some(file.source.as_str()));
            let replace = by_fid
                .get(&fid)
                .is_none_or(|previous| rank > source_rank(fid, Some(previous.source.as_str())));
            if replace {
                by_fid.insert(fid, file);
            }
        }
        let imsi_from_ef = by_fid
            .get(&0x6f07)
            .or_else(|| by_fid.get(&0x4f20))
            .map(|file| file.data.as_slice());
        let iccid_from_ef = by_fid.get(&0x2fe2).map(|file| file.data.as_slice());
        for (fid, file) in by_fid {
            profile.add_ef(fid, &file.data);
        }

        if let Some(imsi) = imsi_from_ef {
            profile.imsi = imsi.to_vec();
        } else if let Some(imsi) = credentials.imsi.as_deref() {
            profile.imsi = encode_imsi(imsi).ok_or("cannot encode IMSI")?;
        }
        if let Some(iccid) = iccid_from_ef {
            profile.iccid = iccid.to_vec();
        } else if let Some(iccid) = credentials.iccid.as_deref() {
            profile.iccid = encode_iccid(iccid).ok_or("cannot encode ICCID")?;
        }
        Ok(profile)
    }
}

/// Prefer the USIM PE's EF.IMSI and the MF's EF.ICCID when a profile carries
/// duplicates in other network applications.
fn source_rank(fid: u16, source: Option<&str>) -> u8 {
    match (fid, source) {
        (0x6f07 | 0x4f20, Some("usim")) => 3,
        (0x2fe2, Some("mf")) => 3,
        (_, Some("unknown")) => 0,
        _ => 1,
    }
}

/// Encode decimal IMSI into TS 31.102 EF_IMSI bytes (length + swapped BCD).
pub fn encode_imsi(digits: &str) -> Option<Vec<u8>> {
    if digits.is_empty() || digits.len() > 15 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut nibbles = Vec::with_capacity(digits.len() + 2);
    nibbles.push(if digits.len() % 2 == 1 { 0x9 } else { 0x0 });
    nibbles.extend(digits.bytes().map(|byte| byte - b'0'));
    if nibbles.len() % 2 == 1 {
        nibbles.push(0xf);
    }
    let mut out = Vec::with_capacity(nibbles.len() / 2 + 1);
    out.push((nibbles.len() / 2) as u8);
    for pair in nibbles.chunks_exact(2) {
        out.push((pair[1] << 4) | pair[0]);
    }
    Some(out)
}

/// Encode decimal ICCID into nibble-swapped BCD as stored in EF.ICCID.
pub fn encode_iccid(digits: &str) -> Option<Vec<u8>> {
    if digits.is_empty() || digits.len() > 20 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut nibbles: Vec<u8> = digits.bytes().map(|byte| byte - b'0').collect();
    if nibbles.len() % 2 == 1 {
        nibbles.push(0xf);
    }
    Some(
        nibbles
            .chunks_exact(2)
            .map(|pair| (pair[1] << 4) | pair[0])
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_imsi_round_trip() {
        let bytes = encode_imsi("001010123456063").unwrap();
        assert_eq!(
            bytes,
            vec![0x08, 0x09, 0x10, 0x10, 0x10, 0x32, 0x54, 0x06, 0x36]
        );
        assert_eq!(
            softsim_esim::saip::decode_imsi(&bytes).as_deref(),
            Some("001010123456063")
        );
    }

    #[test]
    fn encodes_iccid_round_trip() {
        let bytes = encode_iccid("89000123456789012341").unwrap();
        assert_eq!(
            softsim_esim::saip::decode_iccid(&bytes),
            "89000123456789012341"
        );
    }
}
