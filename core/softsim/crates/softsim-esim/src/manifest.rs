//! Normalised profile manifest: the bridge between a parsed RSP/TS.48 package
//! and the USIM file set consumed by softsim-core.
//!
//! `golden_profile.rs` is generated from a physical-card trace. This manifest
//! is the equivalent structured input for a downloaded eSIM profile.

use serde::{Deserialize, Serialize};

use crate::error::EsimError;
use crate::saip::{AkaParameter, ProfileFile, SaipProfile};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    pub iccid: Option<String>,
    pub imsi: Option<String>,
    /// Milenage K, hex encoded.
    pub key: Option<String>,
    /// Milenage OPc, hex encoded.
    pub opc: Option<String>,
    pub algorithm_id: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EfEntry {
    pub fid: String,
    pub name: Option<String>,
    pub source: String,
    #[serde(with = "hex::serde")]
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileManifest {
    pub source: String,
    pub format: String,
    pub credentials: Credentials,
    pub files: Vec<EfEntry>,
}

impl ProfileManifest {
    /// Build a manifest from a parsed SAIP/TS.48 package.
    pub fn from_saip(profile: &SaipProfile, source: &str) -> Self {
        let aka: Option<&AkaParameter> = profile
            .aka
            .iter()
            .find(|aka| !aka.key.is_empty())
            .or_else(|| profile.aka.first());
        let credentials = Credentials {
            iccid: profile.iccid.clone(),
            imsi: profile.imsi.clone(),
            key: aka
                .filter(|aka| !aka.key.is_empty())
                .map(|aka| hex::encode(&aka.key)),
            opc: aka
                .filter(|aka| !aka.opc.is_empty())
                .map(|aka| hex::encode(&aka.opc)),
            algorithm_id: aka.and_then(|aka| aka.algorithm_id),
        };
        let files = profile
            .files
            .iter()
            .map(|file: &ProfileFile| EfEntry {
                fid: file.fid_hex.clone(),
                name: file.name.clone(),
                source: file.source.clone(),
                data: file.flattened(),
            })
            .collect();
        Self {
            source: source.to_owned(),
            format: "ts48-saip".to_owned(),
            credentials,
            files,
        }
    }

    pub fn to_json(&self) -> Result<String, EsimError> {
        serde_json::to_string_pretty(self).map_err(|error| EsimError::Structure(error.to_string()))
    }

    pub fn write_json(&self, path: &std::path::Path) -> Result<(), EsimError> {
        std::fs::write(path, self.to_json()?).map_err(EsimError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_defaults_are_empty() {
        let manifest = ProfileManifest::default();
        assert!(manifest.files.is_empty());
        assert!(manifest.credentials.imsi.is_none());
    }
}
