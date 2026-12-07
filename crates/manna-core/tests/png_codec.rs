//! PNG codec cross-checked against the independent `png` crate.

use manna_core::png::{decode, encode, PngError};

fn reference_png(w: u32, h: u32, color: png::ColorType, filter: png::FilterType, data: &[u8], plte: Option<(&[u8], &[u8])>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(color);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_filter(filter);
    if let Some((p, t)) = plte {
        enc.set_palette(p.to_vec());
        enc.set_trns(t.to_vec());
    }
    enc.write_header().unwrap().write_image_data(data).unwrap();
    out
}

fn noise(n: usize, seed: u32) -> Vec<u8> {
    let mut s = seed;
    (0..n).map(|_| { s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (s >> 24) as u8 }).collect()
}

#[test]
fn decodes_every_8bit_colour_type_and_filter() {
    let (w, h) = (37u32, 23u32);
    let n = (w * h) as usize;
    let filters = [png::FilterType::NoFilter, png::FilterType::Sub, png::FilterType::Up, png::FilterType::Avg, png::FilterType::Paeth];
    for (fi, &filter) in filters.iter().enumerate() {
        let rgba = noise(n * 4, fi as u32 + 1);
        let img = decode(&reference_png(w, h, png::ColorType::Rgba, filter, &rgba, None)).unwrap();
        assert_eq!((img.width, img.height, &img.pixels), (w, h, &rgba));

        let rgb = noise(n * 3, fi as u32 + 10);
        let img = decode(&reference_png(w, h, png::ColorType::Rgb, filter, &rgb, None)).unwrap();
        assert!(img.pixels.chunks(4).zip(rgb.chunks(3)).all(|(a, b)| a[..3] == *b && a[3] == 255));

        let grey = noise(n, fi as u32 + 20);
        let img = decode(&reference_png(w, h, png::ColorType::Grayscale, filter, &grey, None)).unwrap();
        assert!(img.pixels.chunks(4).zip(&grey).all(|(a, &g)| a == [g, g, g, 255]));

        let ga = noise(n * 2, fi as u32 + 30);
        let img = decode(&reference_png(w, h, png::ColorType::GrayscaleAlpha, filter, &ga, None)).unwrap();
        assert!(img.pixels.chunks(4).zip(ga.chunks(2)).all(|(a, g)| a == [g[0], g[0], g[0], g[1]]));

        let palette = noise(16 * 3, 99);
        let trns = [0u8, 128];
        let idx: Vec<u8> = noise(n, fi as u32 + 40).iter().map(|v| v % 16).collect();
        let img = decode(&reference_png(w, h, png::ColorType::Indexed, filter, &idx, Some((&palette, &trns)))).unwrap();
        for (a, &i) in img.pixels.chunks(4).zip(&idx) {
            let i = i as usize;
            assert_eq!(a[..3], palette[i * 3..i * 3 + 3]);
            assert_eq!(a[3], *trns.get(i).unwrap_or(&255));
        }
    }
}

#[test]
fn encoder_output_is_read_back_exactly_by_reference_decoder() {
    let (w, h) = (64u32, 48u32);
    let rgba = noise((w * h * 4) as usize, 7);
    let file = encode(w, h, &rgba).unwrap();
    let mut reader = png::Decoder::new(&file[..]).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    reader.next_frame(&mut buf).unwrap();
    assert_eq!(buf, rgba);
    assert_eq!(decode(&file).unwrap().pixels, rgba);
}

#[test]
fn rejects_corrupt_and_unsupported_files() {
    let file = encode(4, 4, &[9u8; 64]).unwrap();
    let mut bad_crc = file.clone();
    bad_crc[20] ^= 1;
    assert_eq!(decode(&bad_crc), Err(PngError::Corrupt));
    assert_eq!(decode(&file[..file.len() - 20]), Err(PngError::Corrupt));
    assert_eq!(decode(b"GIF89a.........."), Err(PngError::NotPng));

    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, 2, 2);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Sixteen);
    enc.write_header().unwrap().write_image_data(&[0u8; 24]).unwrap();
    assert_eq!(decode(&out), Err(PngError::Unsupported));
}
