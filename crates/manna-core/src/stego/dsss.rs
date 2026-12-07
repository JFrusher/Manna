//! Mode C: informed direct-sequence spread spectrum in the 3.5-7.5 kHz masking band
//! (`SPEC.md` Section 5.3).
//!
//! Each `SEGMENT`-sample block of channel 0 carries one bit on a keyed, band-limited,
//! unit-norm pseudo-noise vector `p`. The host's own projection onto `p` is replaced by
//! `+/-strength`, with `strength` proportional to the segment's energy (floored at
//! `MIN_STRENGTH`, below one LSB per sample), so silence stays silent and lossless
//! carriers decode bit-exactly: only i16 rounding (projection std ~0.29) remains.

use alloc::vec::Vec;
use core::f32::consts::PI;

use super::{bits_to_bytes, check_capacity, decode_len, envelope_bits, Prng, StegoError, LEN_BITS};
use crate::crypto::DerivedKey;

/// Samples per embedded bit.
pub const SEGMENT: usize = 256;
pub const BAND_LO_HZ: f32 = 3500.0;
pub const BAND_HI_HZ: f32 = 7500.0;
/// Watermark projection as a fraction of segment energy (-50 dB): flipping the host's own
/// projection already dominates distortion, so this only adds headroom on loud segments.
pub const ALPHA: f32 = 0.003;
/// Projection floor, in LSB units: 17x the rounding-noise std, yet peaks at ~1.15 LSB per
/// sample so fully silent segments round to at most +/-1.
pub const MIN_STRENGTH: f32 = 5.0;
/// The pass band must sit below Nyquist.
pub const MIN_SAMPLE_RATE: u32 = 16_000;

const FIR_TAPS: usize = 31;
const TAG: &[u8] = b"manna-dsss-v1";

/// Hamming-windowed sinc band-pass FIR for `BAND_LO_HZ..BAND_HI_HZ`.
fn band_pass(sample_rate: u32) -> [f32; FIR_TAPS] {
    let (f1, f2) = (BAND_LO_HZ / sample_rate as f32, BAND_HI_HZ / sample_rate as f32);
    let sinc = |x: f32| if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) };
    let mut h = [0f32; FIR_TAPS];
    for (n, v) in h.iter_mut().enumerate() {
        let m = n as f32 - (FIR_TAPS - 1) as f32 / 2.0;
        let window = 0.54 - 0.46 * (2.0 * PI * n as f32 / (FIR_TAPS - 1) as f32).cos();
        *v = window * (2.0 * f2 * sinc(2.0 * f2 * m) - 2.0 * f1 * sinc(2.0 * f1 * m));
    }
    h
}

/// Next keyed chip sequence, band-passed and normalised to unit length.
fn pn_vector(prng: &mut Prng, h: &[f32; FIR_TAPS]) -> [f32; SEGMENT] {
    let mut chips = [0f32; SEGMENT];
    for c in chips.iter_mut() {
        *c = if prng.next_u32() & 1 == 0 { 1.0 } else { -1.0 };
    }
    let half = FIR_TAPS / 2;
    let mut p = [0f32; SEGMENT];
    for (i, out) in p.iter_mut().enumerate() {
        for (j, &tap) in h.iter().enumerate() {
            if let Some(&c) = (i + j).checked_sub(half).and_then(|k| chips.get(k)) {
                *out += tap * c;
            }
        }
    }
    let norm = p.iter().map(|v| v * v).sum::<f32>().sqrt();
    p.iter_mut().for_each(|v| *v /= norm);
    p
}

struct Layout {
    channels: usize,
    segments: usize,
}

fn layout(pcm: &[i16], channels: u16, sample_rate: u32) -> Result<Layout, StegoError> {
    let ch = channels as usize;
    if ch == 0 || pcm.len() % ch != 0 || sample_rate < MIN_SAMPLE_RATE {
        return Err(StegoError::InvalidCarrier);
    }
    Ok(Layout { channels: ch, segments: pcm.len() / ch / SEGMENT })
}

/// Safe payload capacity in bits (one bit per segment, minus the length prefix).
pub fn capacity_bits(pcm: &[i16], channels: u16, sample_rate: u32) -> Result<usize, StegoError> {
    Ok(layout(pcm, channels, sample_rate)?.segments.saturating_sub(LEN_BITS))
}

/// Keyed traversal: whitening mask, shuffled segment order, and the PN stream.
fn traversal(key: &DerivedKey, pcm_len: usize, channels: u16, sample_rate: u32, segments: usize) -> (u32, Vec<u32>, Prng) {
    let mut prng = Prng::new(key, TAG, &[sample_rate, channels as u32, pcm_len as u32]);
    let mask = prng.next_u32();
    let mut order: Vec<u32> = (0..segments as u32).collect();
    prng.shuffle(&mut order);
    (mask, order, prng)
}

fn sample_index(l: &Layout, segment: u32, i: usize) -> usize {
    (segment as usize * SEGMENT + i) * l.channels
}

fn projection(l: &Layout, pcm: &[i16], segment: u32, p: &[f32; SEGMENT]) -> f32 {
    p.iter().enumerate().map(|(i, &pv)| pcm[sample_index(l, segment, i)] as f32 * pv).sum()
}

/// Embeds `payload` in place into interleaved 16-bit PCM (channel 0 carries the data).
pub fn embed(
    key: &DerivedKey,
    pcm: &mut [i16],
    channels: u16,
    sample_rate: u32,
    payload: &[u8],
) -> Result<(), StegoError> {
    let l = layout(pcm, channels, sample_rate)?;
    let available = capacity_bits(pcm, channels, sample_rate)?;
    let (mask, order, mut prng) = traversal(key, pcm.len(), channels, sample_rate, l.segments);
    let bits = envelope_bits(mask, payload);
    check_capacity(bits.len() - LEN_BITS, available)?;
    let h = band_pass(sample_rate);

    for (&bit, &seg) in bits.iter().zip(order.iter()) {
        let p = pn_vector(&mut prng, &h);
        let proj = projection(&l, pcm, seg, &p);
        let energy = (0..SEGMENT)
            .map(|i| (pcm[sample_index(&l, seg, i)] as f32).powi(2))
            .sum::<f32>()
            .sqrt();
        let strength = (ALPHA * energy).max(MIN_STRENGTH);
        let sign = if bit == 0 { 1.0 } else { -1.0 };
        if proj * sign >= strength {
            continue; // host already carries the bit with margin: zero distortion
        }
        let shift = sign * strength - proj;
        for (i, &pv) in p.iter().enumerate() {
            let s = &mut pcm[sample_index(&l, seg, i)];
            *s = (*s as f32 + shift * pv).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        }
    }
    Ok(())
}

/// Extracts a payload from interleaved 16-bit PCM; `NotFound` if the length prefix is implausible.
pub fn extract(key: &DerivedKey, pcm: &[i16], channels: u16, sample_rate: u32) -> Result<Vec<u8>, StegoError> {
    let l = layout(pcm, channels, sample_rate)?;
    let available = capacity_bits(pcm, channels, sample_rate)?;
    if l.segments < LEN_BITS {
        return Err(StegoError::NotFound);
    }
    let (mask, order, mut prng) = traversal(key, pcm.len(), channels, sample_rate, l.segments);
    let h = band_pass(sample_rate);
    let mut segs = order.iter();
    let mut read_bit = |_| -> u8 {
        let p = pn_vector(&mut prng, &h);
        (projection(&l, pcm, *segs.next().unwrap(), &p) < 0.0) as u8
    };
    let header: Vec<u8> = (0..LEN_BITS).map(&mut read_bit).collect();
    let len = decode_len(mask, &header);
    if len == 0 || len > available / 8 {
        return Err(StegoError::NotFound);
    }
    let body: Vec<u8> = (0..len * 8).map(read_bit).collect();
    Ok(bits_to_bytes(&body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_segment_floor_rounds_to_at_most_one_lsb() {
        let key = DerivedKey::from_bytes([3; 32]);
        let mut prng = Prng::new(&key, TAG, &[44_100]);
        for rate in [16_000, 44_100, 48_000] {
            let h = band_pass(rate);
            let peak = (0..2000)
                .map(|_| pn_vector(&mut prng, &h).iter().fold(0f32, |m, v| m.max(v.abs())))
                .fold(0f32, f32::max);
            std::println!("rate {rate}: max |p| = {peak}, floor peak = {}", peak * MIN_STRENGTH);
            assert!(peak * MIN_STRENGTH < 1.25);
        }
    }
}
