//! Writes the raw images behind the README's before/after figure:
//! Psalm 23 embedded into a real photo by the real LSB engine.
//! Usage: cargo run --release -p manna-core --example readme_assets -- <out-dir>

use manna_core::stego::lsb;
use manna_core::{compress, derive_stego_key, pack_frame, png, KdfProfile, RsConfig, StaticDict, DEFAULT_BPE_COUNT};

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("usage: readme_assets <out-dir>"));
    std::fs::create_dir_all(&out).unwrap();
    let root = env!("CARGO_MANIFEST_DIR");
    let text = std::fs::read(format!("{root}/../../docs/assets/psalm23.md")).unwrap();
    let jpg = std::fs::read(format!("{root}/tests/fixtures/sunrise.jpg")).unwrap();
    let mut dec = jpeg_decoder::Decoder::new(&jpg[..]);
    let rgb = dec.decode().unwrap();
    let (w, h) = { let i = dec.info().unwrap(); (i.width as u32, i.height as u32) };
    let cover: Vec<u8> = rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();

    let pass = b"still waters";
    let dict = StaticDict::train(manna_core::corpus::TRAINING_CORPUS, DEFAULT_BPE_COUNT).unwrap();
    let compressed = compress(&dict, &text).unwrap();
    let frame = pack_frame(&dict, &text, pass, &[23; 16], &[7; 12], 23, 0, 1, 0, KdfProfile::Production, RsConfig::STANDARD_255_223).unwrap();
    let key = derive_stego_key(pass, KdfProfile::Production).unwrap();
    let mut stego = cover.clone();
    lsb::embed(&key, &mut stego, w, h, &frame).unwrap();
    assert_eq!(lsb::extract(&key, &stego, w, h).unwrap(), frame);

    let eligible_px = lsb::eligible_pixels(&cover, w, h);
    let eligible = eligible_px.len();
    let mut mask = vec![0u8; cover.len()];
    for &i in &eligible_px { mask[i as usize * 4..i as usize * 4 + 4].copy_from_slice(&[255; 4]); }
    std::fs::write(out.join("eligible.png"), png::encode(w, h, &mask).unwrap()).unwrap();
    let changed = cover.chunks_exact(4).zip(stego.chunks_exact(4)).filter(|(a, b)| a != b).count();
    let max_delta = cover.iter().zip(&stego).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    std::fs::write(out.join("cover.png"), png::encode(w, h, &cover).unwrap()).unwrap();
    std::fs::write(out.join("stego.png"), png::encode(w, h, &stego).unwrap()).unwrap();
    std::fs::write(out.join("stats.json"), format!(
        "{{\"width\":{w},\"height\":{h},\"text_bytes\":{},\"compressed_bytes\":{},\"frame_bytes\":{},\"eligible_pixels\":{eligible},\"changed_pixels\":{changed},\"max_delta\":{max_delta},\"compressed_hex\":\"{}\",\"frame_hex\":\"{}\",\"cipher_hex\":\"{}\"}}\n",
        text.len(), compressed.len(), frame.len(),
        compressed.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>(),
        frame.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>(),
        // Ciphertext starts after salt (16), nonce (12) and the encrypted header (12).
        frame[40..64].iter().map(|b| format!("{b:02x}")).collect::<String>())).unwrap();
    println!("{}", std::fs::read_to_string(out.join("stats.json")).unwrap());
}
