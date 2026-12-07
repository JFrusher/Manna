//! Argon2id key derivation and ChaCha20-Poly1305 AEAD primitives (`SPEC.md` Section 4.2 & 7.1).

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Nonce,
};
use core::fmt;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Symmetric 256-bit key derived via Argon2id, automatically zeroized on drop.
#[derive(Clone)]
pub struct DerivedKey([u8; 32]);

impl Zeroize for DerivedKey {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

impl ZeroizeOnDrop for DerivedKey {}

impl Drop for DerivedKey {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl DerivedKey {
    /// Wraps a raw 32-byte key.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Exposes the raw 32-byte key material.
    #[inline]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Argon2id parameter profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KdfProfile {
    /// Production profile specified in `SPEC.md` Section 7.1: 32 MiB RAM, 3 iterations, 1 lane.
    Production,
    /// Fast profile for unit tests & rapid benchmarks: 16 KiB RAM, 1 iteration, 1 lane.
    FastTest,
    /// Custom Argon2id parameters (`memory_kib`, `iterations`, `parallelism`).
    Custom {
        memory_kib: u32,
        iterations: u32,
        parallelism: u32,
    },
}

impl KdfProfile {
    /// Returns `(memory_kib, iterations, parallelism)`.
    #[inline]
    pub const fn params(self) -> (u32, u32, u32) {
        match self {
            Self::Production => (32 * 1024, 3, 1),
            Self::FastTest => (16, 1, 1),
            Self::Custom {
                memory_kib,
                iterations,
                parallelism,
            } => (memory_kib, iterations, parallelism),
        }
    }
}

/// Errors produced by cryptographic key derivation or AEAD operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CryptoError {
    /// Argon2id parameters were invalid or derivation failed.
    KdfFailed,
    /// ChaCha20-Poly1305 encryption failed.
    EncryptFailed,
    /// Poly1305 authentication failed (wrong passphrase/key or tampered ciphertext/header).
    AuthFailed,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KdfFailed => write!(f, "Argon2id key derivation failed"),
            Self::EncryptFailed => write!(f, "ChaCha20-Poly1305 encryption failed"),
            Self::AuthFailed => write!(f, "Poly1305 authentication failed"),
        }
    }
}

/// Derives a 256-bit symmetric key from `passphrase` and a 16-byte `salt` via Argon2id.
pub fn derive_key(
    passphrase: &[u8],
    salt: &[u8; 16],
    profile: KdfProfile,
) -> Result<DerivedKey, CryptoError> {
    let (m_cost, t_cost, p_cost) = profile.params();
    let params = Params::new(m_cost, t_cost, p_cost, Some(32))
        .map_err(|_| CryptoError::KdfFailed)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; 32];
    argon2
        .hash_password_into(passphrase, salt, &mut key)
        .map_err(|_| CryptoError::KdfFailed)?;
    Ok(DerivedKey(key))
}

/// Encrypts `plaintext` with ChaCha20-Poly1305 using `key`, 12-byte `nonce`, and `aad`.
/// Returns `ciphertext || tag[16]`.
pub fn aead_encrypt(
    key: &DerivedKey,
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<alloc::vec::Vec<u8>, CryptoError> {
    let cipher = ChaCha20Poly1305::new(key.as_bytes().into());
    cipher
        .encrypt(Nonce::from_slice(nonce), Payload { msg: plaintext, aad })
        .map_err(|_| CryptoError::EncryptFailed)
}

/// Decrypts & authenticates `ciphertext_with_tag` via ChaCha20-Poly1305.
/// Fails immediately with zero partial plaintext if the Poly1305 tag does not verify.
pub fn aead_decrypt(
    key: &DerivedKey,
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext_with_tag: &[u8],
) -> Result<alloc::vec::Vec<u8>, CryptoError> {
    let cipher = ChaCha20Poly1305::new(key.as_bytes().into());
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext_with_tag,
                aad,
            },
        )
        .map_err(|_| CryptoError::AuthFailed)
}
