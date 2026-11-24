//! Rust port of `interfaces/secure_channel.h`.
//!
//! Wire compatibility with the C++ server is required: HMAC-SHA256 key and
//! handshake tag, ChaCha20 with the 16-byte nonce split into 8 fixed bytes and
//! a 4-byte big-endian message counter, and an 8-byte HMAC prefix per frame.

use chacha20::cipher::{KeyIvInit, StreamCipher};
use chacha20::{ChaCha20, Key, Nonce};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(message);
    mac.finalize().into_bytes().into()
}

pub struct Session {
    key: [u8; 32],
    nonce_prefix: [u8; 8],
    tx_counter: u32,
    rx_counter: u32,
}

impl Session {
    pub fn new(password: &str, nonce: &[u8; 16]) -> Self {
        let key: [u8; 32] = Sha256::digest(password.as_bytes()).into();
        let mut nonce_prefix = [0_u8; 8];
        nonce_prefix.copy_from_slice(&nonce[..8]);
        Self {
            key,
            nonce_prefix,
            tx_counter: 1,
            rx_counter: 1,
        }
    }

    /// Tag sent in `HELLO <nonce> <tag>` so the server can verify the password.
    pub fn hello_tag(&self, nonce: &[u8; 16]) -> [u8; 32] {
        let mut message = [0_u8; 26];
        message[..16].copy_from_slice(nonce);
        message[16..].copy_from_slice(b"softsim-v1");
        hmac_sha256(&self.key, &message)
    }

    fn nonce(&self, counter: u32) -> [u8; 12] {
        let mut nonce = [0_u8; 12];
        nonce[..8].copy_from_slice(&self.nonce_prefix);
        nonce[8..].copy_from_slice(&counter.to_be_bytes());
        nonce
    }

    /// Encrypt one plaintext line, returning raw ciphertext bytes.
    pub fn seal(&mut self, plain: &[u8]) -> Vec<u8> {
        let tag = hmac_sha256(&self.key, plain);
        let mut data = Vec::with_capacity(8 + plain.len());
        data.extend_from_slice(&tag[..8]);
        data.extend_from_slice(plain);

        let counter = self.tx_counter;
        self.tx_counter = self.tx_counter.wrapping_add(1);
        let nonce = self.nonce(counter);
        ChaCha20::new(Key::from_slice(&self.key), Nonce::from_slice(&nonce))
            .apply_keystream(&mut data);
        data
    }

    /// Decrypt one frame and verify its authentication prefix.
    pub fn open(&mut self, cipher: &[u8]) -> Option<Vec<u8>> {
        if cipher.len() < 8 {
            return None;
        }
        let counter = self.rx_counter;
        self.rx_counter = self.rx_counter.wrapping_add(1);
        let nonce = self.nonce(counter);

        let mut data = cipher.to_vec();
        ChaCha20::new(Key::from_slice(&self.key), Nonce::from_slice(&nonce))
            .apply_keystream(&mut data);

        let expected = hmac_sha256(&self.key, &data[8..]);
        let mut diff = 0_u8;
        for i in 0..8 {
            diff |= expected[i] ^ data[i];
        }
        if diff != 0 {
            return None;
        }
        Some(data[8..].to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_roundtrip() {
        let nonce = [0x11_u8; 16];
        let mut client = Session::new("secret", &nonce);
        let mut server = Session::new("secret", &nonce);
        assert_eq!(client.hello_tag(&nonce), server.hello_tag(&nonce));

        for plain in [b"APDU 00A4020002" as &[u8], b"RSP 9000"] {
            let frame = client.seal(plain);
            assert_eq!(server.open(&frame).unwrap(), plain);
        }
    }

    /// Vectors produced by the C++ `secure_channel::Session` header so the
    /// Rust client stays wire-compatible with the existing bridge server.
    #[test]
    fn matches_cpp_session() {
        let mut nonce = [0_u8; 16];
        for (i, byte) in nonce.iter_mut().enumerate() {
            *byte = i as u8;
        }
        let mut session = Session::new("secret", &nonce);

        assert_eq!(
            hex::encode(session.hello_tag(&nonce)),
            "633ad1929cfe6ead1ee88fa16c8fcdd8f6740a6c343f2226b3a29d407dca4a21"
        );
        assert_eq!(
            hex::encode(session.seal(b"APDU 00A4020002")),
            "b007fa27c185dcaa4df99f64f4c0c01f59cb54fb068a9a"
        );
        assert_eq!(
            hex::encode(session.seal(b"PING")),
            "69604f83ca68152c4d1862a3"
        );
    }
}
