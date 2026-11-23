use std::sync::Mutex;

use aes::Aes128;
use aes::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};

use crate::simulator::{AuthError, Authenticator};

const C: [[u8; 16]; 5] = [
    [0; 16],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8],
];
const R: [u8; 5] = [64, 0, 32, 64, 96];

fn xor(a: &[u8; 16], b: &[u8; 16]) -> [u8; 16] {
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = a[i] ^ b[i];
    }
    out
}

fn encrypt(key: &Aes128, input: &[u8; 16]) -> [u8; 16] {
    let mut block = GenericArray::clone_from_slice(input);
    key.encrypt_block(&mut block);
    let mut out = [0u8; 16];
    out.copy_from_slice(&block);
    out
}

fn rotl(input: &[u8; 16], r: u8) -> [u8; 16] {
    let rot = (r % 128) as usize;
    let byte_shift = rot / 8;
    let bit_shift = rot % 8;
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = input[(i + byte_shift) % 16] << bit_shift;
        if bit_shift != 0 {
            out[i] |= input[(i + byte_shift + 1) % 16] >> (8 - bit_shift);
        }
    }
    out
}

fn u48_from_be(bytes: &[u8; 6]) -> u64 {
    let mut value = 0u64;
    for byte in bytes {
        value = (value << 8) | u64::from(*byte);
    }
    value
}

fn u48_to_be(value: u64) -> [u8; 6] {
    let mut out = [0u8; 6];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = (value >> (40 - 8 * i)) as u8;
    }
    out
}

type AuthTuple = ([u8; 8], [u8; 16], [u8; 16], [u8; 8]);

pub struct MilenageConfig {
    pub k: [u8; 16],
    pub opc: [u8; 16],
    pub sqn: [u8; 6],
}

/// Milenage (3GPP TS 35.206) UMTS/LTE/5G AKA implementation.
pub struct MilenageAuthenticator {
    key: Aes128,
    opc: [u8; 16],
    sqn: Mutex<[u8; 6]>,
}

impl MilenageAuthenticator {
    pub fn new(config: MilenageConfig) -> Self {
        Self {
            key: Aes128::new(GenericArray::from_slice(&config.k)),
            opc: config.opc,
            sqn: Mutex::new(config.sqn),
        }
    }

    /// Derive OPc from OP: `OPc = E_K[OP] XOR OP`.
    pub fn derive_opc(k: &[u8; 16], op: &[u8; 16]) -> [u8; 16] {
        let aes = Aes128::new(GenericArray::from_slice(k));
        xor(&encrypt(&aes, op), op)
    }

    fn temp(&self, rand: &[u8; 16]) -> [u8; 16] {
        encrypt(&self.key, &xor(rand, &self.opc))
    }

    fn out1(&self, rand: &[u8; 16], sqn: &[u8; 6], amf: &[u8; 2]) -> [u8; 16] {
        let mut input = [0u8; 16];
        input[..6].copy_from_slice(sqn);
        input[6..8].copy_from_slice(amf);
        input[8..14].copy_from_slice(sqn);
        input[14..16].copy_from_slice(amf);

        let temp = self.temp(rand);
        let rotated = rotl(&xor(&input, &self.opc), R[0]);
        let enc_input = xor(&temp, &xor(&rotated, &C[0]));
        xor(&encrypt(&self.key, &enc_input), &self.opc)
    }

    fn outi(&self, rand: &[u8; 16], idx: usize) -> [u8; 16] {
        let temp = self.temp(rand);
        let rotated = rotl(&xor(&temp, &self.opc), R[idx]);
        let enc_input = xor(&rotated, &C[idx]);
        xor(&encrypt(&self.key, &enc_input), &self.opc)
    }

    fn ak(&self, rand: &[u8; 16]) -> [u8; 6] {
        let out2 = self.outi(rand, 1);
        let mut ak = [0u8; 6];
        ak.copy_from_slice(&out2[..6]);
        ak
    }

    fn kc(ck: &[u8; 16], ik: &[u8; 16]) -> [u8; 8] {
        let mut kc = [0u8; 8];
        for i in 0..8 {
            kc[i] = ck[i] ^ ck[i + 8] ^ ik[i] ^ ik[i + 8];
        }
        kc
    }

    pub fn authenticate_full(
        &self,
        rand: &[u8; 16],
        autn: &[u8; 16],
    ) -> Result<AuthTuple, AuthError> {
        let ak = self.ak(rand);
        let mut sqn = [0u8; 6];
        for i in 0..6 {
            sqn[i] = autn[i] ^ ak[i];
        }
        let amf = [autn[6], autn[7]];
        let out1 = self.out1(rand, &sqn, &amf);
        if out1[..8] != autn[8..16] {
            return Err(AuthError::InvalidResponse);
        }

        let current = *self.sqn.lock().map_err(|_| AuthError::InvalidResponse)?;
        if u48_from_be(&sqn) < u48_from_be(&current) {
            return Err(AuthError::InvalidResponse);
        }
        *self.sqn.lock().map_err(|_| AuthError::InvalidResponse)? =
            u48_to_be(u48_from_be(&sqn).saturating_add(1).min(0xFFFF_FFFF_FFFF));

        let res = {
            let out2 = self.outi(rand, 1);
            let mut r = [0u8; 8];
            r.copy_from_slice(&out2[8..16]); // f2 = OUT2[8..16]
            r
        };
        let ck = self.outi(rand, 2);
        let ik = self.outi(rand, 3);
        let kc = Self::kc(&ck, &ik);
        Ok((res, ck, ik, kc))
    }
}

impl Authenticator for MilenageAuthenticator {
    fn authenticate(&self, rand: &[u8], autn: &[u8], csim: bool) -> Result<Vec<u8>, AuthError> {
        if csim || rand.len() != 16 || autn.len() != 16 {
            return Err(AuthError::NotConfigured);
        }
        let mut r = [0u8; 16];
        r.copy_from_slice(rand);
        let mut a = [0u8; 16];
        a.copy_from_slice(autn);
        let (res, ck, ik, _kc) = self.authenticate_full(&r, &a)?;

        let mut out = Vec::with_capacity(45);
        out.extend_from_slice(&[0xDB, 0x2B, 0x08]);
        out.extend_from_slice(&res);
        out.extend_from_slice(&[0x10]);
        out.extend_from_slice(&ck);
        out.extend_from_slice(&[0x10]);
        out.extend_from_slice(&ik);
        Ok(out)
    }
}
