//! Carrier engines on real public-domain media (see `tests/fixtures/SOURCES.md`).

use manna_core::corpus::BENCH_FIXTURE_10KB;
use manna_core::stego::{dsss, lsb, qim};
use manna_core::{
    derive_stego_key, pack_frame, unpack_frame, DerivedKey, KdfProfile, RsConfig, StaticDict,
    DEFAULT_BPE_COUNT,
};

const PASS: &[u8] = b"grace-and-peace";
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn key() -> DerivedKey {
    derive_stego_key(PASS, KdfProfile::FastTest).unwrap()
}

fn dict() -> StaticDict {
    StaticDict::train(manna_core::corpus::TRAINING_CORPUS, DEFAULT_BPE_COUNT).unwrap()
}

fn frame(dict: &StaticDict, text: &str, rs: RsConfig) -> Vec<u8> {
    pack_frame(dict, text.as_bytes(), PASS, &[1; 16], &[2; 12], 9, 0, 1, 0, KdfProfile::FastTest, rs).unwrap()
}

fn photo(name: &str) -> (Vec<u8>, u32, u32) {
    let bytes = std::fs::read(format!("{FIXTURES}{name}")).unwrap();
    let mut dec = jpeg_decoder::Decoder::new(&bytes[..]);
    let rgb = dec.decode().unwrap();
    let info = dec.info().unwrap();
    let rgba = rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    (rgba, info.width as u32, info.height as u32)
}

fn jpeg_reencode(rgba: &[u8], w: u32, h: u32, quality: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    jpeg_encoder::Encoder::new(&mut bytes, quality)
        .encode(rgba, w as u16, h as u16, jpeg_encoder::ColorType::Rgba)
        .unwrap();
    let rgb = jpeg_decoder::Decoder::new(&bytes[..]).decode().unwrap();
    rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()
}

fn psnr_rgb(a: &[u8], b: &[u8]) -> f64 {
    let se: f64 = a.chunks_exact(4).zip(b.chunks_exact(4))
        .map(|(x, y)| (0..3).map(|c| (x[c] as f64 - y[c] as f64).powi(2)).sum::<f64>())
        .sum();
    10.0 * (255f64.powi(2) / (se / (a.len() / 4 * 3) as f64)).log10()
}

#[test]
fn lsb_on_real_photos_is_bit_exact_above_52db() {
    let dict = dict();
    let payload = frame(&dict, BENCH_FIXTURE_10KB, RsConfig::STANDARD_255_223);
    for name in ["sunrise.jpg", "crew.jpg"] {
        let (cover, w, h) = photo(name);
        let mut stego = cover.clone();
        lsb::embed(&key(), &mut stego, w, h, &payload).unwrap();
        let psnr = psnr_rgb(&cover, &stego);
        println!("[LSB {name}] {w}x{h}, capacity {} B, payload {} B, PSNR {psnr:.2} dB",
            lsb::capacity_bits(&cover, w, h).unwrap() / 8, payload.len());
        assert!(psnr > 52.0);
        assert_eq!(lsb::extract(&key(), &stego, w, h).unwrap(), payload);
    }
}

#[test]
fn qim_on_real_photos_survives_messaging_recompression() {
    let dict = dict();
    for name in ["sunrise.jpg", "crew.jpg"] {
        let (cover, w, h) = photo(name);
        let cap = qim::capacity_bits(&cover, w, h).unwrap() / 8;
        // Fill ~90% of the safe capacity with commentary.
        let mut text = BENCH_FIXTURE_10KB;
        let mut payload = frame(&dict, text, RsConfig::HIGH_255_191);
        while payload.len() > cap * 9 / 10 {
            text = &text[..text.len() * 4 / 5];
            payload = frame(&dict, text, RsConfig::HIGH_255_191);
        }
        let mut stego = cover.clone();
        qim::embed(&key(), &mut stego, w, h, &payload).unwrap();
        let psnr = psnr_rgb(&cover, &stego);

        for (label, q) in [("Q75", 75u8), ("Q70", 70)] {
            let received = jpeg_reencode(&jpeg_reencode(&stego, w, h, 95), w, h, q);
            let extracted = qim::extract(&key(), &received, w, h).unwrap();
            let errors = extracted.iter().zip(&payload).filter(|(a, b)| a != b).count();
            println!("[QIM {name}] {w}x{h}, capacity {cap} B, payload {} B, PSNR {psnr:.2} dB, {label}: {errors} byte errors before RS",
                payload.len());
            let decoded = unpack_frame(&dict, &extracted, PASS, KdfProfile::FastTest, RsConfig::HIGH_255_191, &[]).unwrap();
            assert_eq!(decoded.plaintext, text.as_bytes());
        }
    }
}

fn speech() -> Vec<i16> {
    let mut r = claxon::FlacReader::open(format!("{FIXTURES}speech_16k.flac")).unwrap();
    assert_eq!(r.streaminfo().sample_rate, 16_000);
    r.samples().map(|s| s.unwrap() as i16).collect()
}

#[test]
fn dsss_on_real_speech_is_bit_exact_above_52db() {
    let dict = dict();
    let cover = speech();
    let cap = dsss::capacity_bits(&cover, 1, 16_000).unwrap() / 8;
    let mut text = BENCH_FIXTURE_10KB;
    let mut payload = frame(&dict, text, RsConfig::STANDARD_255_223);
    while payload.len() > cap {
        text = &text[..text.len() * 4 / 5];
        payload = frame(&dict, text, RsConfig::STANDARD_255_223);
    }
    let mut stego = cover.clone();
    dsss::embed(&key(), &mut stego, 1, 16_000, &payload).unwrap();
    let mse = cover.iter().zip(&stego).map(|(&a, &b)| (a as f64 - b as f64).powi(2)).sum::<f64>() / cover.len() as f64;
    let psnr = 10.0 * (32767f64.powi(2) / mse).log10();
    println!("[DSSS speech] capacity {cap} B, payload {} B, PSNR {psnr:.2} dB", payload.len());
    assert!(psnr > 52.0);
    assert_eq!(dsss::extract(&key(), &stego, 1, 16_000).unwrap(), payload);
}
