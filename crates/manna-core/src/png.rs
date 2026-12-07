//! Minimal PNG codec for lossless carriers.
//!
//! Decoding and encoding inside WASM (instead of a browser canvas) keeps carrier pixels
//! bit-exact even in browsers that add anti-fingerprinting noise to canvas readback.
//! Supports non-interlaced 8-bit greyscale, RGB, palette, grey+alpha and RGBA input;
//! always writes 8-bit RGBA.

use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use crate::dict::crc32_ieee;

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// Refuse images above this many pixels (64 MP) before allocating.
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PngError {
    NotPng,
    /// Valid PNG using a feature this codec does not read (16-bit, interlaced, ...).
    Unsupported,
    Corrupt,
    TooLarge,
}

impl fmt::Display for PngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPng => write!(f, "not a PNG file"),
            Self::Unsupported => write!(f, "PNG uses 16-bit or interlaced pixels"),
            Self::Corrupt => write!(f, "PNG data is corrupt"),
            Self::TooLarge => write!(f, "PNG exceeds 64 megapixels"),
        }
    }
}

/// Decoded image: 8-bit RGBA pixels, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// Decodes a PNG file to 8-bit RGBA.
pub fn decode(file: &[u8]) -> Result<Rgba, PngError> {
    if file.len() < 8 || file[..8] != SIGNATURE {
        return Err(PngError::NotPng);
    }
    let (mut width, mut height, mut color, mut seen_ihdr) = (0u32, 0u32, 0u8, false);
    let (mut palette, mut trns, mut idat) = (Vec::new(), Vec::new(), Vec::new());
    let mut pos = 8;
    loop {
        let header = file.get(pos..pos + 8).ok_or(PngError::Corrupt)?;
        let len = be32(header) as usize;
        let kind = &header[4..8];
        let data = file.get(pos + 8..pos + 8 + len).ok_or(PngError::Corrupt)?;
        let crc = file.get(pos + 8 + len..pos + 12 + len).ok_or(PngError::Corrupt)?;
        if crc32_ieee(&file[pos + 4..pos + 8 + len]) != be32(crc) {
            return Err(PngError::Corrupt);
        }
        match kind {
            b"IHDR" => {
                if len != 13 {
                    return Err(PngError::Corrupt);
                }
                (width, height, color) = (be32(data), be32(&data[4..]), data[9]);
                if data[8] != 8 || data[12] != 0 || !matches!(color, 0 | 2 | 3 | 4 | 6) {
                    return Err(PngError::Unsupported);
                }
                if width == 0 || height == 0 {
                    return Err(PngError::Corrupt);
                }
                if width as u64 * height as u64 > MAX_PIXELS {
                    return Err(PngError::TooLarge);
                }
                seen_ihdr = true;
            }
            b"PLTE" => palette = data.to_vec(),
            b"tRNS" => trns = data.to_vec(),
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    if !seen_ihdr {
        return Err(PngError::Corrupt);
    }

    let channels = match color { 0 | 3 => 1, 4 => 2, 2 => 3, _ => 4 };
    let stride = width as usize * channels;
    let expected = (stride + 1) * height as usize;
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&idat, expected)
        .map_err(|_| PngError::Corrupt)?;
    if raw.len() != expected {
        return Err(PngError::Corrupt);
    }
    let rows = unfilter(&raw, stride, channels, height as usize)?;

    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for px in rows.chunks_exact(channels) {
        match color {
            0 => pixels.extend_from_slice(&[px[0], px[0], px[0], 255]),
            4 => pixels.extend_from_slice(&[px[0], px[0], px[0], px[1]]),
            2 => pixels.extend_from_slice(&[px[0], px[1], px[2], 255]),
            6 => pixels.extend_from_slice(px),
            _ => {
                let i = px[0] as usize;
                let rgb = palette.get(i * 3..i * 3 + 3).ok_or(PngError::Corrupt)?;
                pixels.extend_from_slice(&[rgb[0], rgb[1], rgb[2], *trns.get(i).unwrap_or(&255)]);
            }
        }
    }
    Ok(Rgba { width, height, pixels })
}

/// Reverses PNG scanline filters; returns the unfiltered pixel bytes.
fn unfilter(raw: &[u8], stride: usize, bpp: usize, height: usize) -> Result<Vec<u8>, PngError> {
    let mut out = vec![0u8; stride * height];
    for y in 0..height {
        let filter = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        let (done, cur) = out.split_at_mut(y * stride);
        let prev = if y == 0 { None } else { Some(&done[(y - 1) * stride..]) };
        let cur = &mut cur[..stride];
        for x in 0..stride {
            let a = if x >= bpp { cur[x - bpp] } else { 0 };
            let b = prev.map_or(0, |p| p[x]);
            let c = if x >= bpp { prev.map_or(0, |p| p[x - bpp]) } else { 0 };
            let pred = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return Err(PngError::Corrupt),
            };
            cur[x] = src[x].wrapping_add(pred);
        }
    }
    Ok(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let (pa, pb, pc) = ((p - a as i16).abs(), (p - b as i16).abs(), (p - c as i16).abs());
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32_ieee(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Encodes 8-bit RGBA pixels as a PNG (Paeth-filtered, zlib level 6, no metadata chunks).
pub fn encode(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, PngError> {
    let stride = width as usize * 4;
    if width == 0 || height == 0 || rgba.len() != stride * height as usize {
        return Err(PngError::Corrupt);
    }
    let mut filtered = Vec::with_capacity((stride + 1) * height as usize);
    for y in 0..height as usize {
        filtered.push(4);
        let row = &rgba[y * stride..(y + 1) * stride];
        for x in 0..stride {
            let a = if x >= 4 { row[x - 4] } else { 0 };
            let b = if y > 0 { rgba[(y - 1) * stride + x] } else { 0 };
            let c = if x >= 4 && y > 0 { rgba[(y - 1) * stride + x - 4] } else { 0 };
            filtered.push(row[x].wrapping_sub(paeth(a, b, c)));
        }
    }
    let mut ihdr = [0u8; 13];
    ihdr[..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    let mut out = SIGNATURE.to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&filtered, 6));
    chunk(&mut out, b"IEND", &[]);
    Ok(out)
}
