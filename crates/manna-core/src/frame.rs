//! Exact binary wire frame (`SPEC.md` Section 4.2):
//!
//! `SALT [16B] || NONCE [12B] || ENC_HEADER [12B] || CIPHERTEXT [NB] || POLY1305_TAG [16B] || RS_PARITY [PB]`
//!
//! Enforces zero unencrypted magic bytes in the wire output.

use alloc::vec::Vec;
use core::fmt;

use crate::bitstream::CodecError;
use crate::codec::{compress, decompress, DEFAULT_MAX_DECOMPRESS_BYTES};
use crate::crypto::{aead_decrypt, aead_encrypt, derive_key, CryptoError, DerivedKey, KdfProfile};
use crate::dict::StaticDict;
use crate::rs::{ReedSolomon, RsConfig, RsError};
use zeroize::Zeroize;

/// Size of the unencrypted random salt (`0x00..0x10`).
pub const SALT_LEN: usize = 16;
/// Size of the unencrypted ChaCha20-Poly1305 nonce (`0x10..0x1C`).
pub const NONCE_LEN: usize = 12;
/// Size of the encrypted metadata header (`0x1C..0x28`).
pub const ENC_HEADER_LEN: usize = 12;
/// Size of the Poly1305 authentication tag.
pub const TAG_LEN: usize = 16;
/// Minimum authenticated pre-FEC frame size (`16 + 12 + 12 + 0 + 16 = 56` bytes).
pub const MIN_AUTH_FRAME_LEN: usize = SALT_LEN + NONCE_LEN + ENC_HEADER_LEN + TAG_LEN;

/// `EncHeader::flags` bit: the payload is stored as-is, without the text codec (parity chunks).
pub const FLAG_RAW: u16 = 0x0001;

/// 12-byte encrypted chunk metadata header (`ENC_HEADER` in `SPEC.md` Section 4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncHeader {
    pub series_id: u32,
    pub chunk_idx: u16,
    pub total_chunks: u16,
    pub payload_len: u16,
    pub flags: u16,
}

impl EncHeader {
    /// Serializes into 12 big-endian bytes.
    pub fn to_bytes(self) -> [u8; ENC_HEADER_LEN] {
        let mut out = [0u8; ENC_HEADER_LEN];
        out[0..4].copy_from_slice(&self.series_id.to_be_bytes());
        out[4..6].copy_from_slice(&self.chunk_idx.to_be_bytes());
        out[6..8].copy_from_slice(&self.total_chunks.to_be_bytes());
        out[8..10].copy_from_slice(&self.payload_len.to_be_bytes());
        out[10..12].copy_from_slice(&self.flags.to_be_bytes());
        out
    }

    /// Parses 12 big-endian bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FrameError> {
        if bytes.len() != ENC_HEADER_LEN {
            return Err(FrameError::MalformedFrame);
        }
        Ok(Self {
            series_id: u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            chunk_idx: u16::from_be_bytes([bytes[4], bytes[5]]),
            total_chunks: u16::from_be_bytes([bytes[6], bytes[7]]),
            payload_len: u16::from_be_bytes([bytes[8], bytes[9]]),
            flags: u16::from_be_bytes([bytes[10], bytes[11]]),
        })
    }
}

/// Errors across the full compress -> encrypt -> FEC framing pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    Codec(CodecError),
    Crypto(CryptoError),
    Fec(RsError),
    /// Frame is shorter than minimum wire layout or header payload length mismatches.
    MalformedFrame,
    /// Compressed payload exceeds `u16::MAX` (65,535 bytes) for single chunk `PAYLOAD_LEN`.
    PayloadTooLarge,
}

impl From<CodecError> for FrameError {
    fn from(e: CodecError) -> Self {
        Self::Codec(e)
    }
}

impl From<CryptoError> for FrameError {
    fn from(e: CryptoError) -> Self {
        Self::Crypto(e)
    }
}

impl From<RsError> for FrameError {
    fn from(e: RsError) -> Self {
        Self::Fec(e)
    }
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(e) => write!(f, "codec error: {e}"),
            Self::Crypto(e) => write!(f, "crypto error: {e}"),
            Self::Fec(e) => write!(f, "FEC error: {e}"),
            Self::MalformedFrame => write!(f, "malformed wire frame"),
            Self::PayloadTooLarge => write!(f, "compressed chunk payload exceeds 65535 bytes"),
        }
    }
}

/// Metadata + plaintext recovered from an authenticated, FEC-decoded wire frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedFrame {
    pub header: EncHeader,
    pub plaintext: Vec<u8>,
    pub rs_corrected_symbols: usize,
    pub compressed_len: usize,
}

/// Packs raw UTF-8 `plaintext` into an authenticated, Reed-Solomon-protected wire frame
/// using a passphrase and `KdfProfile`.
#[allow(clippy::too_many_arguments)]
pub fn pack_frame(
    dict: &StaticDict,
    plaintext: &[u8],
    passphrase: &[u8],
    salt: &[u8; SALT_LEN],
    nonce: &[u8; NONCE_LEN],
    series_id: u32,
    chunk_idx: u16,
    total_chunks: u16,
    flags: u16,
    kdf: KdfProfile,
    rs_config: RsConfig,
) -> Result<Vec<u8>, FrameError> {
    let key = derive_key(passphrase, salt, kdf)?;
    pack_frame_with_key(
        dict,
        plaintext,
        &key,
        salt,
        nonce,
        series_id,
        chunk_idx,
        total_chunks,
        flags,
        rs_config,
    )
}

/// Packs raw `plaintext` using a pre-derived 256-bit key.
#[allow(clippy::too_many_arguments)]
pub fn pack_frame_with_key(
    dict: &StaticDict,
    plaintext: &[u8],
    key: &DerivedKey,
    salt: &[u8; SALT_LEN],
    nonce: &[u8; NONCE_LEN],
    series_id: u32,
    chunk_idx: u16,
    total_chunks: u16,
    flags: u16,
    rs_config: RsConfig,
) -> Result<Vec<u8>, FrameError> {
    let mut compressed = if flags & FLAG_RAW != 0 { plaintext.to_vec() } else { compress(dict, plaintext)? };
    let frame = pack_compressed_with_key(
        &compressed,
        key,
        salt,
        nonce,
        series_id,
        chunk_idx,
        total_chunks,
        flags,
        rs_config,
    );
    compressed.zeroize(); // decodable with the public dictionary alone
    frame
}

/// Wraps an already-compressed payload with `ENC_HEADER`, ChaCha20-Poly1305 AEAD, and RS parity.
#[allow(clippy::too_many_arguments)]
pub fn pack_compressed_with_key(
    compressed: &[u8],
    key: &DerivedKey,
    salt: &[u8; SALT_LEN],
    nonce: &[u8; NONCE_LEN],
    series_id: u32,
    chunk_idx: u16,
    total_chunks: u16,
    flags: u16,
    rs_config: RsConfig,
) -> Result<Vec<u8>, FrameError> {
    if compressed.len() > u16::MAX as usize {
        return Err(FrameError::PayloadTooLarge);
    }

    let header = EncHeader {
        series_id,
        chunk_idx,
        total_chunks,
        payload_len: compressed.len() as u16,
        flags,
    };

    let mut aead_plaintext = Vec::with_capacity(ENC_HEADER_LEN + compressed.len());
    aead_plaintext.extend_from_slice(&header.to_bytes());
    aead_plaintext.extend_from_slice(compressed);

    let mut aad = [0u8; SALT_LEN + NONCE_LEN];
    aad[..SALT_LEN].copy_from_slice(salt);
    aad[SALT_LEN..].copy_from_slice(nonce);

    let ct_and_tag = aead_encrypt(key, nonce, &aad, &aead_plaintext);
    aead_plaintext.zeroize();
    let ct_and_tag = ct_and_tag?;

    let mut auth_frame = Vec::with_capacity(SALT_LEN + NONCE_LEN + ct_and_tag.len());
    auth_frame.extend_from_slice(salt);
    auth_frame.extend_from_slice(nonce);
    auth_frame.extend_from_slice(&ct_and_tag);

    let rs = ReedSolomon::new(rs_config)?;
    let parity = rs.encode_interleaved(&auth_frame)?;
    auth_frame.extend_from_slice(&parity);

    Ok(auth_frame)
}

/// Unpacks, FEC-recovers, authenticates, decrypts, and decompresses a wire frame using `passphrase`.
pub fn unpack_frame(
    dict: &StaticDict,
    wire_frame: &[u8],
    passphrase: &[u8],
    kdf: KdfProfile,
    rs_config: RsConfig,
    erasures: &[usize],
) -> Result<DecodedFrame, FrameError> {
    let (auth_frame, corrected) = recover_fec_layer(wire_frame, rs_config, erasures)?;
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&auth_frame[0..SALT_LEN]);
    let key = derive_key(passphrase, &salt, kdf)?;
    unpack_auth_frame_with_key(dict, &auth_frame, &key, corrected)
}

/// Unpacks a wire frame using a pre-derived 256-bit key (enabling sub-millisecond Poly1305 checks).
pub fn unpack_frame_with_key(
    dict: &StaticDict,
    wire_frame: &[u8],
    key: &DerivedKey,
    rs_config: RsConfig,
    erasures: &[usize],
) -> Result<DecodedFrame, FrameError> {
    let (auth_frame, corrected) = recover_fec_layer(wire_frame, rs_config, erasures)?;
    unpack_auth_frame_with_key(dict, &auth_frame, key, corrected)
}

/// Extracts the unencrypted 16-byte `SALT` from a FEC-recovered wire frame.
pub fn recover_fec_layer(
    wire_frame: &[u8],
    rs_config: RsConfig,
    erasures: &[usize],
) -> Result<(Vec<u8>, usize), FrameError> {
    let rs = ReedSolomon::new(rs_config)?;
    let (auth_frame, corrected) = rs.decode_interleaved(wire_frame, erasures)?;
    if auth_frame.len() < MIN_AUTH_FRAME_LEN {
        return Err(FrameError::MalformedFrame);
    }
    Ok((auth_frame, corrected))
}

fn unpack_auth_frame_with_key(
    dict: &StaticDict,
    auth_frame: &[u8],
    key: &DerivedKey,
    rs_corrected_symbols: usize,
) -> Result<DecodedFrame, FrameError> {
    if auth_frame.len() < MIN_AUTH_FRAME_LEN {
        return Err(FrameError::MalformedFrame);
    }
    let aad = &auth_frame[0..SALT_LEN + NONCE_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&auth_frame[SALT_LEN..SALT_LEN + NONCE_LEN]);
    let ct_and_tag = &auth_frame[SALT_LEN + NONCE_LEN..];

    // Authenticate & decrypt atomically; returns Err(CryptoError::AuthFailed) with zero leakage.
    let mut decrypted = aead_decrypt(key, &nonce, aad, ct_and_tag)?;
    if decrypted.len() < ENC_HEADER_LEN {
        return Err(FrameError::MalformedFrame);
    }

    let header = EncHeader::from_bytes(&decrypted[0..ENC_HEADER_LEN])?;
    let compressed = &decrypted[ENC_HEADER_LEN..];
    let plaintext = if compressed.len() != header.payload_len as usize {
        Err(FrameError::MalformedFrame)
    } else if header.flags & FLAG_RAW != 0 {
        Ok(compressed.to_vec())
    } else {
        decompress(dict, compressed, DEFAULT_MAX_DECOMPRESS_BYTES).map_err(FrameError::from)
    };
    let compressed_len = compressed.len();
    decrypted.zeroize();
    let plaintext = plaintext?;
    Ok(DecodedFrame {
        header,
        plaintext,
        rs_corrected_symbols,
        compressed_len,
    })
}
