//! Steganographic carrier engines (`SPEC.md` Section 5).
//!
//! Every engine carries an opaque byte payload (an encrypted wire frame) as:
//! `LEN [32 bits, XOR-whitened by the keyed stream] || PAYLOAD [LEN bytes]`.
//! Embedding positions and whitening come from a ChaCha20 stream seeded with
//! `HMAC-SHA256(stego_key, mode_tag || carrier_dimensions)`.

use alloc::vec::Vec;
use core::fmt;

use chacha20::cipher::{KeyIvInit, StreamCipher};
use chacha20::ChaCha20;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::crypto::{derive_key, CryptoError, DerivedKey, KdfProfile};

pub mod dsss;
pub mod lsb;
pub mod qim;

/// Fixed domain-separation salt for the per-session stego traversal key.
const STEGO_KEY_SALT: &[u8; 16] = b"pad-key-v2\0\0\0\0\0\0";

/// Bits used by the whitened length prefix.
pub(crate) const LEN_BITS: usize = 32;

/// Errors produced by carrier embedding / extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StegoError {
    /// Payload needs more bits than the carrier can safely hold.
    CapacityExceeded { needed_bits: usize, available_bits: usize },
    /// Carrier buffer does not match its declared dimensions / format.
    InvalidCarrier,
    /// No payload under this key (length prefix out of range).
    NotFound,
    Crypto(CryptoError),
}

impl From<CryptoError> for StegoError {
    fn from(e: CryptoError) -> Self {
        Self::Crypto(e)
    }
}

impl fmt::Display for StegoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CapacityExceeded { needed_bits, available_bits } => write!(
                f,
                "payload needs {needed_bits} bits but carrier safely holds {available_bits}"
            ),
            Self::InvalidCarrier => write!(f, "carrier buffer does not match its dimensions"),
            Self::NotFound => write!(f, "no payload found under this key"),
            Self::Crypto(e) => write!(f, "{e}"),
        }
    }
}

/// Derives the per-session stego traversal key: `Argon2id(passphrase, fixed salt)`.
/// Using Argon2id output (not the raw passphrase) as the HMAC key keeps passphrase
/// guessing against carrier positions as expensive as guessing against frames.
pub fn derive_stego_key(passphrase: &[u8], kdf: KdfProfile) -> Result<DerivedKey, CryptoError> {
    derive_key(passphrase, STEGO_KEY_SALT, kdf)
}

/// Keyed ChaCha20 pseudo-random stream.
pub(crate) struct Prng {
    cipher: ChaCha20,
    buf: [u8; 64],
    pos: usize,
}

impl Prng {
    /// Seeds from `HMAC-SHA256(key, tag || dims as big-endian u32s)`.
    pub(crate) fn new(key: &DerivedKey, tag: &[u8], dims: &[u32]) -> Self {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key.as_bytes())
            .expect("HMAC accepts any key length");
        mac.update(tag);
        for d in dims {
            mac.update(&d.to_be_bytes());
        }
        let seed: [u8; 32] = mac.finalize().into_bytes().into();
        Self {
            cipher: ChaCha20::new(&seed.into(), &[0u8; 12].into()),
            buf: [0u8; 64],
            pos: 64,
        }
    }

    pub(crate) fn next_u32(&mut self) -> u32 {
        if self.pos + 4 > 64 {
            self.buf = [0u8; 64];
            self.cipher.apply_keystream(&mut self.buf);
            self.pos = 0;
        }
        let v = u32::from_le_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        v
    }

    /// Uniform-ish value in `0..n` (multiply-shift; bias < n / 2^32).
    pub(crate) fn below(&mut self, n: usize) -> usize {
        ((self.next_u32() as u64 * n as u64) >> 32) as usize
    }

    /// Uniform `f32` in `[0, 1)`.
    pub(crate) fn unit_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Fisher-Yates shuffle.
    pub(crate) fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

/// Serializes `payload` into the `LEN ^ mask || PAYLOAD` bit sequence (MSB-first).
pub(crate) fn envelope_bits(mask: u32, payload: &[u8]) -> Vec<u8> {
    let len = payload.len() as u32 ^ mask;
    let mut bits = Vec::with_capacity(LEN_BITS + payload.len() * 8);
    bits.extend((0..32).rev().map(|i| ((len >> i) & 1) as u8));
    for &b in payload {
        bits.extend((0..8).rev().map(|i| (b >> i) & 1));
    }
    bits
}

/// Reads the whitened 32-bit length prefix from the first `LEN_BITS` bits.
pub(crate) fn decode_len(mask: u32, bits: &[u8]) -> usize {
    let raw = bits[..LEN_BITS].iter().fold(0u32, |acc, &b| (acc << 1) | b as u32);
    (raw ^ mask) as usize
}

/// Packs MSB-first bits into bytes.
pub(crate) fn bits_to_bytes(bits: &[u8]) -> Vec<u8> {
    bits.chunks(8)
        .map(|c| c.iter().fold(0u8, |acc, &b| (acc << 1) | b))
        .collect()
}

pub(crate) fn check_capacity(needed_bits: usize, available_bits: usize) -> Result<(), StegoError> {
    if needed_bits > available_bits {
        return Err(StegoError::CapacityExceeded { needed_bits, available_bits });
    }
    Ok(())
}
