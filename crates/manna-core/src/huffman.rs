//! Deterministic length-limited Canonical Huffman encoder & zero-allocation decoder.
//!
//! Uses Package-Merge to build optimal prefix code lengths capped at `MAX_CODE_BITS = 15`,
//! enabling compact 4-bit-per-symbol dictionary storage and a fast 10-bit lookup table
//! during decoding with zero heap allocations per decoded symbol.

use alloc::vec;
use alloc::vec::Vec;

use crate::bitstream::{BitReader, BitWriter, CodecError};

/// Maximum Huffman code bit length (fits in a 4-bit nibble `0..=15`).
pub const MAX_CODE_BITS: u8 = 15;

/// Fast-path lookup table width in bits (`1024` entries).
const LUT_BITS: u8 = 10;
const LUT_SIZE: usize = 1 << LUT_BITS;

/// Builds optimal length-limited canonical Huffman code lengths (`0..=max_bits`)
/// using the Package-Merge algorithm.
///
/// Symbols with `freq == 0` receive length `0` (not present in the code).
/// Deterministic across platforms: ties break by ascending symbol index.
pub fn build_code_lengths(freqs: &[u32], max_bits: u8) -> Vec<u8> {
    let n = freqs.len();
    let mut lengths = vec![0u8; n];
    if n == 0 || max_bits == 0 {
        return lengths;
    }

    // Collect active symbols sorted by (freq ascending, symbol_id ascending).
    let mut active: Vec<(u64, usize)> = freqs
        .iter()
        .enumerate()
        .filter_map(|(i, &f)| if f > 0 { Some((f as u64, i)) } else { None })
        .collect();

    if active.is_empty() {
        return lengths;
    }
    if active.len() == 1 {
        lengths[active[0].1] = 1;
        return lengths;
    }

    // Sort ascending by weight, then symbol ID for strict determinism.
    active.sort_unstable();

    let m = active.len();
    // Ensure max_bits is large enough to represent m symbols (2^max_bits >= m).
    let mut effective_max_bits = max_bits as usize;
    while (1usize << effective_max_bits) < m {
        effective_max_bits += 1;
    }

    // Package-Merge representation:
    // Each node in level `l` is either a Leaf(active_idx) or a Package(left_idx_in_prev, right_idx_in_prev).
    #[derive(Clone, Copy)]
    enum NodeKind {
        Leaf(usize),
        Package(usize, usize),
    }

    #[derive(Clone, Copy)]
    struct Node {
        weight: u64,
        kind: NodeKind,
    }

    let mut levels: Vec<Vec<Node>> = Vec::with_capacity(effective_max_bits);

    // Base leaves (sorted ascending by weight).
    let base_leaves: Vec<Node> = active
        .iter()
        .enumerate()
        .map(|(idx, &(w, _))| Node {
            weight: w,
            kind: NodeKind::Leaf(idx),
        })
        .collect();

    // Level 0 starts with just the base leaves.
    levels.push(base_leaves.clone());

    for _lvl in 1..effective_max_bits {
        let prev = levels.last().unwrap();
        // Package consecutive pairs from `prev` into current level, merged with `base_leaves`.
        let num_pkgs = prev.len() / 2;
        let mut merged = Vec::with_capacity(m + num_pkgs);
        let mut i_leaf = 0usize;
        let mut i_pkg = 0usize;

        while i_leaf < m || i_pkg < num_pkgs {
            let take_leaf = if i_leaf >= m {
                false
            } else if i_pkg >= num_pkgs {
                true
            } else {
                let pkg_w = prev[2 * i_pkg]
                    .weight
                    .saturating_add(prev[2 * i_pkg + 1].weight);
                base_leaves[i_leaf].weight <= pkg_w
            };

            if take_leaf {
                merged.push(base_leaves[i_leaf]);
                i_leaf += 1;
            } else {
                let l_idx = 2 * i_pkg;
                let r_idx = 2 * i_pkg + 1;
                let pkg_w = prev[l_idx].weight.saturating_add(prev[r_idx].weight);
                merged.push(Node {
                    weight: pkg_w,
                    kind: NodeKind::Package(l_idx, r_idx),
                });
                i_pkg += 1;
            }
        }
        levels.push(merged);
    }

    // Select the lowest-weight `2*m - 2` items from the final level, and trace down.
    let take_count = 2 * m - 2;
    let mut selected_counts = vec![0u8; m];

    // Iterative BFS/stack trace from top level down to level 0.
    let mut indices_at_level: Vec<usize> = (0..take_count).collect();
    for lvl in (0..effective_max_bits).rev() {
        let mut next_indices = Vec::new();
        for &idx in &indices_at_level {
            match levels[lvl][idx].kind {
                NodeKind::Leaf(active_idx) => {
                    selected_counts[active_idx] += 1;
                }
                NodeKind::Package(l_idx, r_idx) => {
                    next_indices.push(l_idx);
                    next_indices.push(r_idx);
                }
            }
        }
        indices_at_level = next_indices;
    }

    for (active_idx, &len) in selected_counts.iter().enumerate() {
        let sym_id = active[active_idx].1;
        lengths[sym_id] = len;
    }

    lengths
}

/// Canonical Huffman encoder and zero-allocation fast decoder.
#[derive(Debug, Clone)]
pub struct CanonicalHuffman {
    /// Codeword per symbol (MSB-aligned in low `code_lens[sym]` bits).
    codes: Vec<u16>,
    /// Bit length per symbol (`0` = unused, `1..=15` = active).
    code_lens: Vec<u8>,
    /// 10-bit fast LUT: `0` = slow path (`len > 10`) or invalid; else `(sym << 5) | len`.
    lut: Vec<u32>,
    /// Canonical decode tables for slow path (`1..=MAX_CODE_BITS`).
    first_code: [u32; 17],
    first_sym_idx: [u32; 17],
    count: [u16; 17],
    sorted_symbols: Vec<u16>,
}

impl CanonicalHuffman {
    /// Constructs canonical encode/decode tables from per-symbol bit lengths (`0..=15`).
    pub fn from_code_lengths(code_lens: &[u8]) -> Result<Self, CodecError> {
        let num_syms = code_lens.len();
        let mut bl_count = [0u16; 17];
        for &len in code_lens {
            if len > MAX_CODE_BITS {
                return Err(CodecError::InvalidDictionary);
            }
            if len > 0 {
                bl_count[len as usize] += 1;
            }
        }

        // Verify Kraft inequality: sum(2^(MAX - len)) <= 2^MAX
        let mut kraft_sum: u32 = 0;
        for len in 1..=MAX_CODE_BITS as usize {
            kraft_sum += (bl_count[len] as u32) << (MAX_CODE_BITS as usize - len);
        }
        if kraft_sum > (1u32 << MAX_CODE_BITS) {
            return Err(CodecError::InvalidDictionary);
        }

        let mut next_code = [0u32; 17];
        let mut first_code = [0u32; 17];
        let mut first_sym_idx = [0u32; 17];
        let mut code: u32 = 0;
        let mut sym_offset: u32 = 0;

        for bits in 1..=MAX_CODE_BITS as usize {
            code = (code + bl_count[bits - 1] as u32) << 1;
            next_code[bits] = code;
            first_code[bits] = code;
            first_sym_idx[bits] = sym_offset;
            sym_offset += bl_count[bits] as u32;
        }

        let mut codes = vec![0u16; num_syms];
        let mut sorted_symbols = vec![0u16; sym_offset as usize];
        let mut write_idx = first_sym_idx;

        for (sym, &len) in code_lens.iter().enumerate() {
            if len > 0 {
                let l = len as usize;
                let c = next_code[l];
                next_code[l] += 1;
                codes[sym] = c as u16;

                let idx = write_idx[l] as usize;
                sorted_symbols[idx] = sym as u16;
                write_idx[l] += 1;
            }
        }

        // Populate 10-bit fast lookup table.
        let mut lut = vec![0u32; LUT_SIZE];
        for (sym, &len) in code_lens.iter().enumerate() {
            if (1..=LUT_BITS).contains(&len) {
                let c = codes[sym] as usize;
                let shift = (LUT_BITS - len) as usize;
                let base = c << shift;
                let span = 1usize << shift;
                let packed = ((sym as u32) << 5) | (len as u32);
                for slot in &mut lut[base..base + span] {
                    *slot = packed;
                }
            }
        }

        Ok(Self {
            codes,
            code_lens: code_lens.to_vec(),
            lut,
            first_code,
            first_sym_idx,
            count: bl_count,
            sorted_symbols,
        })
    }

    /// Returns the bit lengths slice.
    #[inline]
    pub fn code_lengths(&self) -> &[u8] {
        &self.code_lens
    }

    /// Returns `(code, bit_len)` for a symbol, or `None` if unused.
    #[inline]
    pub fn get_code(&self, sym: u16) -> Option<(u16, u8)> {
        let idx = sym as usize;
        if idx < self.code_lens.len() && self.code_lens[idx] > 0 {
            Some((self.codes[idx], self.code_lens[idx]))
        } else {
            None
        }
    }

    /// Encodes a single symbol onto `BitWriter`.
    #[inline]
    pub fn encode_symbol(&self, writer: &mut BitWriter, sym: u16) -> Result<(), CodecError> {
        let (code, len) = self.get_code(sym).ok_or(CodecError::InvalidInput)?;
        writer.write_bits(code as u32, len);
        Ok(())
    }

    /// Decodes a single symbol from `BitReader` with zero heap allocations.
    #[inline]
    pub fn decode_symbol(&self, reader: &mut BitReader<'_>) -> Result<u16, CodecError> {
        let peek = reader.peek_bits(LUT_BITS) as usize;
        let entry = self.lut[peek];
        if entry != 0 {
            let len = (entry & 0x1F) as u8;
            reader.consume_bits(len)?;
            return Ok((entry >> 5) as u16);
        }

        // Slow path for codes > LUT_BITS (11..=15 bits).
        let mut code = reader.read_bits(LUT_BITS)?;
        for len in (LUT_BITS as usize + 1)..=MAX_CODE_BITS as usize {
            let bit = reader.read_bits(1)?;
            code = (code << 1) | bit;
            let cnt = self.count[len] as u32;
            if cnt > 0 {
                let first = self.first_code[len];
                if code >= first && code - first < cnt {
                    let sym_idx = self.first_sym_idx[len] + (code - first);
                    return Ok(self.sorted_symbols[sym_idx as usize]);
                }
            }
        }

        Err(CodecError::InvalidBitstream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_huffman_round_trip() {
        let mut freqs = vec![1u32; 512];
        freqs[65] = 5000; // 'A'
        freqs[32] = 9000; // ' '
        freqs[300] = 2500;
        freqs[511] = 100;

        let lens = build_code_lengths(&freqs, MAX_CODE_BITS);
        assert!(lens.iter().all(|&l| (1..=MAX_CODE_BITS).contains(&l)));

        let huff = CanonicalHuffman::from_code_lengths(&lens).unwrap();
        let test_syms = [32u16, 65, 300, 511, 0, 255, 42, 32, 65, 500];

        let mut w = BitWriter::with_capacity(32);
        for &s in &test_syms {
            huff.encode_symbol(&mut w, s).unwrap();
        }
        let bytes = w.finish();

        let mut r = BitReader::new(&bytes);
        for &expected in &test_syms {
            assert_eq!(huff.decode_symbol(&mut r).unwrap(), expected);
        }
    }
}
