//! Mode B: re-compression-resilient dithered QIM on mid-frequency 8x8 DCT luma
//! coefficients (zig-zag indices 6..=20) (`SPEC.md` Section 5.2).
//!
//! Operates on an RGBA8 pixel buffer aligned to the JPEG 8x8 grid. Each bit is written into
//! `REPS` pseudo-randomly chosen (block, coefficient) slots and soft-decoded by summing
//! QIM distances, so isolated slots destroyed by re-quantisation or clipping are outvoted.
//! Pair with `RsConfig::HIGH_255_191` framing for byte-level correction.

use alloc::vec::Vec;
use core::f32::consts::PI;

use super::{bits_to_bytes, check_capacity, decode_len, envelope_bits, Prng, StegoError, LEN_BITS};
use crate::crypto::DerivedKey;

/// Natural (row * 8 + col) indices of zig-zag positions 6..=20.
const MID_BAND: [usize; 15] = [3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40];
/// QIM step on orthonormal DCT coefficients; above 4x the Q75 quantiser step for this band.
pub const DELTA: f32 = 40.0;
/// Slots per payload bit.
pub const REPS: usize = 5;
/// Slots per length-prefix bit (a corrupt length loses the whole payload).
pub const HEADER_REPS: usize = 15;
/// Density ceiling, in payload bits per 8x8 block.
pub const MAX_BITS_PER_BLOCK: f64 = 0.25;

const TAG: &[u8] = b"manna-qim-v1";

/// Orthonormal DCT-II basis: `BASIS[k][n] = a(k) cos((2n+1) k pi / 16)`.
fn basis() -> [[f32; 8]; 8] {
    let mut b = [[0f32; 8]; 8];
    for (k, row) in b.iter_mut().enumerate() {
        let a = if k == 0 { (1.0f32 / 8.0).sqrt() } else { (2.0f32 / 8.0).sqrt() };
        for (n, v) in row.iter_mut().enumerate() {
            *v = a * ((2 * n + 1) as f32 * k as f32 * PI / 16.0).cos();
        }
    }
    b
}

struct Grid {
    width: usize,
    blocks_x: usize,
    blocks: usize,
}

fn grid(rgba: &[u8], width: u32, height: u32) -> Result<Grid, StegoError> {
    let (w, h) = (width as usize, height as usize);
    if w < 8 || h < 8 || rgba.len() as u64 != width as u64 * height as u64 * 4 {
        return Err(StegoError::InvalidCarrier);
    }
    Ok(Grid { width: w, blocks_x: w / 8, blocks: (w / 8) * (h / 8) })
}

fn luma(rgba: &[u8]) -> Vec<f32> {
    rgba.chunks_exact(4)
        .map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32)
        .collect()
}

/// Pixel offset of `(block, natural coefficient index)` basis element `(y, x)`.
fn pixel(g: &Grid, block: usize, y: usize, x: usize) -> usize {
    ((block / g.blocks_x) * 8 + y) * g.width + (block % g.blocks_x) * 8 + x
}

fn coefficient(g: &Grid, b: &[[f32; 8]; 8], y_plane: &[f32], slot: u32) -> f32 {
    let (block, nat) = (slot as usize / 15, MID_BAND[slot as usize % 15]);
    let (u, v) = (nat / 8, nat % 8);
    let mut c = 0.0;
    for y in 0..8 {
        for x in 0..8 {
            c += b[u][y] * b[v][x] * y_plane[pixel(g, block, y, x)];
        }
    }
    c
}

/// Safe payload capacity in bits.
pub fn capacity_bits(rgba: &[u8], width: u32, height: u32) -> Result<usize, StegoError> {
    let g = grid(rgba, width, height)?;
    let slot_bits = (g.blocks * 15).saturating_sub(LEN_BITS * HEADER_REPS) / REPS;
    let ceiling = (g.blocks as f64 * MAX_BITS_PER_BLOCK) as usize;
    Ok(slot_bits.min(ceiling))
}

/// Keyed traversal: whitening mask, shuffled slot order, and the dither stream.
fn traversal(key: &DerivedKey, width: u32, height: u32, blocks: usize) -> (u32, Vec<u32>, Prng) {
    let mut prng = Prng::new(key, TAG, &[width, height]);
    let mask = prng.next_u32();
    let mut slots: Vec<u32> = (0..(blocks * 15) as u32).collect();
    prng.shuffle(&mut slots);
    (mask, slots, prng)
}

/// Repetition count for envelope bit `i`.
fn reps(i: usize) -> usize {
    if i < LEN_BITS { HEADER_REPS } else { REPS }
}

/// Embeds `payload` in place into `rgba` (colour-neutral: R, G, B shift by the same luma delta).
pub fn embed(
    key: &DerivedKey,
    rgba: &mut [u8],
    width: u32,
    height: u32,
    payload: &[u8],
) -> Result<(), StegoError> {
    let available = capacity_bits(rgba, width, height)?;
    let g = grid(rgba, width, height)?;
    let (mask, slots, mut prng) = traversal(key, width, height, g.blocks);
    let bits = envelope_bits(mask, payload);
    check_capacity(bits.len() - LEN_BITS, available)?;

    let b = basis();
    let y_plane = luma(rgba);
    let mut delta_y = alloc::vec![0f32; y_plane.len()];
    let mut slot_iter = slots.iter();
    for (i, &bit) in bits.iter().enumerate() {
        for &slot in slot_iter.by_ref().take(reps(i)) {
            let dither = prng.unit_f32() * DELTA;
            let c = coefficient(&g, &b, &y_plane, slot);
            let offset = dither + bit as f32 * DELTA / 2.0;
            let target = ((c - offset) / DELTA).round() * DELTA + offset;
            let (block, nat) = (slot as usize / 15, MID_BAND[slot as usize % 15]);
            let (u, v) = (nat / 8, nat % 8);
            for y in 0..8 {
                for x in 0..8 {
                    delta_y[pixel(&g, block, y, x)] += (target - c) * b[u][y] * b[v][x];
                }
            }
        }
    }
    for (p, d) in rgba.chunks_exact_mut(4).zip(delta_y) {
        for ch in &mut p[..3] {
            *ch = (*ch as f32 + d).round().clamp(0.0, 255.0) as u8;
        }
    }
    Ok(())
}

/// Extracts a payload from `rgba`; `NotFound` if the length prefix is implausible.
pub fn extract(key: &DerivedKey, rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, StegoError> {
    let available = capacity_bits(rgba, width, height)?;
    let g = grid(rgba, width, height)?;
    let (mask, slots, mut prng) = traversal(key, width, height, g.blocks);
    let b = basis();
    let y_plane = luma(rgba);
    let mut slot_iter = slots.iter();
    let mut read_bit = |i: usize| -> u8 {
        let mut score = 0.0f32;
        for &slot in slot_iter.by_ref().take(reps(i)) {
            let dither = prng.unit_f32() * DELTA;
            let phase = (coefficient(&g, &b, &y_plane, slot) - dither) / DELTA;
            score += (2.0 * PI * phase).cos();
        }
        (score < 0.0) as u8
    };

    let header: Vec<u8> = (0..LEN_BITS).map(&mut read_bit).collect();
    let len = decode_len(mask, &header);
    if len == 0 || len > available / 8 {
        return Err(StegoError::NotFound);
    }
    let body: Vec<u8> = (LEN_BITS..LEN_BITS + len * 8).map(read_bit).collect();
    Ok(bits_to_bytes(&body))
}
