//! Mode A: Sobel-adaptive keyed LSB embedding for lossless images (`SPEC.md` Section 5.1).
//!
//! Operates on an RGBA8 pixel buffer. Only high-gradient (edge/texture) pixels carry
//! data: 2 LSBs in each of R, G, B. The Sobel gradient is computed on pixels with their
//! 2 LSBs masked off, so the eligible set is identical before and after embedding.

use alloc::vec::Vec;

use super::{bits_to_bytes, check_capacity, decode_len, envelope_bits, Prng, StegoError, LEN_BITS};
use crate::crypto::DerivedKey;

/// Minimum `|Gx| + |Gy|` Sobel response (on masked luma) for a pixel to carry data.
pub const SOBEL_THRESHOLD: i32 = 64;
/// Bits carried per eligible pixel (2 LSBs x 3 colour channels).
pub const BITS_PER_PIXEL: usize = 6;
/// Statistical density ceiling, in payload bits per image pixel (`SPEC.md` Section 2).
pub const MAX_BITS_PER_IMAGE_PIXEL: f64 = 0.15;

const TAG: &[u8] = b"manna-lsb-v1";

fn validate(rgba: &[u8], width: u32, height: u32) -> Result<(), StegoError> {
    if width < 3 || height < 3 || rgba.len() as u64 != width as u64 * height as u64 * 4 {
        return Err(StegoError::InvalidCarrier);
    }
    Ok(())
}

/// Indices of pixels whose masked-luma Sobel response reaches `SOBEL_THRESHOLD`.
pub fn eligible_pixels(rgba: &[u8], width: u32, height: u32) -> Vec<u32> {
    let (w, h) = (width as usize, height as usize);
    let luma: Vec<i32> = rgba
        .chunks_exact(4)
        .map(|p| (77 * (p[0] & 0xFC) as i32 + 150 * (p[1] & 0xFC) as i32 + 29 * (p[2] & 0xFC) as i32) >> 8)
        .collect();
    let mut out = Vec::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let l = |dx: usize, dy: usize| luma[(y + dy - 1) * w + (x + dx - 1)];
            let gx = (l(2, 0) + 2 * l(2, 1) + l(2, 2)) - (l(0, 0) + 2 * l(0, 1) + l(0, 2));
            let gy = (l(0, 2) + 2 * l(1, 2) + l(2, 2)) - (l(0, 0) + 2 * l(1, 0) + l(2, 0));
            if gx.abs() + gy.abs() >= SOBEL_THRESHOLD {
                out.push((y * w + x) as u32);
            }
        }
    }
    out
}

/// Safe payload capacity in bits (eligible pixels capped by the density ceiling, minus the
/// length prefix).
pub fn capacity_bits(rgba: &[u8], width: u32, height: u32) -> Result<usize, StegoError> {
    validate(rgba, width, height)?;
    let eligible = eligible_pixels(rgba, width, height).len() * BITS_PER_PIXEL;
    let ceiling = (width as f64 * height as f64 * MAX_BITS_PER_IMAGE_PIXEL) as usize;
    Ok(eligible.min(ceiling).saturating_sub(LEN_BITS))
}

/// Keyed traversal: whitening mask, then shuffled eligible pixel order.
fn traversal(key: &DerivedKey, rgba: &[u8], width: u32, height: u32) -> (u32, Vec<u32>) {
    let mut prng = Prng::new(key, TAG, &[width, height]);
    let mask = prng.next_u32();
    let mut order = eligible_pixels(rgba, width, height);
    prng.shuffle(&mut order);
    (mask, order)
}

/// Embeds `payload` in place into `rgba`.
pub fn embed(
    key: &DerivedKey,
    rgba: &mut [u8],
    width: u32,
    height: u32,
    payload: &[u8],
) -> Result<(), StegoError> {
    let available = capacity_bits(rgba, width, height)?;
    let (mask, order) = traversal(key, rgba, width, height);
    let bits = envelope_bits(mask, payload);
    check_capacity(bits.len() - LEN_BITS, available)?;

    for (chunk, &px) in bits.chunks(BITS_PER_PIXEL).zip(order.iter()) {
        let base = px as usize * 4;
        for (c, pair) in chunk.chunks(2).enumerate() {
            let v = pair.iter().fold(0u8, |acc, &b| (acc << 1) | b) << (2 - pair.len());
            rgba[base + c] = (rgba[base + c] & 0xFC) | v;
        }
    }
    Ok(())
}

/// Extracts a payload from `rgba`; `NotFound` if the length prefix is implausible.
pub fn extract(key: &DerivedKey, rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, StegoError> {
    let available = capacity_bits(rgba, width, height)?;
    let (mask, order) = traversal(key, rgba, width, height);
    let read_bits = |n: usize| -> Vec<u8> {
        order
            .iter()
            .flat_map(|&px| {
                let base = px as usize * 4;
                (0..3).flat_map(move |c| [(rgba[base + c] >> 1) & 1, rgba[base + c] & 1])
            })
            .take(n)
            .collect()
    };
    if available == 0 {
        return Err(StegoError::NotFound);
    }
    let len = decode_len(mask, &read_bits(LEN_BITS));
    if len == 0 || len > available / 8 {
        return Err(StegoError::NotFound);
    }
    Ok(bits_to_bytes(&read_bits(LEN_BITS + len * 8)[LEN_BITS..]))
}
