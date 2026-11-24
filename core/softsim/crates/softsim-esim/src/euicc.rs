//! SGP.22 ES10x eUICC APDU helpers for a software eUICC.
//!
//! The transport is an injected APDU closure, so the same code can drive a
//! real card (PC/SC, QMI, UIM Remote) or the softsim-core USIM stack. Command
//! layout follows lpac: ES10x requests are STORE DATA (`80 E2`) to the ISD-R
//! on a logical channel, with `80 C0` GET RESPONSE chaining.

use crate::error::EsimError;

pub const ISD_R_AID: &[u8] = &[
    0xa0, 0x00, 0x00, 0x05, 0x59, 0x10, 0x10, 0xff, 0xff, 0xff, 0xff, 0x89, 0x00, 0x00, 0x01, 0x00,
];
pub const ECASD_AID: &[u8] = &[
    0xa0, 0x00, 0x00, 0x05, 0x59, 0x10, 0x10, 0xff, 0xff, 0xff, 0xff, 0x89, 0x00, 0x00, 0x02, 0x00,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApduResponse {
    pub data: Vec<u8>,
    pub sw1: u8,
    pub sw2: u8,
}

impl ApduResponse {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, EsimError> {
        if bytes.len() < 2 {
            return Err(EsimError::Truncated("APDU status word"));
        }
        let (data, status) = bytes.split_at(bytes.len() - 2);
        Ok(Self {
            data: data.to_vec(),
            sw1: status[0],
            sw2: status[1],
        })
    }

    pub fn is_ok(&self) -> bool {
        self.sw1 == 0x90 && self.sw2 == 0x00
    }

    pub fn more_data(&self) -> bool {
        self.sw1 == 0x61
    }

    pub fn warning(&self) -> bool {
        self.sw1 == 0x62 || self.sw1 == 0x63
    }
}

/// Drive eUICC APDUs through an injected transport.
pub struct EuiccCard<F> {
    transport: F,
    channel: u8,
}

impl<F> EuiccCard<F>
where
    F: FnMut(&[u8]) -> Result<Vec<u8>, EsimError>,
{
    pub fn new(transport: F) -> Self {
        Self {
            transport,
            channel: 0,
        }
    }

    pub fn with_channel(transport: F, channel: u8) -> Self {
        Self { transport, channel }
    }

    pub fn channel(&self) -> u8 {
        self.channel
    }

    fn cla(&self) -> u8 {
        0x80 | (self.channel & 0x0f)
    }

    fn transmit(&mut self, apdu: &[u8]) -> Result<ApduResponse, EsimError> {
        let response = (self.transport)(apdu)?;
        ApduResponse::from_bytes(&response)
    }

    /// Transmit and follow 61xx GET RESPONSE until the final status word.
    fn transmit_chained(&mut self, apdu: &[u8]) -> Result<ApduResponse, EsimError> {
        let mut first = self.transmit(apdu)?;
        if !first.more_data() {
            return Ok(first);
        }
        let mut all = std::mem::take(&mut first.data);
        loop {
            let expected = first.sw2 as usize;
            let get_response = [self.cla(), 0xc0, 0x00, 0x00, expected as u8];
            let next = self.transmit(&get_response)?;
            all.extend_from_slice(&next.data);
            if !next.more_data() {
                return Ok(ApduResponse {
                    data: all,
                    sw1: next.sw1,
                    sw2: next.sw2,
                });
            }
            first = next;
        }
    }

    /// SELECT the ISD-R (basic channel or the configured logical channel).
    pub fn select_isdr(&mut self) -> Result<ApduResponse, EsimError> {
        self.select_aid(ISD_R_AID)
    }

    pub fn select_aid(&mut self, aid: &[u8]) -> Result<ApduResponse, EsimError> {
        let mut apdu = vec![self.cla(), 0xa4, 0x04, 0x00, aid.len() as u8];
        apdu.extend_from_slice(aid);
        apdu.push(0x00);
        self.transmit_chained(&apdu)
    }

    /// GET DATA for EID (tag 9E) on the selected ISD-R.
    pub fn get_eid(&mut self) -> Result<Vec<u8>, EsimError> {
        let apdu = [self.cla(), 0xca, 0x00, 0x9e, 0x00];
        let response = self.transmit_chained(&apdu)?;
        if !response.is_ok() {
            return Err(EsimError::Structure(format!(
                "GET DATA EID failed: {:02x}{:02x}",
                response.sw1, response.sw2
            )));
        }
        Ok(response.data)
    }

    /// Open a logical channel selecting an AID; returns the channel number.
    pub fn open_logical_channel(&mut self, aid: &[u8]) -> Result<u8, EsimError> {
        let mut apdu = vec![0x00, 0x70, 0x00, 0x00, aid.len() as u8];
        apdu.extend_from_slice(aid);
        apdu.push(0x00);
        let response = self.transmit(&apdu)?;
        if !response.is_ok() || response.data.len() != 1 {
            return Err(EsimError::Structure(format!(
                "MANAGE CHANNEL OPEN failed: {:02x}{:02x}",
                response.sw1, response.sw2
            )));
        }
        self.channel = response.data[0];
        Ok(self.channel)
    }

    pub fn close_logical_channel(&mut self, channel: u8) -> Result<(), EsimError> {
        let apdu = [0x00, 0x70, 0x80, channel, 0x00];
        let response = self.transmit(&apdu)?;
        if !response.is_ok() {
            return Err(EsimError::Structure(format!(
                "MANAGE CHANNEL CLOSE failed: {:02x}{:02x}",
                response.sw1, response.sw2
            )));
        }
        Ok(())
    }

    /// Send a raw ES10x DER request (including its tag/length) via STORE DATA.
    /// Requests longer than 255 bytes are segmented with P1=0x11 (continue)
    /// and P2 as the request sequence number, matching lpac's `es10x_command`.
    pub fn es10x(&mut self, request_der: &[u8]) -> Result<ApduResponse, EsimError> {
        let chunks: Vec<&[u8]> = request_der.chunks(255).collect();
        let total = chunks.len();
        let mut response = ApduResponse {
            data: Vec::new(),
            sw1: 0x90,
            sw2: 0x00,
        };
        for (sequence, chunk) in chunks.iter().enumerate() {
            let p1 = if sequence + 1 == total { 0x91 } else { 0x11 };
            let mut apdu = vec![self.cla(), 0xe2, p1, sequence as u8, chunk.len() as u8];
            apdu.extend_from_slice(chunk);
            apdu.push(0x00);
            response = self.transmit_chained(&apdu)?;
            if !response.is_ok() {
                return Ok(response);
            }
        }
        Ok(response)
    }

    /// ES10b GetEuiccInfo1 (BF20) / GetEuiccInfo2 (BF22).
    pub fn get_euicc_info(&mut self, tag: u16) -> Result<Vec<u8>, EsimError> {
        let request = [(tag >> 8) as u8, tag as u8, 0x00];
        let response = self.es10x(&request)?;
        if !response.is_ok() {
            return Err(EsimError::Structure(format!(
                "GetEuiccInfo {tag:04x} failed: {:02x}{:02x}",
                response.sw1, response.sw2
            )));
        }
        Ok(response.data)
    }
}

/// Build a minimal BER TLV with a two-byte tag and no value.
pub fn empty_der_request(tag: u16) -> Vec<u8> {
    vec![(tag >> 8) as u8, tag as u8, 0x00]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_select_isdr_apdu() {
        let mut sent = Vec::new();
        let mut card = EuiccCard::new(|apdu: &[u8]| {
            sent.extend_from_slice(apdu);
            Ok(vec![0x90, 0x00])
        });
        assert!(card.select_isdr().unwrap().is_ok());
        assert_eq!(sent[0], 0x80);
        assert_eq!(sent[1], 0xa4);
        assert_eq!(sent[4], 16);
        assert_eq!(&sent[5..21], ISD_R_AID);
    }

    #[test]
    fn follows_get_response() {
        let mut calls = 0;
        let mut card = EuiccCard::new(|apdu: &[u8]| {
            calls += 1;
            if calls == 1 {
                return Ok(vec![0x01, 0x02, 0x61, 0x02]);
            }
            assert_eq!(apdu[1], 0xc0);
            Ok(vec![0x03, 0x04, 0x90, 0x00])
        });
        let response = card.get_eid().unwrap();
        assert_eq!(response, vec![1, 2, 3, 4]);
    }
}
