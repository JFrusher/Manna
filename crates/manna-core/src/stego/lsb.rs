//! Mode A: Sobel-adaptive keyed LSB matching for lossless images (`SPEC.md` Section 5.1).
//!
//! Operates on an RGBA8 pixel buffer. Only high-gradient (edge/texture) pixels carry
//! data: 2 bits in each of R and G, written by the smallest +/- change that gives the
//! wanted low bits (matching, not replacement, so the pairs-of-values signature that SPA
//! reads is absent). Blue is never changed and the Sobel gradient is computed on blue, so
//! the eligible set is identical before and after embedding.

use alloc::vec::Vec;

use super::{bits_to_bytes, check_capacity, decode_len, envelope_bits, Prng, StegoError, LEN_BITS};
use crate::crypto::DerivedKey;

/// Minimum `|Gx| + |Gy|` Sobel response (on blue) for a pixel to carry data.
pub const SOBEL_THRESHOLD: i32 = 64;
/// Bits carried per eligible pixel (2 low bits x R, G).
pub const BITS_PER_PIXEL: usize = 4;
/// Statistical density ceiling, in payload bits per image pixel (`SPEC.md` Section 2).
pub const MAX_BITS_PER_IMAGE_PIXEL: f64 = 0.15;

const TAG: &[u8] = b"pad-1-v2";

fn validate(rgba: &[u8], width: u32, height: u32) -> Result<(), StegoError> {
    if width < 3 || height < 3 || rgba.len() as u64 != width as u64 * height as u64 * 4 {
        return Err(StegoError::InvalidCarrier);
    }
    Ok(())
}

/// Indices of pixels whose blue-channel Sobel response reaches `SOBEL_THRESHOLD`.
pub fn eligible_pixels(rgba: &[u8], width: u32, height: u32) -> Vec<u32> {
    let (w, h) = (width as usize, height as usize);
    let luma: Vec<i32> = rgba.chunks_exact(4).map(|p| p[2] as i32).collect();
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

/// Keyed traversal: whitening mask, then shuffled eligible pixel order. The PRNG is
/// returned so `embed` can draw tie-breaks from the same stream.
fn traversal(key: &DerivedKey, rgba: &[u8], width: u32, height: u32) -> (u32, Vec<u32>, Prng) {
    let mut prng = Prng::new(key, TAG, &[width, height]);
    let mask = prng.next_u32();
    let mut order = eligible_pixels(rgba, width, height);
    prng.shuffle(&mut order);
    (mask, order, prng)
}

/// Nearest value to `p` whose low 2 bits are `v`. A distance-2 tie goes up or down on
/// `coin`; at 0 or 255 the only in-range candidate is taken.
fn match_low_bits(p: u8, v: u8, coin: bool) -> u8 {
    let p = p as i32;
    let up = (v as i32 - p).rem_euclid(4);
    let (near, far) = match up {
        0 => return p as u8,
        1 => (up, up - 4),
        3 => (up - 4, up),
        _ if coin => (2, -2),
        _ => (-2, 2),
    };
    if (0..=255).contains(&(p + near)) { (p + near) as u8 } else { (p + far) as u8 }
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
    let (mask, order, mut prng) = traversal(key, rgba, width, height);
    let bits = envelope_bits(mask, payload);
    check_capacity(bits.len() - LEN_BITS, available)?;

    for (chunk, &px) in bits.chunks(BITS_PER_PIXEL).zip(order.iter()) {
        let base = px as usize * 4;
        for (c, pair) in chunk.chunks(2).enumerate() {
            // The envelope is whole bytes plus an even-length prefix, so pairs are full.
            let v = (pair[0] << 1) | pair[1];
            rgba[base + c] = match_low_bits(rgba[base + c], v, prng.next_u32() & 1 == 1);
        }
    }
    Ok(())
}

/// Extracts a payload from `rgba`; `NotFound` if the length prefix is implausible.
pub fn extract(key: &DerivedKey, rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, StegoError> {
    let available = capacity_bits(rgba, width, height)?;
    let (mask, order, _) = traversal(key, rgba, width, height);
    let read_bits = |n: usize| -> Vec<u8> {
        order
            .iter()
            .flat_map(|&px| {
                let base = px as usize * 4;
                (0..2).flat_map(move |c| [(rgba[base + c] >> 1) & 1, rgba[base + c] & 1])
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

#[cfg(test)]
mod tests {
    use super::match_low_bits;

    #[test]
    fn matching_takes_the_smallest_in_range_change() {
        for p in 0..=255u8 {
            for v in 0..4u8 {
                for coin in [false, true] {
                    let q = match_low_bits(p, v, coin);
                    assert_eq!(q & 3, v);
                    let d = (q as i32 - p as i32).abs();
                    let best = [0, 1, 2, 1][(v as i32 - p as i32).rem_euclid(4) as usize];
                    assert!(d == best || p < 3 || p > 252, "p={p} v={v} -> {q}");
                    assert!(d <= 3);
                }
            }
        }
    }
}
