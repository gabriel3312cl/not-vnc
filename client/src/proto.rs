//! Handshake y cifrado. Formato en docs/protocol.md.
use chacha20poly1305::{aead::{Aead, KeyInit, Payload}, ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use x25519_dalek::{EphemeralSecret, PublicKey};

pub const PORT: u16 = 47800;
const MAGIC: &[u8; 5] = b"NVNC1";
type HmacSha = Hmac<Sha256>;

pub struct Hello { secret: EphemeralSecret, cpub: [u8; 32], pub packet: Vec<u8> }
pub struct Keys { pub tx: ChaCha20Poly1305, pub rx: ChaCha20Poly1305 }

fn mac(psk: &[u8; 32], parts: &[&[u8]]) -> HmacSha {
    let mut m = <HmacSha as Mac>::new_from_slice(psk).unwrap();
    parts.iter().for_each(|p| m.update(p));
    m
}

impl Hello {
    pub fn new(psk: &[u8; 32]) -> Self {
        let secret = EphemeralSecret::random();
        let cpub = PublicKey::from(&secret).to_bytes();
        let mut packet = vec![1];
        packet.extend_from_slice(MAGIC);
        packet.extend_from_slice(&cpub);
        let tag = mac(psk, &[b"c", &packet]).finalize().into_bytes();
        packet.extend_from_slice(&tag);
        Hello { secret, cpub, packet }
    }
    pub fn verify(&self, psk: &[u8; 32], d: &[u8]) -> bool {
        d.len() == 70 && d[0] == 2 && &d[1..6] == MAGIC
            && mac(psk, &[b"s", &d[..38], &self.cpub]).verify_slice(&d[38..]).is_ok()
    }
    /// `d` ya validado con `verify`.
    pub fn finish(self, psk: &[u8; 32], d: &[u8]) -> Keys {
        let spub: [u8; 32] = d[6..38].try_into().unwrap();
        let dh = self.secret.diffie_hellman(&PublicKey::from(spub));
        let mut okm = [0u8; 64];
        let info = [b"not-vnc v1".as_slice(), &self.cpub, &spub].concat();
        Hkdf::<Sha256>::new(Some(psk), dh.as_bytes()).expand(&info, &mut okm).unwrap();
        Keys {
            tx: ChaCha20Poly1305::new(Key::from_slice(&okm[..32])),
            rx: ChaCha20Poly1305::new(Key::from_slice(&okm[32..])),
        }
    }
}

fn nonce(c: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&c.to_le_bytes());
    n.into()
}

pub fn seal(key: &ChaCha20Poly1305, counter: u64, plain: &[u8]) -> Vec<u8> {
    let mut out = vec![3];
    out.extend_from_slice(&counter.to_le_bytes());
    let c = key.encrypt(&nonce(counter), Payload { msg: plain, aad: &out }).unwrap();
    out.extend_from_slice(&c);
    out
}

pub fn open(key: &ChaCha20Poly1305, d: &[u8]) -> Option<Vec<u8>> {
    if d.len() < 26 || d[0] != 4 { return None; }
    let c = u64::from_le_bytes(d[1..9].try_into().ok()?);
    key.decrypt(&nonce(c), Payload { msg: &d[9..], aad: &d[..9] }).ok()
}

pub fn parse_key(s: &str) -> Option<[u8; 32]> {
    let s = s.trim().trim_start_matches('\u{feff}');
    if s.len() != 64 || !s.is_ascii() { return None; }
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() { *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?; }
    Some(k)
}
