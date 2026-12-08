//! Clean C/WASM ABI exports for `manna-core`.
//!
//! All returned heap buffers are prefixed or tracked via `pad_free(ptr, len)`.
//! Zero external `std` runtime dependencies.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::slice;
use alloc::vec::Vec;
use core::cell::RefCell;

use crate::codec::{compress, decompress, DEFAULT_MAX_DECOMPRESS_BYTES};
use crate::crypto::KdfProfile;
use crate::dict::StaticDict;
use crate::frame::{pack_frame, unpack_frame, NONCE_LEN, SALT_LEN};
use crate::rs::RsConfig;

/// Simple single-threaded dictionary handle registry for C/WASM callers.
struct DictRegistry {
    next_id: u32,
    dicts: BTreeMap<u32, StaticDict>,
}

impl DictRegistry {
    const fn new() -> Self {
        Self {
            next_id: 1,
            dicts: BTreeMap::new(),
        }
    }
}

struct SyncCell<T>(RefCell<T>);
// SAFETY: wasm32-unknown-unknown without atomics is single-threaded; native FFI callers
// using C exports are responsible for synchronizing handle access if multi-threaded.
unsafe impl<T> Sync for SyncCell<T> {}

static REGISTRY: SyncCell<DictRegistry> = SyncCell(RefCell::new(DictRegistry::new()));

/// Allocates `len` bytes in guest memory and returns a pointer (or null if `len == 0`).
#[no_mangle]
pub extern "C" fn pad_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return core::ptr::null_mut();
    }
    let mut vec = Vec::<u8>::with_capacity(len);
    let ptr = vec.as_mut_ptr();
    core::mem::forget(vec);
    ptr
}

/// Frees a buffer previously allocated by `pad_alloc` or returned by a `manna_*` API.
///
/// # Safety
/// `ptr` must have been allocated with exact capacity `len` via `pad_alloc` / `manna_*`.
#[no_mangle]
pub unsafe extern "C" fn pad_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let _ = Vec::from_raw_parts(ptr, 0, len);
}

fn export_vec(mut buf: Vec<u8>, out_len: *mut usize) -> *mut u8 {
    buf.shrink_to_fit();
    let len = buf.len();
    if !out_len.is_null() {
        unsafe { *out_len = len };
    }
    if len == 0 {
        return core::ptr::null_mut();
    }
    let boxed = buf.into_boxed_slice();
    Box::into_raw(boxed) as *mut u8
}

/// Loads a serialized `dict_v1.bin` into the handle registry, returning a handle `>= 1` (or `0` on error).
///
/// # Safety
/// `dict_ptr` must point to `dict_len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn pad_dict_load(dict_ptr: *const u8, dict_len: usize) -> u32 {
    if dict_ptr.is_null() || dict_len == 0 {
        return 0;
    }
    let bytes = slice::from_raw_parts(dict_ptr, dict_len);
    let Ok(dict) = StaticDict::from_bytes(bytes) else {
        return 0;
    };
    let mut reg = REGISTRY.0.borrow_mut();
    let id = reg.next_id;
    reg.next_id = reg.next_id.wrapping_add(1).max(1);
    reg.dicts.insert(id, dict);
    id
}

/// Loads the shipped default dictionary, returning a handle `>= 1` (or `0` on error).
#[no_mangle]
pub extern "C" fn pad_dict_default() -> u32 {
    let Ok(dict) = StaticDict::default_shipped() else {
        return 0;
    };
    let mut reg = REGISTRY.0.borrow_mut();
    let id = reg.next_id;
    reg.next_id = reg.next_id.wrapping_add(1).max(1);
    reg.dicts.insert(id, dict);
    id
}

/// Checks a sync key: `0` ok, `1` not listed words, `2` too few words, `3` repeated word.
///
/// # Safety
/// `key_ptr` must point to `key_len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn pad_key_check(key_ptr: *const u8, key_len: usize) -> u32 {
    use crate::passphrase::{check_key, KeyError};
    match check_key(slice::from_raw_parts(key_ptr, key_len)) {
        Ok(()) => 0,
        Err(KeyError::NotWords) => 1,
        Err(KeyError::TooFewWords) => 2,
        Err(KeyError::RepeatedWord) => 3,
        Err(KeyError::NeedMoreRandom) => unreachable!("check_key draws no randomness"),
    }
}

/// Builds a new sync key from caller-supplied random bytes (null if they run out).
///
/// # Safety
/// `rand_ptr` must point to `rand_len` readable bytes; `out_len` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn pad_key_new(rand_ptr: *const u8, rand_len: usize, out_len: *mut usize) -> *mut u8 {
    match crate::passphrase::generate_key(slice::from_raw_parts(rand_ptr, rand_len)) {
        Ok(key) => export_vec(key.into_bytes(), out_len),
        Err(_) => core::ptr::null_mut(),
    }
}

/// Releases a loaded dictionary handle.
#[no_mangle]
pub extern "C" fn pad_dict_free(handle: u32) {
    REGISTRY.0.borrow_mut().dicts.remove(&handle);
}

/// Compresses `in_len` bytes at `in_ptr` using `dict_handle`.
///
/// # Safety
/// `in_ptr` must point to `in_len` valid bytes; `out_len` must be valid/writable.
#[no_mangle]
pub unsafe extern "C" fn pad_compress(
    dict_handle: u32,
    in_ptr: *const u8,
    in_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    if in_ptr.is_null() {
        return core::ptr::null_mut();
    }
    let reg = REGISTRY.0.borrow();
    let Some(dict) = reg.dicts.get(&dict_handle) else {
        return core::ptr::null_mut();
    };
    let input = slice::from_raw_parts(in_ptr, in_len);
    let Ok(compressed) = compress(dict, input) else {
        return core::ptr::null_mut();
    };
    export_vec(compressed, out_len)
}

/// Decompresses `in_len` bytes at `in_ptr` using `dict_handle`.
///
/// # Safety
/// `in_ptr` must point to `in_len` valid bytes; `out_len` must be valid/writable.
#[no_mangle]
pub unsafe extern "C" fn pad_decompress(
    dict_handle: u32,
    in_ptr: *const u8,
    in_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    if in_ptr.is_null() {
        return core::ptr::null_mut();
    }
    let reg = REGISTRY.0.borrow();
    let Some(dict) = reg.dicts.get(&dict_handle) else {
        return core::ptr::null_mut();
    };
    let input = slice::from_raw_parts(in_ptr, in_len);
    let Ok(plain) = decompress(dict, input, DEFAULT_MAX_DECOMPRESS_BYTES) else {
        return core::ptr::null_mut();
    };
    export_vec(plain, out_len)
}

/// Compresses, encrypts (Argon2id + ChaCha20-Poly1305), and RS-protects a plaintext payload.
/// `kdf_mode == 0` selects `Production` (`32 MiB / 3 iter`); `1` selects `FastTest`.
///
/// # Safety
/// Input pointers must be valid for their respective lengths (`salt_ptr`: 16 B, `nonce_ptr`: 12 B).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pad_pack_frame(
    dict_handle: u32,
    plain_ptr: *const u8,
    plain_len: usize,
    pass_ptr: *const u8,
    pass_len: usize,
    salt_ptr: *const u8,
    nonce_ptr: *const u8,
    series_id: u32,
    chunk_idx: u16,
    total_chunks: u16,
    flags: u16,
    rs_nsym: u8,
    kdf_mode: u8,
    out_len: *mut usize,
) -> *mut u8 {
    if plain_ptr.is_null() || pass_ptr.is_null() || salt_ptr.is_null() || nonce_ptr.is_null() {
        return core::ptr::null_mut();
    }
    let reg = REGISTRY.0.borrow();
    let Some(dict) = reg.dicts.get(&dict_handle) else {
        return core::ptr::null_mut();
    };
    let Ok(rs_cfg) = RsConfig::new(rs_nsym) else {
        return core::ptr::null_mut();
    };
    let kdf = if kdf_mode == 0 {
        KdfProfile::Production
    } else {
        KdfProfile::FastTest
    };

    let plain = slice::from_raw_parts(plain_ptr, plain_len);
    let pass = slice::from_raw_parts(pass_ptr, pass_len);
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(slice::from_raw_parts(salt_ptr, SALT_LEN));
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(slice::from_raw_parts(nonce_ptr, NONCE_LEN));

    let Ok(frame) = pack_frame(
        dict,
        plain,
        pass,
        &salt,
        &nonce,
        series_id,
        chunk_idx,
        total_chunks,
        flags,
        kdf,
        rs_cfg,
    ) else {
        return core::ptr::null_mut();
    };
    export_vec(frame, out_len)
}

/// RS-recovers, authenticates, decrypts, and decompresses a wire frame.
/// If `out_header` is non-null, writes the 12-byte decoded `EncHeader`.
///
/// # Safety
/// Pointers must be valid for their respective lengths (`out_header`: 12 B if non-null).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn pad_unpack_frame(
    dict_handle: u32,
    frame_ptr: *const u8,
    frame_len: usize,
    pass_ptr: *const u8,
    pass_len: usize,
    rs_nsym: u8,
    kdf_mode: u8,
    out_header: *mut u8,
    out_len: *mut usize,
) -> *mut u8 {
    if frame_ptr.is_null() || pass_ptr.is_null() {
        return core::ptr::null_mut();
    }
    let reg = REGISTRY.0.borrow();
    let Some(dict) = reg.dicts.get(&dict_handle) else {
        return core::ptr::null_mut();
    };
    let Ok(rs_cfg) = RsConfig::new(rs_nsym) else {
        return core::ptr::null_mut();
    };
    let kdf = if kdf_mode == 0 {
        KdfProfile::Production
    } else {
        KdfProfile::FastTest
    };

    let frame = slice::from_raw_parts(frame_ptr, frame_len);
    let pass = slice::from_raw_parts(pass_ptr, pass_len);

    let Ok(decoded) = unpack_frame(dict, frame, pass, kdf, rs_cfg, &[]) else {
        return core::ptr::null_mut();
    };
    if !out_header.is_null() {
        let hdr = decoded.header.to_bytes();
        slice::from_raw_parts_mut(out_header, hdr.len()).copy_from_slice(&hdr);
    }
    export_vec(decoded.plaintext, out_len)
}

/// Steganography exports; the carrier engines need `std` floating-point maths.
#[cfg(feature = "std")]
mod stego_api {
    use super::*;
    use crate::crypto::DerivedKey;
    use crate::stego::{derive_stego_key, dsss, lsb, qim, StegoError};

    /// Derives the 32-byte per-session stego traversal key (`kdf_mode`: 0 Production, 1 FastTest).
    ///
    /// # Safety
    /// `pass_ptr` must point to `pass_len` bytes; `out_len` must be null or writable.
    #[no_mangle]
    pub unsafe extern "C" fn pad_key(
        pass_ptr: *const u8,
        pass_len: usize,
        kdf_mode: u8,
        out_len: *mut usize,
    ) -> *mut u8 {
        let kdf = if kdf_mode == 0 { KdfProfile::Production } else { KdfProfile::FastTest };
        let pass = slice::from_raw_parts(pass_ptr, pass_len);
        match derive_stego_key(pass, kdf) {
            Ok(key) => export_vec(key.as_bytes().to_vec(), out_len),
            Err(_) => core::ptr::null_mut(),
        }
    }

    unsafe fn stego_key_arg(key_ptr: *const u8) -> DerivedKey {
        let mut k = [0u8; 32];
        k.copy_from_slice(slice::from_raw_parts(key_ptr, 32));
        DerivedKey::from_bytes(k)
    }

    /// Status codes returned by the `*_embed` exports.
    fn embed_status(r: Result<(), StegoError>) -> i32 {
        match r {
            Ok(()) => 0,
            Err(StegoError::CapacityExceeded { .. }) => 1,
            Err(_) => 2,
        }
    }

    /// Image carrier modes: `0` = Sobel-LSB (PNG), `1` = QIM-DCT (JPEG).
    /// Returns the safe payload capacity in bytes, or `-1` for an invalid carrier.
    ///
    /// # Safety
    /// `rgba_ptr` must point to `rgba_len` bytes.
    #[no_mangle]
    pub unsafe extern "C" fn pad_image_capacity(mode: u8, rgba_ptr: *const u8, rgba_len: usize, w: u32, h: u32) -> i32 {
        let rgba = slice::from_raw_parts(rgba_ptr, rgba_len);
        let bits = if mode == 0 { lsb::capacity_bits(rgba, w, h) } else { qim::capacity_bits(rgba, w, h) };
        bits.map_or(-1, |b| (b / 8) as i32)
    }

    /// Embeds `payload` into RGBA pixels in place. Returns 0 ok, 1 over capacity, 2 invalid carrier.
    ///
    /// # Safety
    /// `key_ptr`: 32 bytes; buffers valid for their lengths.
    #[no_mangle]
    #[allow(clippy::too_many_arguments)]
    pub unsafe extern "C" fn pad_image_embed(
        mode: u8,
        key_ptr: *const u8,
        rgba_ptr: *mut u8,
        rgba_len: usize,
        w: u32,
        h: u32,
        payload_ptr: *const u8,
        payload_len: usize,
    ) -> i32 {
        let key = stego_key_arg(key_ptr);
        let rgba = slice::from_raw_parts_mut(rgba_ptr, rgba_len);
        let payload = slice::from_raw_parts(payload_ptr, payload_len);
        embed_status(if mode == 0 { lsb::embed(&key, rgba, w, h, payload) } else { qim::embed(&key, rgba, w, h, payload) })
    }

    /// Extracts a payload from RGBA pixels, or returns null if none is found under `key`.
    ///
    /// # Safety
    /// `key_ptr`: 32 bytes; `rgba_ptr` valid for `rgba_len`; `out_len` writable.
    #[no_mangle]
    pub unsafe extern "C" fn pad_image_extract(
        mode: u8,
        key_ptr: *const u8,
        rgba_ptr: *const u8,
        rgba_len: usize,
        w: u32,
        h: u32,
        out_len: *mut usize,
    ) -> *mut u8 {
        let key = stego_key_arg(key_ptr);
        let rgba = slice::from_raw_parts(rgba_ptr, rgba_len);
        let r = if mode == 0 { lsb::extract(&key, rgba, w, h) } else { qim::extract(&key, rgba, w, h) };
        r.map_or(core::ptr::null_mut(), |v| export_vec(v, out_len))
    }

    /// Safe payload capacity in bytes of interleaved 16-bit PCM, or `-1` if invalid.
    ///
    /// # Safety
    /// `pcm_ptr` must point to `samples` i16 values.
    #[no_mangle]
    pub unsafe extern "C" fn pad_audio_capacity(pcm_ptr: *const i16, samples: usize, channels: u16, rate: u32) -> i32 {
        if !pcm_ptr.is_aligned() {
            return -1;
        }
        let pcm = slice::from_raw_parts(pcm_ptr, samples);
        dsss::capacity_bits(pcm, channels, rate).map_or(-1, |b| (b / 8) as i32)
    }

    /// Embeds `payload` into interleaved 16-bit PCM in place. Returns 0 ok, 1 over capacity, 2 invalid.
    ///
    /// # Safety
    /// `key_ptr`: 32 bytes; buffers valid for their lengths.
    #[no_mangle]
    pub unsafe extern "C" fn pad_audio_embed(
        key_ptr: *const u8,
        pcm_ptr: *mut i16,
        samples: usize,
        channels: u16,
        rate: u32,
        payload_ptr: *const u8,
        payload_len: usize,
    ) -> i32 {
        // `pad_alloc` buffers are byte buffers; i16 views need 2-byte alignment (dlmalloc gives 8).
        if !pcm_ptr.is_aligned() {
            return 2;
        }
        let key = stego_key_arg(key_ptr);
        let pcm = slice::from_raw_parts_mut(pcm_ptr, samples);
        let payload = slice::from_raw_parts(payload_ptr, payload_len);
        embed_status(dsss::embed(&key, pcm, channels, rate, payload))
    }

    /// Extracts a payload from interleaved 16-bit PCM, or null if none is found under `key`.
    ///
    /// # Safety
    /// `key_ptr`: 32 bytes; `pcm_ptr` valid for `samples`; `out_len` writable.
    #[no_mangle]
    pub unsafe extern "C" fn pad_audio_extract(
        key_ptr: *const u8,
        pcm_ptr: *const i16,
        samples: usize,
        channels: u16,
        rate: u32,
        out_len: *mut usize,
    ) -> *mut u8 {
        if !pcm_ptr.is_aligned() {
            return core::ptr::null_mut();
        }
        let key = stego_key_arg(key_ptr);
        let pcm = slice::from_raw_parts(pcm_ptr, samples);
        dsss::extract(&key, pcm, channels, rate).map_or(core::ptr::null_mut(), |v| export_vec(v, out_len))
    }
}

/// Decodes a PNG to RGBA, writing its dimensions to `out_w` / `out_h`; null if unreadable.
///
/// # Safety
/// `file_ptr` valid for `file_len`; `out_w`, `out_h`, `out_len` writable.
#[no_mangle]
pub unsafe extern "C" fn pad_png_decode(
    file_ptr: *const u8,
    file_len: usize,
    out_w: *mut u32,
    out_h: *mut u32,
    out_len: *mut usize,
) -> *mut u8 {
    match crate::png::decode(slice::from_raw_parts(file_ptr, file_len)) {
        Ok(img) => {
            *out_w = img.width;
            *out_h = img.height;
            export_vec(img.pixels, out_len)
        }
        Err(_) => core::ptr::null_mut(),
    }
}

/// Encodes RGBA pixels as a metadata-free PNG; null on invalid dimensions.
///
/// # Safety
/// `rgba_ptr` valid for `rgba_len`; `out_len` writable.
#[no_mangle]
pub unsafe extern "C" fn pad_png_encode(rgba_ptr: *const u8, rgba_len: usize, w: u32, h: u32, out_len: *mut usize) -> *mut u8 {
    crate::png::encode(w, h, slice::from_raw_parts(rgba_ptr, rgba_len))
        .map_or(core::ptr::null_mut(), |v| export_vec(v, out_len))
}
