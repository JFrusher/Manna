//! High-level domain compression and decompression API using `StaticDict`
//! with hybrid local back-reference matching (`SYM_MATCH`) and Canonical Huffman packing.

use alloc::vec;
use alloc::vec::Vec;

use crate::bitstream::{BitReader, BitWriter, CodecError};
use crate::dict::{
    StaticDict, SYM_CIT_ABBR_CH, SYM_CIT_FULL, SYM_EOF, SYM_MATCH,
};
use crate::tokenizer::{decode_citation_into, decode_citation_slice, tokenize, Token};

/// Default safety limit on decompressed payload size (1 MiB) to guard against zip-bomb frames.
pub const DEFAULT_MAX_DECOMPRESS_BYTES: usize = 1024 * 1024;

const MAX_SHORT_LEN: usize = 12; // 5..=12 (3 bits)
const MAX_LONG_LEN: usize = 268; // 13..=268 (8 bits)
const MAX_NEAR_DIST: usize = 1024; // 1..=1024 (10 bits)
const MAX_FAR_DIST: usize = 17_408; // 1025..=17408 (14 bits)

/// Compresses `input` bytes into a bitwise-packed Canonical Huffman + domain token stream.
///
/// Combines static domain macros/citations/BPE tokens with cost-guided local back-references
/// (`SYM_MATCH`) so repeated terms and clauses within a chunk compress further with zero
/// decoding overhead.
pub fn compress(dict: &StaticDict, input: &[u8]) -> Result<Vec<u8>, CodecError> {
    let tokens = tokenize(dict, input);
    let mut writer = BitWriter::with_capacity(input.len() / 3 + 16);

    // Compute exact byte start/end and bit cost of every emitted token.
    let mut tok_starts = Vec::with_capacity(tokens.len() + 1);
    let mut tok_bits = Vec::with_capacity(tokens.len());
    let mut tmp_buf = Vec::with_capacity(64);
    let mut cur_byte = 0usize;

    for tok in &tokens {
        tok_starts.push(cur_byte);
        let sym = tok.symbol_id();
        let (_, huff_len) = dict.huffman.get_code(sym).ok_or(CodecError::InvalidInput)?;
        let extra = match tok {
            Token::Symbol(_) => {
                tmp_buf.clear();
                dict.expand_symbol_into(sym, &mut tmp_buf)?;
                cur_byte += tmp_buf.len();
                0u16
            }
            Token::Citation { sym_id, .. } => {
                // Reconstruct byte length of citation cleanly from input slice via a quick check:
                let (_, cit_len) = crate::tokenizer::try_match_citation(&dict.citations, &input[cur_byte..])
                    .ok_or(CodecError::InvalidInput)?;
                cur_byte += cit_len;
                match *sym_id {
                    257 | 258 => 24,
                    259 | 260 => 32,
                    261 | 262 => 16,
                    _ => 0,
                }
            }
        };
        tok_bits.push(huff_len as u16 + extra);
    }
    tok_starts.push(cur_byte);
    debug_assert_eq!(cur_byte, input.len());

    let match_sym_bits = dict
        .huffman
        .get_code(SYM_MATCH)
        .map(|(_, l)| l as u16)
        .unwrap_or(15);

    // 4-byte rolling hash table for fast back-reference discovery across `input`.
    const HT_SIZE: usize = 8192;
    const HT_MASK: usize = HT_SIZE - 1;
    let mut head = vec![u32::MAX; HT_SIZE];
    let mut prev = vec![u32::MAX; input.len()];

    let insert_pos = |pos: usize, head: &mut [u32], prev: &mut [u32]| {
        if pos + 4 <= input.len() {
            let h = hash4(&input[pos..pos + 4]) & HT_MASK;
            prev[pos] = head[h];
            head[h] = pos as u32;
        }
    };

    let mut ti = 0usize;
    let mut indexed_up_to = 0usize;

    while ti < tokens.len() {
        let byte_pos = tok_starts[ti];
        while indexed_up_to < byte_pos {
            insert_pos(indexed_up_to, &mut head, &mut prev);
            indexed_up_to += 1;
        }

        let mut best_match_end_ti = 0usize;
        let mut best_is_dict = false;
        let mut best_match_ref = 0usize; // dist (if !is_dict) or static_window offset (if is_dict)
        let mut best_match_len = 0usize;
        let mut best_savings = 0i32;

        if byte_pos + 5 <= input.len() && ti + 1 < tokens.len() {
            // 1. Search local history (`input[..byte_pos]`).
            let h = hash4(&input[byte_pos..byte_pos + 4]) & HT_MASK;
            let mut cand = head[h];
            let mut steps = 0usize;
            while cand != u32::MAX && steps < 32 {
                let cpos = cand as usize;
                let dist = byte_pos - cpos;
                if dist > MAX_FAR_DIST {
                    break;
                }
                if dist >= 1 && input[cpos..cpos + 4] == input[byte_pos..byte_pos + 4] {
                    let max_l = (input.len() - byte_pos).min(MAX_LONG_LEN);
                    let mut l = 4usize;
                    while l < max_l && input[cpos + l] == input[byte_pos + l] {
                        l += 1;
                    }
                    if l >= 5 {
                        let target_end = byte_pos + l;
                        let mut end_ti = ti;
                        while end_ti < tokens.len() && tok_starts[end_ti + 1] <= target_end {
                            end_ti += 1;
                        }
                        if end_ti > ti {
                            let snapped_len = tok_starts[end_ti] - byte_pos;
                            if snapped_len >= 5 {
                                let orig_bits: u16 = tok_bits[ti..end_ti].iter().sum();
                                let m_bits =
                                    match_cost_bits(match_sym_bits, false, snapped_len, dist);
                                let savings = orig_bits as i32 - m_bits as i32;
                                if savings > best_savings {
                                    best_savings = savings;
                                    best_match_end_ti = end_ti;
                                    best_is_dict = false;
                                    best_match_ref = dist;
                                    best_match_len = snapped_len;
                                }
                            }
                        }
                    }
                }
                cand = prev[cpos];
                steps += 1;
            }

            // 2. Search embedded static reference window (`dict.static_window`).
            if !dict.static_window.is_empty() {
                let b4 = [
                    input[byte_pos],
                    input[byte_pos + 1],
                    input[byte_pos + 2],
                    input[byte_pos + 3],
                ];
                let mut wcand = dict.window_head(&b4);
                let mut wsteps = 0usize;
                while wcand != u32::MAX && wsteps < 32 {
                    let wpos = wcand as usize;
                    let win = &dict.static_window;
                    if wpos + 4 <= win.len() && win[wpos..wpos + 4] == b4 {
                        let max_l = (input.len() - byte_pos)
                            .min(win.len() - wpos)
                            .min(MAX_LONG_LEN);
                        let mut l = 4usize;
                        while l < max_l && win[wpos + l] == input[byte_pos + l] {
                            l += 1;
                        }
                        if l >= 5 {
                            let target_end = byte_pos + l;
                            let mut end_ti = ti;
                            while end_ti < tokens.len() && tok_starts[end_ti + 1] <= target_end {
                                end_ti += 1;
                            }
                            if end_ti > ti {
                                let snapped_len = tok_starts[end_ti] - byte_pos;
                                if snapped_len >= 5 {
                                    let orig_bits: u16 = tok_bits[ti..end_ti].iter().sum();
                                    let m_bits =
                                        match_cost_bits(match_sym_bits, true, snapped_len, wpos);
                                    let savings = orig_bits as i32 - m_bits as i32;
                                    if savings > best_savings {
                                        best_savings = savings;
                                        best_match_end_ti = end_ti;
                                        best_is_dict = true;
                                        best_match_ref = wpos;
                                        best_match_len = snapped_len;
                                    }
                                }
                            }
                        }
                    }
                    wcand = dict.window_prev(wpos);
                    wsteps += 1;
                }
            }
        }

        if best_savings > 0 {
            dict.huffman.encode_symbol(&mut writer, SYM_MATCH)?;
            write_match_payload(&mut writer, best_is_dict, best_match_len, best_match_ref);
            let target_byte = tok_starts[best_match_end_ti];
            while indexed_up_to < target_byte {
                insert_pos(indexed_up_to, &mut head, &mut prev);
                indexed_up_to += 1;
            }
            ti = best_match_end_ti;
        } else {
            let tok = &tokens[ti];
            dict.huffman.encode_symbol(&mut writer, tok.symbol_id())?;
            tok.write_extra_bits(&mut writer);
            ti += 1;
        }
    }

    dict.huffman.encode_symbol(&mut writer, SYM_EOF)?;
    Ok(writer.finish())
}

#[inline]
fn hash4(b: &[u8]) -> usize {
    let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    (v.wrapping_mul(0x1E35_A7BD) >> 19) as usize
}

#[inline]
fn match_cost_bits(sym_bits: u16, is_dict: bool, len: usize, ref_val: usize) -> u16 {
    let len_bits = if len <= MAX_SHORT_LEN { 4 } else { 9 };
    let loc_bits = if is_dict {
        15
    } else if ref_val <= MAX_NEAR_DIST {
        11
    } else {
        15
    };
    sym_bits + 1 + len_bits + loc_bits
}

#[inline]
fn write_match_payload(writer: &mut BitWriter, is_dict: bool, len: usize, ref_val: usize) {
    writer.write_bit(is_dict);
    if len <= MAX_SHORT_LEN {
        writer.write_bit(false);
        writer.write_bits((len - 5) as u32, 3);
    } else {
        writer.write_bit(true);
        writer.write_bits((len - 13) as u32, 8);
    }
    if is_dict {
        writer.write_bits(ref_val as u32, 15);
    } else if ref_val <= MAX_NEAR_DIST {
        writer.write_bit(false);
        writer.write_bits((ref_val - 1) as u32, 10);
    } else {
        writer.write_bit(true);
        writer.write_bits((ref_val - (MAX_NEAR_DIST + 1)) as u32, 14);
    }
}

#[inline]
fn read_match_payload(reader: &mut BitReader<'_>) -> Result<(bool, usize, usize), CodecError> {
    let is_dict = reader.read_bit()?;
    let is_long = reader.read_bit()?;
    let len = if !is_long {
        5 + reader.read_bits(3)? as usize
    } else {
        13 + reader.read_bits(8)? as usize
    };
    let ref_val = if is_dict {
        reader.read_bits(15)? as usize
    } else {
        let is_far = reader.read_bit()?;
        if !is_far {
            1 + reader.read_bits(10)? as usize
        } else {
            (MAX_NEAR_DIST + 1) + reader.read_bits(14)? as usize
        }
    };
    Ok((is_dict, len, ref_val))
}

/// Decompresses a bitwise-packed stream into a `Vec<u8>` up to `max_output_bytes`.
pub fn decompress(
    dict: &StaticDict,
    compressed: &[u8],
    max_output_bytes: usize,
) -> Result<Vec<u8>, CodecError> {
    let mut reader = BitReader::new(compressed);
    let mut out = Vec::with_capacity(compressed.len().saturating_mul(4).min(max_output_bytes));

    loop {
        let sym = dict.huffman.decode_symbol(&mut reader)?;
        if sym == SYM_EOF {
            break;
        }
        if sym == SYM_MATCH {
            let (is_dict, len, ref_val) = read_match_payload(&mut reader)?;
            if out.len() + len > max_output_bytes {
                return Err(CodecError::OutputTooLarge);
            }
            if is_dict {
                if ref_val + len > dict.static_window.len() {
                    return Err(CodecError::InvalidBitstream);
                }
                out.extend_from_slice(&dict.static_window[ref_val..ref_val + len]);
            } else {
                if ref_val == 0 || ref_val > out.len() {
                    return Err(CodecError::InvalidBitstream);
                }
                for _ in 0..len {
                    let b = out[out.len() - ref_val];
                    out.push(b);
                }
            }
        } else if (SYM_CIT_FULL..=SYM_CIT_ABBR_CH).contains(&sym) {
            decode_citation_into(&dict.citations, sym, &mut reader, &mut out)?;
        } else {
            dict.expand_symbol_into(sym, &mut out)?;
        }
        if out.len() > max_output_bytes {
            return Err(CodecError::OutputTooLarge);
        }
    }

    Ok(out)
}

/// Decompresses directly into a caller-supplied `&mut [u8]` buffer with **zero heap allocations**.
///
/// Returns the number of decompressed bytes written into `out`.
pub fn decompress_into_slice(
    dict: &StaticDict,
    compressed: &[u8],
    out: &mut [u8],
) -> Result<usize, CodecError> {
    let mut reader = BitReader::new(compressed);
    let mut pos = 0usize;

    loop {
        let sym = dict.huffman.decode_symbol(&mut reader)?;
        if sym == SYM_EOF {
            break;
        }
        if sym == SYM_MATCH {
            let (is_dict, len, ref_val) = read_match_payload(&mut reader)?;
            if pos + len > out.len() {
                return Err(CodecError::OutputTooLarge);
            }
            if is_dict {
                if ref_val + len > dict.static_window.len() {
                    return Err(CodecError::InvalidBitstream);
                }
                out[pos..pos + len].copy_from_slice(&dict.static_window[ref_val..ref_val + len]);
                pos += len;
            } else {
                if ref_val == 0 || ref_val > pos {
                    return Err(CodecError::InvalidBitstream);
                }
                for _ in 0..len {
                    out[pos] = out[pos - ref_val];
                    pos += 1;
                }
            }
        } else if (SYM_CIT_FULL..=SYM_CIT_ABBR_CH).contains(&sym) {
            decode_citation_slice(&dict.citations, sym, &mut reader, out, &mut pos)?;
        } else {
            dict.expand_symbol_slice(sym, out, &mut pos)?;
        }
    }

    Ok(pos)
}
