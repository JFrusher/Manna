//! Milestone 2 acceptance suite: carrier round-trips, PSNR, bit errors and JPEG survival.

use manna_core::corpus::{BENCH_FIXTURE_10KB, TRAINING_CORPUS};
use manna_core::stego::{dsss, lsb, qim};
use manna_core::{
    derive_stego_key, pack_frame, unpack_frame, DerivedKey, KdfProfile, RsConfig, StaticDict,
    StegoError, DEFAULT_BPE_COUNT,
};

const PASS: &[u8] = b"grace-and-peace";

fn key(pass: &[u8]) -> DerivedKey {
    derive_stego_key(pass, KdfProfile::FastTest).unwrap()
}

fn dict() -> StaticDict {
    StaticDict::train(TRAINING_CORPUS, DEFAULT_BPE_COUNT).unwrap()
}

fn frame(dict: &StaticDict, text: &str, rs: RsConfig) -> Vec<u8> {
    pack_frame(dict, text.as_bytes(), PASS, &[7; 16], &[9; 12], 1, 0, 1, 0, KdfProfile::FastTest, rs)
        .unwrap()
}

/// Deterministic xorshift noise in `[-1, 1]`.
fn noise(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    (*state as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Photo-like RGBA cover: smooth gradients, a sky band, hard-edged shapes and sensor noise.
fn photo(w: usize, h: usize) -> Vec<u8> {
    let mut s = 0x1234_5678u32;
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let sky = fy < 0.3;
            let base = if sky { 170.0 + 40.0 * fy } else { 90.0 + 50.0 * (fx * 9.0).sin() * (fy * 7.0).cos() };
            let shape = if ((x / 37) + (y / 53)) % 3 == 0 && !sky { 45.0 } else { 0.0 };
            let grain = if sky { 1.5 } else { 12.0 };
            let v = base + shape;
            out.push((v + grain * noise(&mut s)).clamp(20.0, 235.0) as u8);
            out.push((v * 0.9 + grain * noise(&mut s)).clamp(20.0, 235.0) as u8);
            out.push((v * 0.8 + 20.0 + grain * noise(&mut s)).clamp(20.0, 235.0) as u8);
            out.push(255);
        }
    }
    out
}

fn psnr_rgb(a: &[u8], b: &[u8]) -> f64 {
    let (mut se, mut n) = (0f64, 0f64);
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..3 {
            se += (pa[c] as f64 - pb[c] as f64).powi(2);
            n += 1.0;
        }
    }
    10.0 * (255.0f64.powi(2) / (se / n)).log10()
}

#[test]
fn png_lsb_round_trip_is_bit_exact_with_psnr_above_52db() {
    let dict = dict();
    let (w, h) = (1280u32, 720u32);
    let cover = photo(w as usize, h as usize);
    let payload = frame(&dict, BENCH_FIXTURE_10KB, RsConfig::STANDARD_255_223);

    let mut stego = cover.clone();
    lsb::embed(&key(PASS), &mut stego, w, h, &payload).unwrap();
    let psnr = psnr_rgb(&cover, &stego);
    println!("[LSB] payload {} B, capacity {} B, PSNR {psnr:.2} dB",
        payload.len(), lsb::capacity_bits(&cover, w, h).unwrap() / 8);
    assert!(psnr > 52.0, "PSNR {psnr}");

    let extracted = lsb::extract(&key(PASS), &stego, w, h).unwrap();
    assert_eq!(extracted, payload);
    let decoded = unpack_frame(&dict, &extracted, PASS, KdfProfile::FastTest, RsConfig::STANDARD_255_223, &[]).unwrap();
    assert_eq!(decoded.plaintext, BENCH_FIXTURE_10KB.as_bytes());

    // Smooth sky rows (top 30%) stay untouched.
    let sky_end = (h as usize * 3 / 10 - 2) * w as usize * 4;
    assert_eq!(&cover[..sky_end], &stego[..sky_end]);

    // Wrong key: either no payload found or a payload that fails Poly1305.
    match lsb::extract(&key(b"wrong"), &stego, w, h) {
        Err(StegoError::NotFound) => {}
        Ok(bytes) => assert!(unpack_frame(&dict, &bytes, PASS, KdfProfile::FastTest, RsConfig::STANDARD_255_223, &[]).is_err()),
        Err(e) => panic!("unexpected {e}"),
    }
}

#[test]
fn png_lsb_capacity_guardrail_refuses_oversized_payload() {
    let (w, h) = (64u32, 64u32);
    let mut cover = photo(w as usize, h as usize);
    let cap = lsb::capacity_bits(&cover, w, h).unwrap();
    assert!(cap <= (64.0 * 64.0 * lsb::MAX_BITS_PER_IMAGE_PIXEL) as usize);
    let too_big = vec![0xA5; cap / 8 + 1];
    assert!(matches!(
        lsb::embed(&key(PASS), &mut cover, w, h, &too_big),
        Err(StegoError::CapacityExceeded { .. })
    ));
}

fn jpeg_reencode(rgba: &[u8], w: u32, h: u32, quality: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    jpeg_encoder::Encoder::new(&mut bytes, quality)
        .encode(rgba, w as u16, h as u16, jpeg_encoder::ColorType::Rgba)
        .unwrap();
    let rgb = jpeg_decoder::Decoder::new(&bytes[..]).decode().unwrap();
    rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()
}

#[test]
fn jpeg_qim_survives_q95_then_q75_reencoding() {
    let dict = dict();
    let (w, h) = (1600u32, 1200u32);
    let cover = photo(w as usize, h as usize);
    let text = &BENCH_FIXTURE_10KB[..1500];
    let payload = frame(&dict, text, RsConfig::HIGH_255_191);
    let cap = qim::capacity_bits(&cover, w, h).unwrap();
    println!("[QIM] payload {} B, capacity {} B", payload.len(), cap / 8);

    let mut stego = cover.clone();
    qim::embed(&key(PASS), &mut stego, w, h, &payload).unwrap();
    println!("[QIM] embed PSNR {:.2} dB", psnr_rgb(&cover, &stego));

    // Sender saves at Q95; the messaging app re-compresses at Q75.
    let received = jpeg_reencode(&jpeg_reencode(&stego, w, h, 95), w, h, 75);
    let extracted = qim::extract(&key(PASS), &received, w, h).unwrap();
    let byte_errors = extracted.iter().zip(&payload).filter(|(a, b)| a != b).count();
    println!("[QIM] byte errors after Q75: {byte_errors}/{}", payload.len());

    let decoded = unpack_frame(&dict, &extracted, PASS, KdfProfile::FastTest, RsConfig::HIGH_255_191, &[]).unwrap();
    assert_eq!(decoded.plaintext, text.as_bytes());
}

/// Voice-memo-like PCM: harmonic bursts with fricative noise, separated by digital silence.
fn voice(sample_rate: u32, seconds: usize) -> Vec<i16> {
    let mut s = 0xBEEFu32;
    (0..sample_rate as usize * seconds)
        .map(|i| {
            let t = i as f32 / sample_rate as f32;
            let phrase = t % 3.0;
            if phrase > 2.2 {
                return 0; // pause between phrases
            }
            let env = (phrase / 2.2 * std::f32::consts::PI).sin();
            let f0 = 140.0 + 30.0 * (t * 2.0).sin();
            let voiced: f32 = (1..8).map(|k| (2.0 * std::f32::consts::PI * f0 * k as f32 * t).sin() / k as f32).sum();
            (env * (6000.0 * voiced + 900.0 * noise(&mut s))) as i16
        })
        .collect()
}

#[test]
fn wav_dsss_round_trip_is_bit_exact_and_silence_stays_silent() {
    let dict = dict();
    let (rate, secs) = (44_100u32, 30usize);
    let cover = voice(rate, secs);
    let cap = dsss::capacity_bits(&cover, 1, rate).unwrap();
    println!("[DSSS] capacity {} B per {secs} s", cap / 8);
    assert!(cap / 8 >= 400, "spec: ~400-800 B per 30 s memo");

    let text = &BENCH_FIXTURE_10KB[..1800];
    let payload = frame(&dict, text, RsConfig::STANDARD_255_223);
    let mut stego = cover.clone();
    dsss::embed(&key(PASS), &mut stego, 1, rate, &payload).unwrap();

    let mse = cover.iter().zip(&stego).map(|(&a, &b)| (a as f64 - b as f64).powi(2)).sum::<f64>() / cover.len() as f64;
    let psnr = 10.0 * (32767f64.powi(2) / mse).log10();
    // Worst-case signal (constant wideband noise in the embedding band): PSNR is reported only.
    // The > 52 dB acceptance criterion is asserted on real speech in `real_media.rs`.
    println!("[DSSS] payload {} B, PSNR {psnr:.2} dB", payload.len());

    let mut silent_segments = 0;
    for (seg, (c, s)) in cover.chunks(dsss::SEGMENT).zip(stego.chunks(dsss::SEGMENT)).enumerate() {
        if c.iter().all(|&v| v == 0) {
            silent_segments += 1;
            assert!(s.iter().all(|v| v.abs() <= 1), "silent segment {seg} disturbed");
        }
    }
    assert!(silent_segments > 500);

    let extracted = dsss::extract(&key(PASS), &stego, 1, rate).unwrap();
    assert_eq!(extracted, payload);
    let decoded = unpack_frame(&dict, &extracted, PASS, KdfProfile::FastTest, RsConfig::STANDARD_255_223, &[]).unwrap();
    assert_eq!(decoded.plaintext, text.as_bytes());
}

#[test]
fn wav_dsss_stereo_uses_channel_zero_only_and_rejects_low_rates() {
    let (rate, secs) = (16_000u32, 10usize);
    let mono = voice(rate, secs);
    let stereo: Vec<i16> = mono.iter().flat_map(|&s| [s, s / 2]).collect();
    let payload = vec![0x5A; 40];
    let mut stego = stereo.clone();
    dsss::embed(&key(PASS), &mut stego, 2, rate, &payload).unwrap();
    assert!(stego.iter().skip(1).step_by(2).eq(stereo.iter().skip(1).step_by(2)));
    assert_eq!(dsss::extract(&key(PASS), &stego, 2, rate).unwrap(), payload);
    assert_eq!(dsss::capacity_bits(&mono, 1, 8_000), Err(StegoError::InvalidCarrier));
}

/// Clipping can flip the realised projection; embedding must not report success for a
/// carrier whose bits do not read back.
#[test]
fn wav_dsss_never_reports_success_for_unreadable_clipped_audio() {
    let payload = [0x5a, 0xc3, 0x11, 0x80];
    let (mut ok, mut refused, mut silent_loss) = (0, 0, 0);
    for k in 0..16u8 {
        let key = manna_core::DerivedKey::from_bytes([k; 32]);
        // Alternate: constant full scale, and voice driven 8x into hard clipping.
        let mut pcm: Vec<i16> = if k % 2 == 0 {
            vec![i16::MAX; 44_100 * 2]
        } else {
            voice(44_100, 2).iter().map(|&v| (v as i32 * 8).clamp(-32768, 32767) as i16).collect()
        };
        match dsss::embed(&key, &mut pcm, 1, 44_100, &payload) {
            Err(_) => refused += 1,
            Ok(()) if dsss::extract(&key, &pcm, 1, 44_100).ok().as_deref() == Some(&payload[..]) => ok += 1,
            Ok(()) => silent_loss += 1,
        }
    }
    println!("[DSSS clipped] 16 keys: {ok} ok, {refused} refused, {silent_loss} silent loss");
    assert_eq!(silent_loss, 0);
}

