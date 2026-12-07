//! Robustness against hostile files: every decoder that sees bytes before authentication
//! must return an error, never panic (a panic aborts the WASM instance), on mutated input.

use manna_core::corpus::TRAINING_CORPUS;
use manna_core::stego::{dsss, lsb, qim};
use manna_core::{decompress, png, unpack_frame, DerivedKey, KdfProfile, RsConfig, StaticDict, DEFAULT_BPE_COUNT};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Flips, overwrites, truncates or extends `seed` at random.
fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut v = seed.to_vec();
    for _ in 0..1 + rng.below(8) {
        match rng.below(5) {
            0 if !v.is_empty() => { let i = rng.below(v.len()); v[i] ^= 1 << rng.below(8); }
            1 if !v.is_empty() => { let i = rng.below(v.len()); v[i] = rng.next() as u8; }
            2 if v.len() >= 4 => { let i = rng.below(v.len() - 3); v[i..i + 4].copy_from_slice(&(rng.next() as u32).to_be_bytes()); }
            3 => v.truncate(rng.below(v.len() + 1)),
            _ => v.extend((0..rng.below(64)).map(|_| rng.next() as u8)),
        }
    }
    v
}

fn small_png() -> Vec<u8> {
    let rgba: Vec<u8> = (0..16 * 12 * 4).map(|i| (i * 7) as u8).collect();
    png::encode(16, 12, &rgba).unwrap()
}

#[test]
fn png_decoder_rejects_mutations_without_panicking() {
    let mut rng = Rng(0x5eed);
    let seed = small_png();
    for _ in 0..20_000 {
        let _ = png::decode(&mutate(&mut rng, &seed));
    }
}

#[test]
fn frame_unpack_rejects_mutations_without_panicking() {
    let dict = StaticDict::train(TRAINING_CORPUS, DEFAULT_BPE_COUNT).unwrap();
    let rs = RsConfig::STANDARD_255_223;
    let seed = manna_core::pack_frame(&dict, b"# Title\n\nGrace and peace.", b"pw", &[1; 16], &[2; 12], 1, 0, 1, 0, KdfProfile::FastTest, rs).unwrap();
    let mut rng = Rng(0xf4a3);
    for _ in 0..300 {
        let _ = unpack_frame(&dict, &mutate(&mut rng, &seed), b"pw", KdfProfile::FastTest, rs, &[]);
    }
    // Post-authentication path, still worth hardening: arbitrary codec streams.
    for _ in 0..20_000 {
        let junk: Vec<u8> = (0..rng.below(300)).map(|_| rng.next() as u8).collect();
        let _ = decompress(&dict, &junk, 1 << 16);
    }
}

#[test]
fn stego_extract_survives_hostile_dimensions_and_pixels() {
    let key = DerivedKey::from_bytes([9; 32]);
    let mut rng = Rng(0xa11ce);
    for _ in 0..400 {
        let (w, h) = (rng.below(70) as u32, rng.below(70) as u32);
        let len = match rng.below(3) { 0 => (w * h * 4) as usize, 1 => rng.below(20_000), _ => (w * h * 4) as usize + 1 };
        let px: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        let _ = lsb::extract(&key, &px, w, h);
        let _ = qim::extract(&key, &px, w, h);
        let pcm: Vec<i16> = (0..rng.below(40_000)).map(|_| rng.next() as i16).collect();
        let _ = dsss::extract(&key, &pcm, rng.below(4) as u16, [8_000, 16_000, 48_000, u32::MAX][rng.below(4)]);
    }
    // Dimensions that overflow 32-bit arithmetic must be rejected, not wrap.
    for (w, h) in [(u32::MAX, 2), (65_536, 65_536), (1 << 30, 4)] {
        assert!(lsb::extract(&key, &[0; 64], w, h).is_err());
        assert!(qim::extract(&key, &[0; 64], w, h).is_err());
    }
}
