//! `manna-core`: `#![no_std]`-compatible compression, Argon2id/ChaCha20-Poly1305
//! authenticated framing, and systematic Reed-Solomon FEC library.
//! `no_std` builds (`--no-default-features`) must supply a `#[global_allocator]`; the
//! steganography engines (`stego`) need `std` floating-point maths and are omitted there.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod bitstream;
pub mod codec;
pub mod corpus;
pub mod crypto;
pub mod dict;
pub mod frame;
pub mod gf256;
pub mod huffman;
pub mod passphrase;
pub mod png;
pub mod rs;
#[cfg(feature = "std")]
pub mod stego;
pub mod tokenizer;
pub mod wasm_api;

pub use bitstream::{BitReader, BitWriter, CodecError};
pub use codec::{compress, decompress, decompress_into_slice, DEFAULT_MAX_DECOMPRESS_BYTES};
pub use crypto::{aead_decrypt, aead_encrypt, derive_key, CryptoError, DerivedKey, KdfProfile};
pub use dict::{StaticDict, CANONICAL_BOOKS, DEFAULT_BPE_COUNT, MAX_DICT_BYTES};
pub use frame::{
    pack_compressed_with_key, pack_frame, pack_frame_with_key, recover_fec_layer, unpack_frame,
    unpack_frame_with_key, DecodedFrame, EncHeader, FrameError, FLAG_RAW, MIN_AUTH_FRAME_LEN, NONCE_LEN,
    SALT_LEN,
};
pub use huffman::{build_code_lengths, CanonicalHuffman, MAX_CODE_BITS};
pub use rs::{ReedSolomon, RsConfig, RsError};
#[cfg(feature = "std")]
pub use stego::{derive_stego_key, StegoError};
