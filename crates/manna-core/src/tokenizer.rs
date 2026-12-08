//! Domain structural/citation macro-tokenizer and BPE encoder.

use alloc::vec::Vec;

use crate::bitstream::{BitReader, BitWriter, CodecError};
use crate::dict::{
    citation_name, try_match_macro, StaticDict, SYM_BPE_BASE,
    SYM_CIT_ABBR, SYM_CIT_ABBR_CH, SYM_CIT_ABBR_RANGE, SYM_CIT_FULL, SYM_CIT_FULL_CH,
    SYM_CIT_FULL_RANGE, SYM_EOF,
};

/// A single token produced by the domain tokenizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    /// Literal byte (`0..256`), macro phrase/book (`263..512`), or BPE subword (`512..4608`).
    Symbol(u16),
    /// Citation macro (`Book Ch:Vs`, `Book Ch:V1-V2`, or `Book Ch`).
    Citation {
        sym_id: u16,
        leading_space: bool,
        book_id: u8,
        chapter: u8,
        verse_start: u8,
        verse_end: u8,
    },
}

impl Token {
    /// Returns the Huffman alphabet symbol ID for this token.
    #[inline]
    pub fn symbol_id(&self) -> u16 {
        match *self {
            Self::Symbol(s) => s,
            Self::Citation { sym_id, .. } => sym_id,
        }
    }

    /// Writes any extra citation payload bits after the Huffman symbol code.
    #[inline]
    pub fn write_extra_bits(&self, writer: &mut BitWriter) {
        if let Self::Citation {
            sym_id,
            leading_space,
            book_id,
            chapter,
            verse_start,
            verse_end,
        } = *self
        {
            writer.write_bit(leading_space);
            writer.write_bits(book_id as u32, 7);
            writer.write_bits(chapter as u32, 8);
            match sym_id {
                SYM_CIT_FULL | SYM_CIT_ABBR => {
                    writer.write_bits(verse_start as u32, 8);
                }
                SYM_CIT_FULL_RANGE | SYM_CIT_ABBR_RANGE => {
                    writer.write_bits(verse_start as u32, 8);
                    writer.write_bits(verse_end as u32, 8);
                }
                SYM_CIT_FULL_CH | SYM_CIT_ABBR_CH => {}
                _ => {}
            }
        }
    }
}

/// Decodes a citation macro directly into `out` (`Vec<u8>`) without intermediate allocations.
pub fn decode_citation_into(
    names: &[(Vec<u8>, Vec<u8>)],
    sym_id: u16,
    reader: &mut BitReader<'_>,
    out: &mut Vec<u8>,
) -> Result<(), CodecError> {
    let leading_space = reader.read_bit()?;
    let book_id = reader.read_bits(7)? as u8;
    let chapter = reader.read_bits(8)? as u8;

    let is_abbr = matches!(
        sym_id,
        SYM_CIT_ABBR | SYM_CIT_ABBR_RANGE | SYM_CIT_ABBR_CH
    );
    let book_name = citation_name(names, book_id, is_abbr).ok_or(CodecError::InvalidBitstream)?;

    if leading_space {
        out.push(b' ');
    }
    out.extend_from_slice(book_name);
    out.push(b' ');
    push_u8_ascii(chapter, out);

    match sym_id {
        SYM_CIT_FULL | SYM_CIT_ABBR => {
            let v1 = reader.read_bits(8)? as u8;
            out.push(b':');
            push_u8_ascii(v1, out);
        }
        SYM_CIT_FULL_RANGE | SYM_CIT_ABBR_RANGE => {
            let v1 = reader.read_bits(8)? as u8;
            let v2 = reader.read_bits(8)? as u8;
            out.push(b':');
            push_u8_ascii(v1, out);
            out.push(b'-');
            push_u8_ascii(v2, out);
        }
        SYM_CIT_FULL_CH | SYM_CIT_ABBR_CH => {}
        _ => return Err(CodecError::InvalidBitstream),
    }
    Ok(())
}

/// Decodes a citation macro directly into a caller-supplied `&mut [u8]` slice (zero heap allocs).
pub fn decode_citation_slice(
    names: &[(Vec<u8>, Vec<u8>)],
    sym_id: u16,
    reader: &mut BitReader<'_>,
    out: &mut [u8],
    pos: &mut usize,
) -> Result<(), CodecError> {
    let leading_space = reader.read_bit()?;
    let book_id = reader.read_bits(7)? as u8;
    let chapter = reader.read_bits(8)? as u8;

    let is_abbr = matches!(
        sym_id,
        SYM_CIT_ABBR | SYM_CIT_ABBR_RANGE | SYM_CIT_ABBR_CH
    );
    let book_name = citation_name(names, book_id, is_abbr).ok_or(CodecError::InvalidBitstream)?;

    let push_byte = |b: u8, out: &mut [u8], pos: &mut usize| -> Result<(), CodecError> {
        if *pos >= out.len() {
            return Err(CodecError::OutputTooLarge);
        }
        out[*pos] = b;
        *pos += 1;
        Ok(())
    };

    let push_slice = |s: &[u8], out: &mut [u8], pos: &mut usize| -> Result<(), CodecError> {
        if *pos + s.len() > out.len() {
            return Err(CodecError::OutputTooLarge);
        }
        out[*pos..*pos + s.len()].copy_from_slice(s);
        *pos += s.len();
        Ok(())
    };

    if leading_space {
        push_byte(b' ', out, pos)?;
    }
    push_slice(book_name, out, pos)?;
    push_byte(b' ', out, pos)?;
    push_u8_ascii_slice(chapter, out, pos)?;

    match sym_id {
        SYM_CIT_FULL | SYM_CIT_ABBR => {
            let v1 = reader.read_bits(8)? as u8;
            push_byte(b':', out, pos)?;
            push_u8_ascii_slice(v1, out, pos)?;
        }
        SYM_CIT_FULL_RANGE | SYM_CIT_ABBR_RANGE => {
            let v1 = reader.read_bits(8)? as u8;
            let v2 = reader.read_bits(8)? as u8;
            push_byte(b':', out, pos)?;
            push_u8_ascii_slice(v1, out, pos)?;
            push_byte(b'-', out, pos)?;
            push_u8_ascii_slice(v2, out, pos)?;
        }
        SYM_CIT_FULL_CH | SYM_CIT_ABBR_CH => {}
        _ => return Err(CodecError::InvalidBitstream),
    }
    Ok(())
}

#[inline]
fn push_u8_ascii(val: u8, out: &mut Vec<u8>) {
    if val >= 100 {
        out.push(b'0' + (val / 100));
        out.push(b'0' + ((val / 10) % 10));
        out.push(b'0' + (val % 10));
    } else if val >= 10 {
        out.push(b'0' + (val / 10));
        out.push(b'0' + (val % 10));
    } else {
        out.push(b'0' + val);
    }
}

#[inline]
fn push_u8_ascii_slice(val: u8, out: &mut [u8], pos: &mut usize) -> Result<(), CodecError> {
    let mut tmp = [0u8; 3];
    let len = if val >= 100 {
        tmp[0] = b'0' + (val / 100);
        tmp[1] = b'0' + ((val / 10) % 10);
        tmp[2] = b'0' + (val % 10);
        3
    } else if val >= 10 {
        tmp[0] = b'0' + (val / 10);
        tmp[1] = b'0' + (val % 10);
        2
    } else {
        tmp[0] = b'0' + val;
        1
    };
    if *pos + len > out.len() {
        return Err(CodecError::OutputTooLarge);
    }
    out[*pos..*pos + len].copy_from_slice(&tmp[..len]);
    *pos += len;
    Ok(())
}

/// Parses an unsigned decimal integer `1..=255` without leading zeros.
#[inline]
fn parse_u8_nonzero(slice: &[u8]) -> Option<(u8, usize)> {
    if slice.is_empty() || !slice[0].is_ascii_digit() || slice[0] == b'0' {
        return None;
    }
    let mut val: u16 = 0;
    let mut len = 0usize;
    while len < slice.len() && slice[len].is_ascii_digit() {
        val = val * 10 + (slice[len] - b'0') as u16;
        if val > 255 {
            return None;
        }
        len += 1;
    }
    Some((val as u8, len))
}

/// Attempts to match `[ ]?<BookName|BookAbbr> <Ch>(:<V1>(-<V2>)?)?` at the start of `slice`.
pub(crate) fn try_match_citation(names: &[(Vec<u8>, Vec<u8>)], slice: &[u8]) -> Option<(Token, usize)> {
    if slice.is_empty() {
        return None;
    }

    let (leading_space, rest) = if slice[0] == b' ' {
        (true, &slice[1..])
    } else {
        (false, slice)
    };
    if rest.is_empty() {
        return None;
    }

    // Try matching full book names (0..68) and abbreviations (0..72), choosing longest match.
    let mut best_book: Option<(u8, bool, usize)> = None; // (book_id, is_abbr, name_len)

    for id in 0..68u8 {
        if let Some(nb) = citation_name(names, id, false) {
            if rest.len() > nb.len() && rest.starts_with(nb) && rest[nb.len()] == b' ' {
                let replace = match best_book {
                    None => true,
                    Some((_, _, best_len)) => nb.len() > best_len,
                };
                if replace {
                    best_book = Some((id, false, nb.len()));
                }
            }
        }
    }

    for id in 0..72u8 {
        if let Some(ab) = citation_name(names, id, true) {
            if rest.len() > ab.len() && rest.starts_with(ab) && rest[ab.len()] == b' ' {
                let replace = match best_book {
                    None => true,
                    Some((_, _, best_len)) => ab.len() > best_len,
                };
                if replace {
                    best_book = Some((id, true, ab.len()));
                }
            }
        }
    }

    let (book_id, is_abbr, name_len) = best_book?;
    let mut cur = name_len + 1; // skip book name + space
    let (chapter, ch_len) = parse_u8_nonzero(&rest[cur..])?;
    cur += ch_len;

    // Check for `:<Vs>`
    if cur < rest.len() && rest[cur] == b':' {
        if let Some((v1, v1_len)) = parse_u8_nonzero(&rest[cur + 1..]) {
            cur += 1 + v1_len;
            // Check for `-<V2>`
            if cur < rest.len() && rest[cur] == b'-' {
                if let Some((v2, v2_len)) = parse_u8_nonzero(&rest[cur + 1..]) {
                    cur += 1 + v2_len;
                    let sym_id = if is_abbr {
                        SYM_CIT_ABBR_RANGE
                    } else {
                        SYM_CIT_FULL_RANGE
                    };
                    let total_len = usize::from(leading_space) + cur;
                    return Some((
                        Token::Citation {
                            sym_id,
                            leading_space,
                            book_id,
                            chapter,
                            verse_start: v1,
                            verse_end: v2,
                        },
                        total_len,
                    ));
                }
            }
            let sym_id = if is_abbr { SYM_CIT_ABBR } else { SYM_CIT_FULL };
            let total_len = usize::from(leading_space) + cur;
            return Some((
                Token::Citation {
                    sym_id,
                    leading_space,
                    book_id,
                    chapter,
                    verse_start: v1,
                    verse_end: 0,
                },
                total_len,
            ));
        }
        // Had `:` without valid verse -> don't treat as chapter-only citation.
        return None;
    }

    // Ensure `Book Ch` isn't followed by an alphanumeric char or `:` (e.g. `John 300:1`).
    if cur < rest.len() && (rest[cur].is_ascii_alphanumeric() || rest[cur] == b':') {
        return None;
    }

    let sym_id = if is_abbr {
        SYM_CIT_ABBR_CH
    } else {
        SYM_CIT_FULL_CH
    };
    let total_len = usize::from(leading_space) + cur;
    Some((
        Token::Citation {
            sym_id,
            leading_space,
            book_id,
            chapter,
            verse_start: 0,
            verse_end: 0,
        },
        total_len,
    ))
}

/// Tokenizes `input` deterministically into structural citations, macro phrases, and 2-stage BPE tokens.
pub fn tokenize(dict: &StaticDict, input: &[u8]) -> Vec<Token> {
    let mut out = Vec::with_capacity(input.len() / 4 + 8);
    let mut i = 0usize;
    let mut raw_start = 0usize;
    let mut span_syms: Vec<u16> = Vec::with_capacity(256);

    let flush_raw = |raw: &[u8], syms: &mut Vec<u16>| {
        if !raw.is_empty() {
            let s1 = tokenize_stage1_span(dict, raw);
            syms.extend_from_slice(&s1);
        }
    };

    let flush_span = |syms: &mut Vec<u16>, out: &mut Vec<Token>| {
        if syms.is_empty() {
            return;
        }
        if dict.bpe_merges.len() > dict.stage1_count {
            let stage2_min = SYM_BPE_BASE + dict.stage1_count as u16;
            apply_bpe_merges_filtered(dict, syms, stage2_min);
        }
        for &s in syms.iter() {
            out.push(Token::Symbol(s));
        }
        syms.clear();
    };

    while i < input.len() {
        if input[i] == b'\n' {
            flush_raw(&input[raw_start..i], &mut span_syms);
            flush_span(&mut span_syms, &mut out);
            out.push(Token::Symbol(b'\n' as u16));
            i += 1;
            raw_start = i;
            continue;
        }

        // 1. Check citation macro pattern (`Book Ch:Vs`, `Abbr Ch:V1-V2`, etc.).
        if let Some((cit_tok, len)) = try_match_citation(&dict.citations, &input[i..]) {
            flush_raw(&input[raw_start..i], &mut span_syms);
            flush_span(&mut span_syms, &mut out);
            out.push(cit_tok);
            i += len;
            raw_start = i;
            continue;
        }

        // 2. Check static book / theological phrase macro table (kept inline inside Stage-2 spans!).
        if let Some((sym_id, len)) = try_match_macro(&input[i..], &dict.macros, &dict.macro_buckets)
        {
            flush_raw(&input[raw_start..i], &mut span_syms);
            span_syms.push(sym_id);
            i += len;
            raw_start = i;
            continue;
        }

        i += 1;
    }

    flush_raw(&input[raw_start..], &mut span_syms);
    flush_span(&mut span_syms, &mut out);
    out
}

/// Applies Stage-1 intra-word BPE merges across an unmatched span without cross-word merges.
pub(crate) fn tokenize_stage1_span(dict: &StaticDict, span: &[u8]) -> Vec<u16> {
    let mut syms_out = Vec::with_capacity(span.len() / 3 + 4);
    let mut i = 0usize;
    let stage1_max = SYM_BPE_BASE + dict.stage1_count as u16;

    while i < span.len() {
        let start = i;
        if span[i] == b' ' && i + 1 < span.len() && span[i + 1].is_ascii_alphabetic() {
            i += 1;
            while i < span.len() && (span[i].is_ascii_alphabetic() || span[i] == b'\'') {
                i += 1;
            }
        } else if span[i].is_ascii_alphabetic() {
            while i < span.len() && (span[i].is_ascii_alphabetic() || span[i] == b'\'') {
                i += 1;
            }
        } else if span[i].is_ascii_digit() {
            while i < span.len() && span[i].is_ascii_digit() {
                i += 1;
            }
        } else {
            i += 1;
        }

        encode_stage1_chunk(dict, &span[start..i], stage1_max, &mut syms_out);
    }

    syms_out
}

/// Segments a short pre-token chunk using Stage-1 canonical BPE merge rank ordering.
fn encode_stage1_chunk(
    dict: &StaticDict,
    chunk: &[u8],
    stage1_max: u16,
    out: &mut Vec<u16>,
) {
    if chunk.len() == 1 {
        out.push(chunk[0] as u16);
        return;
    }

    if chunk.len() <= 64 {
        let mut syms = [0u16; 64];
        let mut len = chunk.len();
        for (idx, &b) in chunk.iter().enumerate() {
            syms[idx] = b as u16;
        }
        apply_stage1_merges(dict, &mut syms[..len], &mut len, stage1_max);
        out.extend_from_slice(&syms[..len]);
    } else {
        let mut syms: Vec<u16> = chunk.iter().map(|&b| b as u16).collect();
        let mut len = syms.len();
        apply_stage1_merges(dict, &mut syms, &mut len, stage1_max);
        out.extend_from_slice(&syms[..len]);
    }
}

#[inline]
fn apply_stage1_merges(
    dict: &StaticDict,
    syms: &mut [u16],
    len: &mut usize,
    stage1_max: u16,
) {
    while *len >= 2 {
        let mut best_sym = u16::MAX;
        let mut best_pair = (0u16, 0u16);

        for j in 0..(*len - 1) {
            let pair = (syms[j], syms[j + 1]);
            if let Some(merged) = dict.lookup_bpe_pair(pair.0, pair.1) {
                if merged < stage1_max && merged < best_sym {
                    best_sym = merged;
                    best_pair = pair;
                }
            }
        }

        if best_sym == u16::MAX {
            break;
        }

        let mut write = 0usize;
        let mut read = 0usize;
        while read < *len {
            if read + 1 < *len && syms[read] == best_pair.0 && syms[read + 1] == best_pair.1 {
                syms[write] = best_sym;
                write += 1;
                read += 2;
            } else {
                syms[write] = syms[read];
                write += 1;
                read += 1;
            }
        }
        *len = write;
    }
}

fn apply_bpe_merges_filtered(
    dict: &StaticDict,
    syms: &mut Vec<u16>,
    min_sym: u16,
) {
    while syms.len() >= 2 {
        let mut best_sym = u16::MAX;
        let mut best_pair = (0u16, 0u16);

        for j in 0..(syms.len() - 1) {
            let pair = (syms[j], syms[j + 1]);
            if let Some(merged) = dict.lookup_bpe_pair(pair.0, pair.1) {
                if merged >= min_sym && merged < best_sym {
                    best_sym = merged;
                    best_pair = pair;
                }
            }
        }

        if best_sym == u16::MAX {
            break;
        }

        let mut write = 0usize;
        let mut read = 0usize;
        while read < syms.len() {
            if read + 1 < syms.len() && syms[read] == best_pair.0 && syms[read + 1] == best_pair.1 {
                syms[write] = best_sym;
                write += 1;
                read += 2;
            } else {
                syms[write] = syms[read];
                write += 1;
                read += 1;
            }
        }
        syms.truncate(write);
    }
}

/// Checks if a decoded symbol is `SYM_EOF`.
#[inline]
pub fn is_eof(sym: u16) -> bool {
    sym == SYM_EOF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citation_matching_patterns() {
        let (tok, len) = try_match_citation(&crate::dict::default_citations(), b"Romans 8:28 and").unwrap();
        assert_eq!(len, 11);
        assert_eq!(
            tok,
            Token::Citation {
                sym_id: SYM_CIT_FULL,
                leading_space: false,
                book_id: 44,
                chapter: 8,
                verse_start: 28,
                verse_end: 0,
            }
        );

        assert!(try_match_citation(&crate::dict::default_citations(), b" (Rom 8:1-4)").is_none());
        assert!(try_match_citation(&crate::dict::default_citations(), b"(Rom 8:1-4)").is_none());
        let (tok2, len2) = try_match_citation(&crate::dict::default_citations(), b" Rom 8:1-4)").unwrap();
        assert_eq!(len2, 10);
        assert_eq!(
            tok2,
            Token::Citation {
                sym_id: SYM_CIT_ABBR_RANGE,
                leading_space: true,
                book_id: 44,
                chapter: 8,
                verse_start: 1,
                verse_end: 4,
            }
        );

        let (tok3, len3) = try_match_citation(&crate::dict::default_citations(), b" 1 Cor 13:4-7.").unwrap();
        assert_eq!(len3, 13);
        assert_eq!(
            tok3,
            Token::Citation {
                sym_id: SYM_CIT_ABBR_RANGE,
                leading_space: true,
                book_id: 45,
                chapter: 13,
                verse_start: 4,
                verse_end: 7,
            }
        );
    }
}
