//! Writes cover/stego pairs for `tools/steganalysis/bench.py`.
//!
//! Usage: cargo run --release --example stego_bench -- <photos_dir> <out_dir>
//! For every JPEG in `photos_dir`:
//!   N.cover.png  N.lsb_small.png  N.lsb_full.png   (PNG engine, lossless)
//!   N.cover.jpg  N.qim.jpg                         (JPEG engine, both saved at Q95 like the app)
//! Payloads are random bytes (ciphertext is uniform): "small" is 510 B, the size of a
//! 2 KB text frame; "full" is the engine's whole safe capacity.

use manna_core::stego::{lsb, qim};
use manna_core::{derive_stego_key, KdfProfile};

fn random_bytes(n: usize, seed: u32) -> Vec<u8> {
    let mut s = seed | 1;
    (0..n).map(|_| { s ^= s << 13; s ^= s >> 17; s ^= s << 5; (s >> 11) as u8 }).collect()
}

fn jpeg(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 95).encode(rgba, w as u16, h as u16, jpeg_encoder::ColorType::Rgba).unwrap();
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (src, dst) = (&args[1], &args[2]);
    std::fs::create_dir_all(dst).unwrap();
    let key = derive_stego_key(b"bench key words here now", KdfProfile::FastTest).unwrap();
    let mut names: Vec<_> = std::fs::read_dir(src).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "jpg")).collect();
    names.sort();
    for (i, path) in names.iter().enumerate() {
        let stem = path.file_stem().unwrap().to_string_lossy();
        let mut dec = jpeg_decoder::Decoder::new(std::fs::File::open(path).unwrap());
        let rgb = dec.decode().unwrap();
        let info = dec.info().unwrap();
        let (w, h) = (info.width as u32, info.height as u32);
        let cover: Vec<u8> = match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
            jpeg_decoder::PixelFormat::L8 => rgb.iter().flat_map(|&v| [v, v, v, 255]).collect(),
            other => panic!("{stem}: unsupported JPEG pixel format {other:?}"),
        };
        let full = lsb::capacity_bits(&cover, w, h).unwrap() / 8;
        if full < 510 {
            println!("{stem}: skipped, PNG capacity {full} B is below the 510 B test payload");
            continue;
        }
        let out = |name: &str, bytes: Vec<u8>| std::fs::write(format!("{dst}/{stem}.{name}"), bytes).unwrap();

        out("cover.png", manna_core::png::encode(w, h, &cover).unwrap());
        for (label, n) in [("lsb_small.png", 510), ("lsb_full.png", full)] {
            let mut stego = cover.clone();
            lsb::embed(&key, &mut stego, w, h, &random_bytes(n, i as u32 * 7 + n as u32)).unwrap();
            out(label, manna_core::png::encode(w, h, &stego).unwrap());
        }

        out("cover.jpg", jpeg(&cover, w, h));
        let mut stego = cover.clone();
        let cap = qim::capacity_bits(&cover, w, h).unwrap() / 8;
        qim::embed(&key, &mut stego, w, h, &random_bytes(cap, i as u32 + 99)).unwrap();
        out("qim.jpg", jpeg(&stego, w, h));
        println!("{stem}: {w}x{h}, lsb full {full} B, qim {cap} B");
    }
}
