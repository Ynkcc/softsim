//! Adapter around the `simrs` SIM/USIM protocol stack.
//!
//! `softsim-core` keeps its opaque session + UIM Remote surface; this module
//! owns only the card emulation itself (MF/DF/EF tree, SELECT/READ/PIN/AKA).

use simrs_card_api::{AtrBytes, SimEvent, SimResponse};
use simrs_gsm::{GsmApp, SubscriberKey as GsmSubscriberKey};
use simrs_milenage::{MilenageParams, OperatorVariant, SubscriberKey};
use simrs_sim::Sim;
use simrs_usim::UsimApp;

use crate::runtime_profile::{EfPatch, RuntimeProfile};
use crate::simulator::golden_profile::{
    GOLDEN_ADF_TABLE, GOLDEN_FCP_TEMPLATES, GOLDEN_ICCID, GOLDEN_IMSI, GOLDEN_MF,
};

pub type SimrsSim = Sim<MilenageParams, 256>;

pub struct SimrsCard {
    sim: SimrsSim,
}

impl SimrsCard {
    /// Build a full GSM + USIM card with the physical-card golden profile.
    ///
    /// `ki` is the GSM COMP128 key, `k`/`opc` are the USIM Milenage credentials.
    pub fn new(ki: [u8; 16], k: [u8; 16], opc: [u8; 16], atr: &[u8]) -> Self {
        Self::with_credentials(ki, k, opc, atr, &GOLDEN_IMSI, &GOLDEN_ICCID)
    }

    /// Build a card from the generated golden filesystem tree and provision
    /// credentials. SELECT/READ are answered by simrs from file state; the
    /// original FCP bytes are installed as an override so TLVs such as the
    /// carrier's `C6` PIN template and `8B` path survive byte-for-byte.
    pub fn with_credentials(
        ki: [u8; 16],
        k: [u8; 16],
        opc: [u8; 16],
        atr: &[u8],
        imsi: &[u8],
        iccid: &[u8],
    ) -> Self {
        let atr = AtrBytes::from_slice(atr).expect("ATR must be at most 33 bytes");
        let mil = MilenageParams::with_defaults(
            SubscriberKey::classify(k),
            OperatorVariant::operator_cipher(opc),
        );
        // GSM uses its own reference tree; the previous code passed the USIM
        // REFERENCE_MF here by mistake.
        let gsm = GsmApp::new(
            &simrs_gsm::profile::REFERENCE_MF_GSM,
            GsmSubscriberKey::classify(ki),
        );
        let mut usim = UsimApp::new(&GOLDEN_MF, &GOLDEN_ADF_TABLE, mil);
        usim.set_fcp_overrides(GOLDEN_FCP_TEMPLATES);
        // Physical card in the golden trace allocates logical channel 2 first.
        usim.set_first_auto_channel(2);

        // Only credentials are injected at runtime; file structure and other
        // contents come from the generated golden profile.
        let fid_imsi = simrs_fs::Fid::new(0x6F07);
        let fid_iccid = simrs_fs::Fid::new(0x2FE2);
        if imsi.len() <= 9 {
            let mut buf = [0u8; 9];
            buf[..imsi.len()].copy_from_slice(imsi);
            let _ = usim.patch_ef(fid_imsi, &buf[..imsi.len()]);
        }
        if iccid.len() <= 10 {
            let _ = usim.patch_ef(fid_iccid, iccid);
        }
        Self {
            sim: Sim::<MilenageParams, 256>::new(atr, gsm, usim),
        }
    }

    /// Build a card from a runtime eSIM profile. The golden tree supplies the
    /// modem-validated structure and FCP templates; profile EF contents are
    /// patched by FID. Patches that do not fit a template EF are recorded in
    /// `profile.skipped` for diagnostics.
    pub fn with_runtime_profile(profile: &mut RuntimeProfile) -> Self {
        let atr = AtrBytes::from_slice(&profile.atr).expect("ATR must be at most 33 bytes");
        let mil = MilenageParams::with_defaults(
            SubscriberKey::classify(profile.k),
            OperatorVariant::operator_cipher(profile.opc),
        );
        let gsm = GsmApp::new(
            &simrs_gsm::profile::REFERENCE_MF_GSM,
            GsmSubscriberKey::classify(profile.ki),
        );
        let mut usim = UsimApp::new(&GOLDEN_MF, &GOLDEN_ADF_TABLE, mil);
        usim.set_fcp_overrides(GOLDEN_FCP_TEMPLATES);
        usim.set_first_auto_channel(2);

        profile.skipped.clear();
        if !profile.imsi.is_empty() {
            let _ = usim.patch_ef(simrs_fs::Fid::new(0x6F07), &profile.imsi);
        }
        if !profile.iccid.is_empty() {
            let _ = usim.patch_ef(simrs_fs::Fid::new(0x2FE2), &profile.iccid);
        }
        for patch in &profile.patches {
            let (fid, result) = match patch {
                EfPatch::Transparent { fid, data } => {
                    (*fid, usim.patch_ef(simrs_fs::Fid::new(*fid), data))
                }
                EfPatch::Record { fid, record, data } => (
                    *fid,
                    usim.patch_ef_record(simrs_fs::Fid::new(*fid), *record, data),
                ),
            };
            if result.is_err() {
                profile.skipped.push(fid);
            }
        }
        Self {
            sim: Sim::<MilenageParams, 256>::new(atr, gsm, usim),
        }
    }

    /// Power on / cold reset. Returns the ATR produced by simrs.
    pub fn reset(&mut self) -> Vec<u8> {
        match self.sim.process(SimEvent::PowerOn) {
            SimResponse::Atr(atr) => atr.to_vec(),
            _ => Vec::new(),
        }
    }

    /// Process one command APDU, returning `data || SW1 || SW2`.
    pub fn transmit(&mut self, command: &[u8]) -> Vec<u8> {
        match self.sim.process(SimEvent::Apdu(command)) {
            SimResponse::Apdu { data, sw } => {
                let mut out = Vec::with_capacity(data.len() + 2);
                out.extend_from_slice(data);
                out.extend_from_slice(&sw.to_bytes());
                out
            }
            _ => vec![0x6F, 0x00],
        }
    }
}
