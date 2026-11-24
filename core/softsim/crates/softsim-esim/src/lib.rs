//! eSIM on vSIM: RSP profile parsing and software eUICC helpers.
//!
//! This crate is deliberately independent of `softsim-core`: it produces
//! normalised profile manifests that a future eSIM backend can feed into the
//! USIM file set, and provides ES10x APDU building blocks for a soft eUICC.

pub mod activation;
pub mod ber;
pub mod error;
pub mod euicc;
pub mod manifest;
pub mod saip;

pub use activation::ActivationCode;
pub use error::EsimError;
pub use euicc::{ApduResponse, EuiccCard};
pub use manifest::ProfileManifest;
pub use saip::{SaipProfile, parse_profile};

use std::path::Path;

/// Parse a JSON manifest previously produced by `esim-cli manifest`.
pub fn parse_manifest_json(json: &str) -> Result<ProfileManifest, EsimError> {
    serde_json::from_str(json).map_err(|error| EsimError::Structure(error.to_string()))
}

/// Parse a DER profile file into a normalised manifest.
pub fn load_manifest(path: &Path) -> Result<ProfileManifest, EsimError> {
    let bytes = std::fs::read(path)?;
    let profile = parse_profile(&bytes)?;
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("profile");
    Ok(ProfileManifest::from_saip(&profile, name))
}
