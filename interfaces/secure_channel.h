// Lightweight authenticated + encrypted line protocol for the physical-SIM
// bridge. Header-only, no external crypto dependency (NDK has no OpenSSL and
// the on-device server is statically linked).
//
// Threat model: passive observer on the network must not see plaintext APDUs.
// This is NOT a substitute for TLS (no forward secrecy, no replay protection
// beyond the handshake nonce); adequate while the project is unreleased.
//
// Wire format (all lines are NUL-terminated ASCII with a trailing '\n'):
//   client -> server: "HELLO <nonce_hex>\n"        (nonce = 16 random bytes)
//   server -> client: "OK <channel> <tag_hex>\n"   (tag = HMAC-SHA256(key, nonce|channel), 16 bytes)
//   client -> server: verifies tag; on mismatch closes
//   thereafter every payload line is: "<hex(ciphertext)>\n"
//     plaintext lines are the original protocol: "APDU <hex>", "PING", "BYE"
//   server -> client: replies are likewise "<hex(ciphertext)>\n"
//
// Cipher: ChaCha20 (RFC 8439) with key = SHA256(password), nonce = 12 bytes
// derived as: first 8 bytes from handshake nonce, last 4 = message counter
// (big-endian). Both sides keep a counter that increments per message.
// Authentication of each message is implicit: ChaCha20 is a stream cipher and
// the shared key was verified at HELLO. For extra integrity we append an 8-byte
// HMAC tag to each plaintext before encryption; receivers verify and drop on
// mismatch.

#ifndef SOFTSIM_SECURE_CHANNEL_H
#define SOFTSIM_SECURE_CHANNEL_H

#include <cstdint>
#include <cstddef>
#include <cstring>
#include <string>
#include <vector>

namespace secure_channel {

// ---------------- SHA-256 ----------------
class Sha256 {
public:
    Sha256() { reset(); }
    void reset() {
        h_[0]=0x6a09e667; h_[1]=0xbb67ae85; h_[2]=0x3c6ef372; h_[3]=0xa54ff53a;
        h_[4]=0x510e527f; h_[5]=0x9b05688c; h_[6]=0x1f83d9ab; h_[7]=0x5be0cd19;
        len_ = 0; bufLen_ = 0;
    }
    void update(const void *data, size_t n) {
        const uint8_t *p = static_cast<const uint8_t *>(data);
        len_ += n;
        while (n) {
            size_t take = 64 - bufLen_;
            if (take > n) take = n;
            std::memcpy(buf_ + bufLen_, p, take);
            bufLen_ += take; p += take; n -= take;
            if (bufLen_ == 64) { block(buf_); bufLen_ = 0; }
        }
    }
    void finish(uint8_t out[32]) {
        uint64_t bits = len_ * 8;
        uint8_t pad = 0x80;
        update(&pad, 1);
        uint8_t zero = 0;
        while (bufLen_ != 56) update(&zero, 1);
        uint8_t tail[8];
        for (int i = 0; i < 8; ++i) tail[i] = static_cast<uint8_t>(bits >> (56 - 8 * i));
        update(tail, 8);
        for (int i = 0; i < 8; ++i) {
            out[4*i  ] = static_cast<uint8_t>(h_[i] >> 24);
            out[4*i+1] = static_cast<uint8_t>(h_[i] >> 16);
            out[4*i+2] = static_cast<uint8_t>(h_[i] >> 8);
            out[4*i+3] = static_cast<uint8_t>(h_[i]);
        }
    }
private:
    static uint32_t rotr(uint32_t x, int b) { return (x >> b) | (x << (32 - b)); }
    void block(const uint8_t b[64]) {
        static const uint32_t K[64] = {
            0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
            0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
            0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
            0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
            0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
            0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
            0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
            0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2};
        uint32_t w[64];
        for (int i = 0; i < 16; ++i)
            w[i] = (uint32_t(b[4*i])<<24) | (uint32_t(b[4*i+1])<<16) |
                   (uint32_t(b[4*i+2])<<8) | uint32_t(b[4*i+3]);
        for (int i = 16; i < 64; ++i) {
            uint32_t s0 = rotr(w[i-15],7) ^ rotr(w[i-15],18) ^ (w[i-15] >> 3);
            uint32_t s1 = rotr(w[i-2],17) ^ rotr(w[i-2],19) ^ (w[i-2] >> 10);
            w[i] = w[i-16] + s0 + w[i-7] + s1;
        }
        uint32_t a=h_[0],bb=h_[1],c=h_[2],d=h_[3],e=h_[4],f=h_[5],g=h_[6],hh=h_[7];
        for (int i = 0; i < 64; ++i) {
            uint32_t S1 = rotr(e,6)^rotr(e,11)^rotr(e,25);
            uint32_t ch = (e & f) ^ (~e & g);
            uint32_t t1 = hh + S1 + ch + K[i] + w[i];
            uint32_t S0 = rotr(a,2)^rotr(a,13)^rotr(a,22);
            uint32_t maj = (a & bb) ^ (a & c) ^ (bb & c);
            uint32_t t2 = S0 + maj;
            hh=g; g=f; f=e; e=d+t1; d=c; c=bb; bb=a; a=t1+t2;
        }
        h_[0]+=a; h_[1]+=bb; h_[2]+=c; h_[3]+=d; h_[4]+=e; h_[5]+=f; h_[6]+=g; h_[7]+=hh;
    }
    uint32_t h_[8]; uint64_t len_; uint8_t buf_[64]; size_t bufLen_;
};

inline void sha256(const void *data, size_t n, uint8_t out[32]) {
    Sha256 s; s.update(data, n); s.finish(out);
}
inline std::string hex(const uint8_t *p, size_t n) {
    static const char *h = "0123456789abcdef";
    std::string s; s.reserve(n*2);
    for (size_t i = 0; i < n; ++i) { s.push_back(h[p[i]>>4]); s.push_back(h[p[i]&15]); }
    return s;
}
inline bool unhex(const std::string &in, std::vector<uint8_t> &out) {
    out.clear();
    if (in.size() % 2) return false;
    out.reserve(in.size()/2);
    auto nib = [](char c)->int {
        if (c>='0'&&c<='9') return c-'0';
        if (c>='a'&&c<='f') return c-'a'+10;
        if (c>='A'&&c<='F') return c-'A'+10;
        return -1;
    };
    for (size_t i = 0; i < in.size(); i += 2) {
        int a = nib(in[i]), b = nib(in[i+1]);
        if (a < 0 || b < 0) return false;
        out.push_back(static_cast<uint8_t>((a<<4)|b));
    }
    return true;
}

// ---------------- HMAC-SHA256 ----------------
inline void hmac_sha256(const uint8_t *key, size_t keyLen,
                        const uint8_t *msg, size_t msgLen, uint8_t out[32]) {
    uint8_t k[64] = {0};
    if (keyLen > 64) sha256(key, keyLen, k);
    else std::memcpy(k, key, keyLen);
    uint8_t ipad[64], opad[64];
    for (int i = 0; i < 64; ++i) { ipad[i] = k[i] ^ 0x36; opad[i] = k[i] ^ 0x5c; }
    Sha256 inner; inner.update(ipad, 64); inner.update(msg, msgLen);
    uint8_t ih[32]; inner.finish(ih);
    Sha256 outer; outer.update(opad, 64); outer.update(ih, 32); outer.finish(out);
}

// ---------------- ChaCha20 (RFC 8439) ----------------
inline uint32_t rotl32(uint32_t x, int n) { return (x << n) | (x >> (32 - n)); }
inline void chacha20_block(const uint8_t key[32], uint32_t counter,
                           const uint8_t nonce[12], uint8_t out[64]) {
    static const char sigma[] = "expand 32-byte k";
    uint32_t st[16];
    st[0]=uint32_t(sigma[0])|(uint32_t(sigma[1])<<8)|(uint32_t(sigma[2])<<16)|(uint32_t(sigma[3])<<24);
    st[1]=uint32_t(sigma[4])|(uint32_t(sigma[5])<<8)|(uint32_t(sigma[6])<<16)|(uint32_t(sigma[7])<<24);
    st[2]=uint32_t(sigma[8])|(uint32_t(sigma[9])<<8)|(uint32_t(sigma[10])<<16)|(uint32_t(sigma[11])<<24);
    st[3]=uint32_t(sigma[12])|(uint32_t(sigma[13])<<8)|(uint32_t(sigma[14])<<16)|(uint32_t(sigma[15])<<24);
    for (int i = 0; i < 8; ++i) st[4+i] = (uint32_t(key[4*i])|(uint32_t(key[4*i+1])<<8)|
                                            (uint32_t(key[4*i+2])<<16)|(uint32_t(key[4*i+3])<<24));
    st[12] = counter;
    for (int i = 0; i < 3; ++i) st[13+i] = (uint32_t(nonce[4*i])|(uint32_t(nonce[4*i+1])<<8)|
                                            (uint32_t(nonce[4*i+2])<<16)|(uint32_t(nonce[4*i+3])<<24));
    uint32_t x[16]; std::memcpy(x, st, sizeof(x));
    #define QR(a,b,c,d) do { \
        x[a]+=x[b]; x[d]^=x[a]; x[d]=rotl32(x[d],16); \
        x[c]+=x[d]; x[b]^=x[c]; x[b]=rotl32(x[b],12); \
        x[a]+=x[b]; x[d]^=x[a]; x[d]=rotl32(x[d],8);  \
        x[c]+=x[d]; x[b]^=x[c]; x[b]=rotl32(x[b],7);  } while(0)
    for (int r = 0; r < 10; ++r) {
        QR(0,4,8,12); QR(1,5,9,13); QR(2,6,10,14); QR(3,7,11,15);
        QR(0,5,10,15); QR(1,6,11,12); QR(2,7,8,13); QR(3,4,9,14);
    }
    #undef QR
    for (int i = 0; i < 16; ++i) {
        uint32_t v = x[i] + st[i];
        out[4*i  ] = static_cast<uint8_t>(v);
        out[4*i+1] = static_cast<uint8_t>(v >> 8);
        out[4*i+2] = static_cast<uint8_t>(v >> 16);
        out[4*i+3] = static_cast<uint8_t>(v >> 24);
    }
}
inline void chacha20_xor(const uint8_t key[32], uint32_t counter,
                         const uint8_t nonce[12], const uint8_t *in, size_t n, uint8_t *out) {
    uint8_t block[64];
    size_t off = 0;
    while (off < n) {
        chacha20_block(key, counter++, nonce, block);
        size_t take = n - off < 64 ? n - off : 64;
        for (size_t i = 0; i < take; ++i) out[off+i] = in[off+i] ^ block[i];
        off += take;
    }
}

// ---------------- Session ----------------
class Session {
public:
    // password -> SHA256 -> key; handshakeNonce is the 16-byte HELLO nonce.
    Session(const std::string &password, const uint8_t nonce[16]) {
        sha256(password.data(), password.size(), key_);
        std::memcpy(nonce_, nonce, 12);
        txCounter_ = 1;  // 0 reserved for handshake tag
        rxCounter_ = 1;
    }
    // HMAC tag for HELLO verification: HMAC(key, nonce[16] | "softsim-v1")
    void helloTag(const uint8_t nonce[16], uint8_t out[32]) const {
        uint8_t msg[16 + 10];  // "softsim-v1" is 10 bytes (exclude NUL)
        std::memcpy(msg, nonce, 16);
        std::memcpy(msg + 16, "softsim-v1", 10);
        hmac_sha256(key_, 32, msg, sizeof(msg), out);
    }
    bool verifyHelloTag(const uint8_t nonce[16], const uint8_t tag[32]) const {
        uint8_t expect[32]; helloTag(nonce, expect);
        uint8_t diff = 0;
        for (int i = 0; i < 32; ++i) diff |= expect[i] ^ tag[i];
        return diff == 0;
    }
    // Encrypt one plaintext line (without trailing \n). Returns hex ciphertext
    // with an 8-byte HMAC prefix embedded in the plaintext.
    std::string seal(const std::string &plain) {
        std::vector<uint8_t> pt(plain.begin(), plain.end());
        uint8_t tag[32], msgTag[8];
        hmac_sha256(key_, 32, pt.data(), pt.size(), tag);
        std::memcpy(msgTag, tag, 8);
        pt.insert(pt.begin(), msgTag, msgTag + 8);
        std::vector<uint8_t> ct(pt.size());
        uint8_t n[12]; std::memcpy(n, nonce_, 12);
        // 4-byte big-endian counter in nonce tail.
        uint32_t c = txCounter_++;
        n[8] = static_cast<uint8_t>(c >> 24); n[9] = static_cast<uint8_t>(c >> 16);
        n[10] = static_cast<uint8_t>(c >> 8);  n[11] = static_cast<uint8_t>(c);
        chacha20_xor(key_, 0, n, pt.data(), pt.size(), ct.data());
        return hex(ct.data(), ct.size());
    }
    // Reverse of seal(). Returns false on bad HMAC or malformed input.
    bool open(const std::string &cipherHex, std::string &plain) {
        std::vector<uint8_t> ct;
        if (!unhex(cipherHex, ct) || ct.size() < 8) return false;
        uint8_t n[12]; std::memcpy(n, nonce_, 12);
        uint32_t c = rxCounter_++;
        n[8] = static_cast<uint8_t>(c >> 24); n[9] = static_cast<uint8_t>(c >> 16);
        n[10] = static_cast<uint8_t>(c >> 8);  n[11] = static_cast<uint8_t>(c);
        std::vector<uint8_t> pt(ct.size());
        chacha20_xor(key_, 0, n, ct.data(), ct.size(), pt.data());
        uint8_t tag[32];
        hmac_sha256(key_, 32, pt.data() + 8, pt.size() - 8, tag);
        for (int i = 0; i < 8; ++i) if (tag[i] != pt[i]) return false;
        plain.assign(reinterpret_cast<const char *>(pt.data() + 8), pt.size() - 8);
        return true;
    }
private:
    uint8_t key_[32];
    uint8_t nonce_[12];
    uint32_t txCounter_;
    uint32_t rxCounter_;
};

} // namespace secure_channel
#endif
