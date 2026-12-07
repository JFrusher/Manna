//! Steganalysis benchmark: Sample Pair Analysis (Dumitrescu, Wu & Wang 2003) against
//! the PNG LSB engine on real photos. Run with `--nocapture` to see the table.
//!
//! SPA estimates the fraction of LSB-replaced samples. It is first calibrated on random
//! LSB replacement at known rates, so its readings on Manna carriers can be trusted. The
//! attacker is given the eligible-pixel map: it needs no key (masked-luma Sobel).

use manna_core::corpus::BENCH_FIXTURE_10KB;
use manna_core::stego::lsb;
use manna_core::{derive_stego_key, pack_frame, KdfProfile, RsConfig, StaticDict, DEFAULT_BPE_COUNT};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn photo(name: &str) -> (Vec<u8>, u32, u32) {
    let bytes = std::fs::read(format!("{FIXTURES}{name}")).unwrap();
    let mut dec = jpeg_decoder::Decoder::new(&bytes[..]);
    let rgb = dec.decode().unwrap();
    let info = dec.info().unwrap();
    (rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(), info.width as u32, info.height as u32)
}

/// SPA estimate of the LSB-replacement rate over horizontal pixel pairs (R, G, B pooled).
/// `use_pixel` restricts the pairs to those whose two pixels both pass.
fn spa(rgba: &[u8], w: u32, h: u32, use_pixel: &dyn Fn(usize) -> bool) -> f64 {
    let (mut x, mut y, mut k, mut n) = (0f64, 0f64, 0f64, 0f64);
    for row in 0..h as usize {
        for col in 0..w as usize - 1 {
            let (a, b) = (row * w as usize + col, row * w as usize + col + 1);
            if !use_pixel(a) || !use_pixel(b) {
                continue;
            }
            for c in 0..3 {
                let (r, s) = (rgba[a * 4 + c] as i32, rgba[b * 4 + c] as i32);
                n += 1.0;
                if (s % 2 == 0 && r < s) || (s % 2 == 1 && r > s) { x += 1.0; }
                if (s % 2 == 0 && r > s) || (s % 2 == 1 && r < s) { y += 1.0; }
                if r >> 1 == s >> 1 { k += 1.0; }
            }
        }
    }
    let (a, b, c) = (2.0 * k, 2.0 * (2.0 * x - n), y - x);
    let disc = (b * b - 4.0 * a * c).max(0.0).sqrt();
    let beta = ((-b + disc) / (2.0 * a)).min((-b - disc) / (2.0 * a));
    2.0 * beta // beta is the fraction of flipped LSBs; the replacement rate is twice that
}

/// Replaces the LSB of each colour sample with a random bit at `rate`.
fn random_lsb(rgba: &mut [u8], rate: f64, use_pixel: &dyn Fn(usize) -> bool) {
    let mut s = 0x9E37_79B9u32;
    let mut next = || { s ^= s << 13; s ^= s >> 17; s ^= s << 5; s };
    for (i, v) in rgba.iter_mut().enumerate() {
        if i % 4 != 3 && use_pixel(i / 4) && (next() as f64 / u32::MAX as f64) < rate {
            *v = (*v & !1) | (next() & 1) as u8;
        }
    }
}

#[test]
fn spa_on_lsb_carriers() {
    let dict = StaticDict::train(manna_core::corpus::TRAINING_CORPUS, DEFAULT_BPE_COUNT).unwrap();
    let key = derive_stego_key(b"grace-and-peace", KdfProfile::FastTest).unwrap();
    let all = |_: usize| true;
    for name in ["sunrise.jpg", "crew.jpg"] {
        let (cover, w, h) = photo(name);
        let mut mask = vec![false; (w * h) as usize];
        lsb::eligible_pixels(&cover, w, h).iter().for_each(|&i| mask[i as usize] = true);
        let eligible = |i: usize| mask[i];

        // Calibration: SPA must read known random-LSB rates within 0.05.
        for rate in [0.1, 0.3, 0.5] {
            let mut t = cover.clone();
            random_lsb(&mut t, rate, &all);
            let (got, base) = (spa(&t, w, h, &all), spa(&cover, w, h, &all));
            println!("[SPA calib {name}] rate {rate:.1}: estimate {got:.3} (cover {base:.3})");
            assert!((got - base - rate).abs() < 0.05, "SPA miscalibrated: {got} vs {rate} + {base}");
        }

        let cap = lsb::capacity_bits(&cover, w, h).unwrap() / 8;
        let small = pack_frame(&dict, BENCH_FIXTURE_10KB[..2000].as_bytes(), b"p", &[1; 16], &[2; 12], 1, 0, 1, 0, KdfProfile::FastTest, RsConfig::STANDARD_255_223).unwrap();
        let mut payloads = vec![("2 KB text", small)];
        // Ciphertext is uniformly random; a constant fill would bias the LSB statistics.
        let mut st = 0xC0FF_EEu32;
        let random: Vec<u8> = (0..cap - 8).map(|_| { st ^= st << 13; st ^= st >> 17; st ^= st << 5; (st >> 11) as u8 }).collect();
        payloads.push(("full capacity", random));
        let (c_all, c_el) = (spa(&cover, w, h, &all), spa(&cover, w, h, &eligible));
        println!("[SPA {name}] {w}x{h}, {} eligible px, capacity {cap} B | cover: whole {c_all:.4}, eligible {c_el:.4}", mask.iter().filter(|&&m| m).count());
        for (label, payload) in payloads {
            let mut stego = cover.clone();
            lsb::embed(&key, &mut stego, w, h, &payload).unwrap();
            let (s_all, s_el) = (spa(&stego, w, h, &all), spa(&stego, w, h, &eligible));
            println!("[SPA {name}] {label:>13} ({} B, {:.3} bpp): whole {s_all:.4} ({:+.4}), eligible {s_el:.4} ({:+.4})",
                payload.len(), payload.len() as f64 * 8.0 / (w * h) as f64, s_all - c_all, s_el - c_el);
            // A typical message (a few KB of text) stays inside SPA's noise even when targeted.
            if label == "2 KB text" { assert!((s_el - c_el).abs() < 0.01, "small payload visible to SPA"); }
        }
    }
}
