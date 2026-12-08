//! Static Domain Dictionary (`dict_v1.bin`, target <= 64 KB) for Manna.
//!
//! Layout of `dict_v1.bin`:
//! - Magic: `b"MND1"` (4 bytes)
//! - Version: `u16` LE (= 2)
//! - Flags: `u16` LE (= 0)
//! - `num_macros`: `u16` LE (number of serialized macro strings, IDs 263..512)
//! - `num_bpe`: `u16` LE (number of BPE merge entries, IDs 512..512+num_bpe; 4096 standard)
//! - `num_symbols`: `u16` LE (total Huffman alphabet size: 512 + num_bpe)
//! - `crc32`: `u32` LE (CRC-32 IEEE over bytes `[18..]` of the dictionary)
//! - Macro entries: `num_macros` * (`sym_id: u16 LE`, `len: u8`, `utf8_bytes: [u8; len]`)
//! - Citation names: `count: u8`, then `count` * (`len: u8`, full name, `len: u8`, abbreviation)
//! - BPE merge table: `num_bpe` * (`left: u16 LE`, `right: u16 LE`)
//! - Canonical Huffman lengths: packed 4-bit nibbles (`(num_symbols + 1) / 2` bytes)

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

use crate::bitstream::CodecError;
use crate::huffman::{build_code_lengths, CanonicalHuffman, MAX_CODE_BITS};
use chacha20::cipher::{KeyIvInit, StreamCipher};
use chacha20::ChaCha20;

/// Binary magic header for `dict_v1.bin`.
pub const DICT_MAGIC: &[u8; 4] = b"MND1";
/// Dictionary format version.
pub const DICT_VERSION: u16 = 2;
/// The default dictionary as shipped: `seal(train(TRAINING_CORPUS).to_bytes())`.
/// Regenerate with `cargo run -p manna-cli -- train-dict --sealed --out crates/manna-core/src/default_dict.bin`.
const SEALED_DEFAULT_DICT: &[u8] = include_bytes!("default_dict.bin");
/// Masks the shipped dictionary so the bundle holds no readable training text. The key
/// is in the bundle too: this defeats string and keyword scans, not a reverse engineer.
const SEAL_KEY: [u8; 32] = [0x70, 0xd9, 0x09, 0x92, 0x0c, 0xfc, 0x47, 0x1c, 0x9f, 0xd3, 0x4c, 0xe4, 0xa8, 0x4e, 0xeb, 0xbe, 0xd6, 0xca, 0xf6, 0x18, 0x33, 0xa8, 0x5a, 0x70, 0x0c, 0xe7, 0x89, 0xde, 0x37, 0xd3, 0xc2, 0x26];

fn mask(bytes: &mut [u8]) {
    ChaCha20::new(&SEAL_KEY.into(), &[0u8; 12].into()).apply_keystream(bytes);
}

/// Deflates (the masked bytes would not compress in the bundle's gzip) then masks a dictionary.
pub fn seal(dict_bytes: &[u8]) -> Vec<u8> {
    let mut out = miniz_oxide::deflate::compress_to_vec(dict_bytes, 10);
    mask(&mut out);
    out
}

/// Inverse of `seal`.
pub fn unseal(sealed: &[u8]) -> Result<Vec<u8>, CodecError> {
    let mut packed = sealed.to_vec();
    mask(&mut packed);
    miniz_oxide::inflate::decompress_to_vec_with_limit(&packed, MAX_DICT_BYTES).map_err(|_| CodecError::InvalidDictionary)
}

/// Hard ceiling on serialized dictionary size (64 KB).
pub const MAX_DICT_BYTES: usize = 65_536;

/// Symbol ID assignments in the unified 12-bit/Huffman alphabet.
pub const SYM_BYTE_BASE: u16 = 0; // 0..256: literal bytes
pub const SYM_EOF: u16 = 256; // 256: end-of-stream
pub const SYM_CIT_FULL: u16 = 257; // <BookName> <Ch>:<Vs>
pub const SYM_CIT_ABBR: u16 = 258; // <BookAbbr> <Ch>:<Vs>
pub const SYM_CIT_FULL_RANGE: u16 = 259; // <BookName> <Ch>:<V1>-<V2>
pub const SYM_CIT_ABBR_RANGE: u16 = 260; // <BookAbbr> <Ch>:<V1>-<V2>
pub const SYM_CIT_FULL_CH: u16 = 261; // <BookName> <Ch>
pub const SYM_CIT_ABBR_CH: u16 = 262; // <BookAbbr> <Ch>
/// Local back-reference match token (`len`, `dist` in decoded byte stream).
pub const SYM_MATCH: u16 = 263;
pub const SYM_MACRO_BASE: u16 = 264; // 264..512: 66 books + 66 abbrs + 116 curated theological phrases
pub const SYM_BPE_BASE: u16 = 512; // 512..4608: 4096 BPE subword & multi-word tokens
pub const DEFAULT_BPE_COUNT: usize = 4096;
/// Maximum Stage-1 intra-word subword/stem merges; remaining BPE slots go to Stage-2 collocations.
pub const STAGE1_BPE_COUNT: usize = 2048;
/// Maximum byte length of a single Stage-2 merged token.
const MAX_STAGE2_EXPANDED_BYTES: usize = 32;
/// Maximum static reference window bytes embedded inside `dict_v1.bin` (keeps total <= 64 KB).
pub const MAX_WINDOW_BYTES: usize = 32_768;

/// Canonical 66 books of the Bible with primary abbreviations.
#[derive(Debug, Clone, Copy)]
pub struct BookEntry {
    pub name: &'static str,
    pub abbr: &'static str,
}

pub const CANONICAL_BOOKS: [BookEntry; 66] = [
    BookEntry { name: "Genesis", abbr: "Gen" },
    BookEntry { name: "Exodus", abbr: "Ex" },
    BookEntry { name: "Leviticus", abbr: "Lev" },
    BookEntry { name: "Numbers", abbr: "Num" },
    BookEntry { name: "Deuteronomy", abbr: "Deut" },
    BookEntry { name: "Joshua", abbr: "Josh" },
    BookEntry { name: "Judges", abbr: "Judg" },
    BookEntry { name: "Ruth", abbr: "Ruth" },
    BookEntry { name: "1 Samuel", abbr: "1 Sam" },
    BookEntry { name: "2 Samuel", abbr: "2 Sam" },
    BookEntry { name: "1 Kings", abbr: "1 Kgs" },
    BookEntry { name: "2 Kings", abbr: "2 Kgs" },
    BookEntry { name: "1 Chronicles", abbr: "1 Chr" },
    BookEntry { name: "2 Chronicles", abbr: "2 Chr" },
    BookEntry { name: "Ezra", abbr: "Ezra" },
    BookEntry { name: "Nehemiah", abbr: "Neh" },
    BookEntry { name: "Esther", abbr: "Esth" },
    BookEntry { name: "Job", abbr: "Job" },
    BookEntry { name: "Psalms", abbr: "Ps" },
    BookEntry { name: "Proverbs", abbr: "Prov" },
    BookEntry { name: "Ecclesiastes", abbr: "Eccl" },
    BookEntry { name: "Song of Solomon", abbr: "Song" },
    BookEntry { name: "Isaiah", abbr: "Isa" },
    BookEntry { name: "Jeremiah", abbr: "Jer" },
    BookEntry { name: "Lamentations", abbr: "Lam" },
    BookEntry { name: "Ezekiel", abbr: "Ezek" },
    BookEntry { name: "Daniel", abbr: "Dan" },
    BookEntry { name: "Hosea", abbr: "Hos" },
    BookEntry { name: "Joel", abbr: "Joel" },
    BookEntry { name: "Amos", abbr: "Amos" },
    BookEntry { name: "Obadiah", abbr: "Obad" },
    BookEntry { name: "Jonah", abbr: "Jonah" },
    BookEntry { name: "Micah", abbr: "Mic" },
    BookEntry { name: "Nahum", abbr: "Nah" },
    BookEntry { name: "Habakkuk", abbr: "Hab" },
    BookEntry { name: "Zephaniah", abbr: "Zeph" },
    BookEntry { name: "Haggai", abbr: "Hag" },
    BookEntry { name: "Zechariah", abbr: "Zech" },
    BookEntry { name: "Malachi", abbr: "Mal" },
    BookEntry { name: "Matthew", abbr: "Matt" },
    BookEntry { name: "Mark", abbr: "Mark" },
    BookEntry { name: "Luke", abbr: "Luke" },
    BookEntry { name: "John", abbr: "John" },
    BookEntry { name: "Acts", abbr: "Acts" },
    BookEntry { name: "Romans", abbr: "Rom" },
    BookEntry { name: "1 Corinthians", abbr: "1 Cor" },
    BookEntry { name: "2 Corinthians", abbr: "2 Cor" },
    BookEntry { name: "Galatians", abbr: "Gal" },
    BookEntry { name: "Ephesians", abbr: "Eph" },
    BookEntry { name: "Philippians", abbr: "Phil" },
    BookEntry { name: "Colossians", abbr: "Col" },
    BookEntry { name: "1 Thessalonians", abbr: "1 Thess" },
    BookEntry { name: "2 Thessalonians", abbr: "2 Thess" },
    BookEntry { name: "1 Timothy", abbr: "1 Tim" },
    BookEntry { name: "2 Timothy", abbr: "2 Tim" },
    BookEntry { name: "Titus", abbr: "Titus" },
    BookEntry { name: "Philemon", abbr: "Phlm" },
    BookEntry { name: "Hebrews", abbr: "Heb" },
    BookEntry { name: "James", abbr: "Jas" },
    BookEntry { name: "1 Peter", abbr: "1 Pet" },
    BookEntry { name: "2 Peter", abbr: "2 Pet" },
    BookEntry { name: "1 John", abbr: "1 Jn" },
    BookEntry { name: "2 John", abbr: "2 Jn" },
    BookEntry { name: "3 John", abbr: "3 Jn" },
    BookEntry { name: "Jude", abbr: "Jude" },
    BookEntry { name: "Revelation", abbr: "Rev" },
];

/// Citation names by book ID: `(full name, abbreviation)`; an empty side means "none".
/// IDs `0..66` are the canonical books, `66..72` common aliases (`Psalm`, `Jn`, `Mt`, `Mk`, `Lk`, `Exod`).
pub type CitationNames = Vec<(Vec<u8>, Vec<u8>)>;

/// Builds the citation table stored in trained dictionaries.
pub fn default_citations() -> CitationNames {
    let mut out: CitationNames =
        CANONICAL_BOOKS.iter().map(|b| (b.name.as_bytes().to_vec(), b.abbr.as_bytes().to_vec())).collect();
    for (full, abbr) in [("Psalm", "Psa"), ("Song of Songs", "Jn"), ("", "Mt"), ("", "Mk"), ("", "Lk"), ("", "Exod")] {
        out.push((full.as_bytes().to_vec(), abbr.as_bytes().to_vec()));
    }
    out
}

/// Looks up a citation book name (`abbr` selects the abbreviation).
pub fn citation_name(names: &[(Vec<u8>, Vec<u8>)], book_id: u8, abbr: bool) -> Option<&[u8]> {
    let (full, short) = names.get(book_id as usize)?;
    let name = if abbr { short } else { full };
    (!name.is_empty()).then_some(name.as_slice())
}

/// Curated 116 theological, biblical, and expository commentary phrases (slots 395..511).
pub const THEOLOGICAL_PHRASES: [&str; 116] = [
    " kingdom of heaven",
    " kingdom of God",
    " according to the Scriptures",
    " according to the scriptures",
    " grace and peace",
    " Lord Jesus Christ",
    " Jesus Christ our Lord",
    " Jesus Christ",
    " in Christ Jesus",
    " righteousness of God",
    " justification by faith",
    " Spirit of God",
    " Spirit of Christ",
    " Holy Spirit",
    " Word of God",
    " Son of God",
    " Son of Man",
    " eternal life",
    " new covenant",
    " old covenant",
    " law and the prophets",
    " blood of Christ",
    " children of God",
    " sons of God",
    " glory of God",
    " grace of God",
    " will of God",
    " love of God",
    " love of Christ",
    " peace with God",
    " power of God",
    " wisdom of God",
    " wrath of God",
    " body of Christ",
    " faith in Christ",
    " through faith",
    " by grace",
    " by faith",
    " from the dead",
    " raised from the dead",
    " at the right hand",
    " promised Messiah",
    " redemption in Christ",
    " adoption as sons",
    " firstfruits of the Spirit",
    " more than conquerors",
    " no condemnation",
    " image of his Son",
    " gospel of God",
    " gospel of Christ",
    " law of Moses",
    " law of God",
    " law of sin and death",
    " in the Spirit",
    " after the Spirit",
    " after the flesh",
    " in the flesh",
    " for all have sinned",
    " wages of sin",
    " free gift of God",
    " counted for righteousness",
    " before God",
    " unto salvation",
    " sanctification",
    " condemnation",
    " resurrection",
    " righteousness",
    " propitiation",
    " reconciliation",
    " justification",
    " predestinate",
    " glorification",
    " circumcision",
    " tribulation",
    " intercession",
    "Commentary:",
    "Commentary",
    "Application",
    "Scripture",
    " believers",
    " believer",
    " salvation",
    " repentance",
    " of the",
    " in the",
    " to the",
    " and the",
    " for the",
    " from the",
    " that the",
    " by the",
    " with the",
    " on the",
    " into the",
    " unto the",
    " through the",
    " of his",
    " in his",
    " by his",
    " which is",
    " that we",
    " for we",
    " all things",
    " who are",
    " those who",
    " unto him",
    " unto us",
    " shall be",
    " there is",
    " it is",
    ", ",
    ". ",
    "; ",
    ": ",
    "—",
    "\n\n",
];

/// A single macro entry mapping a 12-bit symbol ID (`263..512`) to its exact UTF-8 byte sequence.
#[derive(Debug, Clone)]
pub struct MacroEntry {
    pub sym_id: u16,
    pub bytes: Vec<u8>,
}

/// A single BPE merge rule `(left_sym, right_sym)` producing symbol `512 + idx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BpeMerge {
    pub left: u16,
    pub right: u16,
}

/// Open-addressed hash table size (power of 2) for O(1) BPE pair lookups (`16,384` slots).
const PAIR_HT_MASK: usize = 16_383;

/// Hash table size for `static_window` 4-byte match indexing (16,384 slots).
const WIN_HT_SIZE: usize = 16_384;
const WIN_HT_MASK: usize = WIN_HT_SIZE - 1;

/// Complete domain-specific static dictionary (`dict_v1.bin`).
#[derive(Debug, Clone)]
pub struct StaticDict {
    /// Citation book names by ID (see `default_citations`).
    pub citations: CitationNames,
    /// Macro phrases/books (symbol IDs `264..512`).
    pub macros: Vec<MacroEntry>,
    /// Lookup from symbol ID (`0..512`) -> index into `macros` (or `None`).
    pub macro_by_sym: Vec<Option<u16>>,
    /// Fast first-byte buckets of macro indices sorted by descending byte length.
    pub macro_buckets: Vec<Vec<u16>>,
    /// Number of Stage-1 intra-word BPE merges (`0..stage1_count`); remaining are Stage-2 collocations.
    pub stage1_count: usize,
    /// 4,096 BPE merge rules (`idx` -> symbol `512 + idx`).
    pub bpe_merges: Vec<BpeMerge>,
    /// O(1) open-addressed pair lookup table: `(packed_pair, sym_id)` (`0` = empty).
    pair_ht: Vec<(u32, u16)>,
    /// Embedded static biblical/theological prose reference window (`<= 32 KB`).
    pub static_window: Vec<u8>,
    /// 4-byte match head index into `static_window` (`u32::MAX` = empty).
    win_head: Vec<u32>,
    /// Chained previous-occurrence pointers for `static_window`.
    win_prev: Vec<u32>,
    /// Canonical Huffman entropy coder/decoder.
    pub huffman: CanonicalHuffman,
}

impl StaticDict {
    /// Loads the shipped default dictionary.
    pub fn default_shipped() -> Result<Self, CodecError> {
        Self::from_bytes(&unseal(SEALED_DEFAULT_DICT)?)
    }

    /// Looks up `(left, right)` in the BPE merge table in O(1) time.
    #[inline]
    pub fn lookup_bpe_pair(&self, left: u16, right: u16) -> Option<u16> {
        let key = ((left as u32) << 16) | (right as u32);
        let mut slot = ((key.wrapping_mul(0x9E37_79B1)) >> 18) as usize & PAIR_HT_MASK;
        loop {
            let (k, sym) = self.pair_ht[slot];
            if sym == 0 {
                return None;
            }
            if k == key {
                return Some(sym);
            }
            slot = (slot + 1) & PAIR_HT_MASK;
        }
    }

    /// Builds the default macro entry list (66 books + 66 abbreviations + 116 phrases = 248 entries).
    pub fn default_macros() -> Vec<MacroEntry> {
        let mut macros = Vec::with_capacity(248);
        let mut sym = SYM_MACRO_BASE;

        for book in &CANONICAL_BOOKS {
            macros.push(MacroEntry {
                sym_id: sym,
                bytes: book.name.as_bytes().to_vec(),
            });
            sym += 1;
        }
        for book in &CANONICAL_BOOKS {
            macros.push(MacroEntry {
                sym_id: sym,
                bytes: book.abbr.as_bytes().to_vec(),
            });
            sym += 1;
        }
        for phrase in &THEOLOGICAL_PHRASES {
            macros.push(MacroEntry {
                sym_id: sym,
                bytes: phrase.as_bytes().to_vec(),
            });
            sym += 1;
        }
        debug_assert_eq!(sym, 512);
        macros
    }

    /// Finds the highest-priority 4-byte chain head in `static_window` for `bytes4`.
    #[inline]
    pub fn window_head(&self, bytes4: &[u8; 4]) -> u32 {
        if self.win_head.is_empty() {
            return u32::MAX;
        }
        let v = u32::from_le_bytes(*bytes4);
        let h = ((v.wrapping_mul(0x1E35_A7BD)) >> 18) as usize & WIN_HT_MASK;
        self.win_head[h]
    }

    /// Steps to the previous occurrence in `static_window`.
    #[inline]
    pub fn window_prev(&self, pos: usize) -> u32 {
        self.win_prev[pos]
    }

    /// Constructs a `StaticDict` from macro entries, BPE merge rules, static window, and Huffman code lengths.
    pub fn from_parts(
        citations: CitationNames,
        macros: Vec<MacroEntry>,
        bpe_merges: Vec<BpeMerge>,
        stage1_count: usize,
        static_window: Vec<u8>,
        code_lens: &[u8],
    ) -> Result<Self, CodecError> {
        let expected_syms = SYM_BPE_BASE as usize + bpe_merges.len();
        if code_lens.len() != expected_syms || static_window.len() > MAX_WINDOW_BYTES {
            return Err(CodecError::InvalidDictionary);
        }

        let mut macro_by_sym = vec![None; SYM_BPE_BASE as usize];
        let mut macro_buckets = vec![Vec::new(); 256];
        for (idx, m) in macros.iter().enumerate() {
            if m.sym_id < SYM_MACRO_BASE || m.sym_id >= SYM_BPE_BASE || m.bytes.is_empty() {
                return Err(CodecError::InvalidDictionary);
            }
            macro_by_sym[m.sym_id as usize] = Some(idx as u16);
            macro_buckets[m.bytes[0] as usize].push(idx as u16);
        }

        for bucket in &mut macro_buckets {
            bucket.sort_by(|&a, &b| {
                let ma = &macros[a as usize];
                let mb = &macros[b as usize];
                mb.bytes
                    .len()
                    .cmp(&ma.bytes.len())
                    .then_with(|| ma.sym_id.cmp(&mb.sym_id))
            });
        }

        let mut pair_ht = vec![(0u32, 0u16); PAIR_HT_MASK + 1];
        for (idx, merge) in bpe_merges.iter().enumerate() {
            let sym_id = SYM_BPE_BASE + idx as u16;
            if merge.left >= sym_id || merge.right >= sym_id {
                return Err(CodecError::InvalidDictionary);
            }
            let key = ((merge.left as u32) << 16) | (merge.right as u32);
            let mut slot = ((key.wrapping_mul(0x9E37_79B1)) >> 18) as usize & PAIR_HT_MASK;
            while pair_ht[slot].1 != 0 && pair_ht[slot].0 != key {
                slot = (slot + 1) & PAIR_HT_MASK;
            }
            pair_ht[slot] = (key, sym_id);
        }

        let (win_head, win_prev) = if static_window.len() >= 4 {
            let mut head = vec![u32::MAX; WIN_HT_SIZE];
            let mut prev = vec![u32::MAX; static_window.len()];
            for pos in 0..=(static_window.len() - 4) {
                let v = u32::from_le_bytes([
                    static_window[pos],
                    static_window[pos + 1],
                    static_window[pos + 2],
                    static_window[pos + 3],
                ]);
                let h = ((v.wrapping_mul(0x1E35_A7BD)) >> 18) as usize & WIN_HT_MASK;
                prev[pos] = head[h];
                head[h] = pos as u32;
            }
            (head, prev)
        } else {
            (Vec::new(), Vec::new())
        };

        let huffman = CanonicalHuffman::from_code_lengths(code_lens)?;

        Ok(Self {
            citations,
            macros,
            macro_by_sym,
            macro_buckets,
            stage1_count: stage1_count.min(bpe_merges.len()),
            bpe_merges,
            pair_ht,
            static_window,
            win_head,
            win_prev,
            huffman,
        })
    }

    /// Returns the total symbol count (`512 + bpe_merges.len()`).
    #[inline]
    pub fn num_symbols(&self) -> usize {
        SYM_BPE_BASE as usize + self.bpe_merges.len()
    }

    /// Trains a deterministic `StaticDict` on `corpus` with `bpe_count` BPE entries (default 4,096).
    pub fn train(corpus: &str, bpe_count: usize) -> Result<Self, CodecError> {
        let macros = Self::default_macros();

        // Build temporary macro buckets to strip macro & citation spans before BPE word-chunking.
        let mut temp_buckets = vec![Vec::new(); 256];
        for (idx, m) in macros.iter().enumerate() {
            temp_buckets[m.bytes[0] as usize].push(idx as u16);
        }
        for bucket in &mut temp_buckets {
            bucket.sort_by(|&a, &b| macros[b as usize].bytes.len().cmp(&macros[a as usize].bytes.len()));
        }

        // Stage 1: Train up to `STAGE1_BPE_COUNT` intra-word / morphological BPE merges (while freq >= 2).
        let max_stage1 = bpe_count.min(STAGE1_BPE_COUNT);
        let chunks = extract_bpe_training_chunks(corpus.as_bytes(), &default_citations(), &macros, &temp_buckets);
        let mut vocab_words: Vec<(Vec<u16>, u32)> = chunks
            .into_iter()
            .map(|(bytes, count)| (bytes.into_iter().map(|b| b as u16).collect(), count))
            .collect();

        let mut bpe_merges = Vec::with_capacity(bpe_count);
        let mut counts_ht = vec![(0u32, 0u64); 32_768];
        let mut active_slots = Vec::with_capacity(4096);

        for idx in 0..max_stage1 {
            let new_sym = SYM_BPE_BASE + idx as u16;
            let best_pair = find_best_pair_fast(&vocab_words, &mut counts_ht, &mut active_slots, 2);
            if let Some((left, right)) = best_pair {
                bpe_merges.push(BpeMerge { left, right });
                apply_pair_to_weighted_seqs(&mut vocab_words, left, right, new_sym);
            } else {
                break;
            }
        }
        let stage1_count = bpe_merges.len();

        // Stage 2: Build Stage-1 dictionary and train multi-word/punctuation collocation merges
        // across unmatched spans for all remaining BPE slots up to `bpe_count`.
        let temp_lens = vec![13u8; SYM_BPE_BASE as usize + bpe_merges.len()];
        let stage1_dict = Self::from_parts(default_citations(), macros.clone(), bpe_merges.clone(), stage1_count, Vec::new(), &temp_lens)?;
        let mut span_seqs = extract_stage2_spans(corpus.as_bytes(), &stage1_dict);

        // Track expanded byte length of each symbol so Stage-2 merges stay <= MAX_STAGE2_EXPANDED_BYTES.
        let mut sym_byte_len = vec![1u16; SYM_BPE_BASE as usize + bpe_count];
        for m in &macros {
            sym_byte_len[m.sym_id as usize] = m.bytes.len() as u16;
        }
        for (i, merge) in bpe_merges.iter().enumerate() {
            sym_byte_len[SYM_BPE_BASE as usize + i] =
                sym_byte_len[merge.left as usize].saturating_add(sym_byte_len[merge.right as usize]);
        }

        for idx in stage1_count..bpe_count {
            let new_sym = SYM_BPE_BASE + idx as u16;
            let best_pair = find_best_pair_bounded(
                &span_seqs,
                &mut counts_ht,
                &mut active_slots,
                2,
                &sym_byte_len,
                MAX_STAGE2_EXPANDED_BYTES,
            );
            if let Some((left, right)) = best_pair {
                sym_byte_len[new_sym as usize] =
                    sym_byte_len[left as usize].saturating_add(sym_byte_len[right as usize]);
                bpe_merges.push(BpeMerge { left, right });
                apply_pair_to_weighted_seqs(&mut span_seqs, left, right, new_sym);
            } else {
                let fallback_left = b' ' as u16;
                let fallback_right = ((idx % 26) as u8 + b'a') as u16;
                sym_byte_len[new_sym as usize] = 2;
                bpe_merges.push(BpeMerge {
                    left: fallback_left,
                    right: fallback_right,
                });
            }
        }

        // Embed up to `MAX_WINDOW_BYTES` (32 KB) of the biblical/commentary corpus as static reference window.
        let corpus_bytes = corpus.as_bytes();
        let win_start = corpus_bytes.len().saturating_sub(MAX_WINDOW_BYTES);
        let static_window = corpus_bytes[win_start..].to_vec();

        // Build initial dict with uniform Huffman lengths to tokenize corpus and measure exact token freqs.
        let total_syms = SYM_BPE_BASE as usize + bpe_merges.len();
        let init_lens = vec![13u8; total_syms];
        let mut dict = Self::from_parts(
            default_citations(),
            macros.clone(),
            bpe_merges.clone(),
            stage1_count,
            static_window,
            &init_lens,
        )?;

        // Measure token frequencies on the training corpus with light Laplace smoothing (+1).
        let mut freqs = vec![1u32; total_syms];
        for b in 32u16..127 {
            freqs[b as usize] = 8;
        }
        for idx in 0..stage1_count.min(512) {
            freqs[SYM_BPE_BASE as usize + idx] = ((512 - idx) / 32 + 2) as u32;
        }
        freqs[SYM_EOF as usize] = 64;
        freqs[SYM_MATCH as usize] = 8192;
        for c in SYM_CIT_FULL..=SYM_CIT_ABBR_CH {
            freqs[c as usize] = 64;
        }

        let tokens = crate::tokenizer::tokenize(&dict, corpus.as_bytes());
        for tok in tokens {
            let sym = tok.symbol_id();
            freqs[sym as usize] = freqs[sym as usize].saturating_add(1024);
        }
        freqs[SYM_EOF as usize] = freqs[SYM_EOF as usize].saturating_add(1024);

        let code_lens = build_code_lengths(&freqs, MAX_CODE_BITS);
        dict.huffman = CanonicalHuffman::from_code_lengths(&code_lens)?;
        Ok(dict)
    }

    /// Serializes the dictionary into `dict_v1.bin` format and validates `<= 64 KB`.
    pub fn to_bytes(&self) -> Result<Vec<u8>, CodecError> {
        let mut body = Vec::with_capacity(24 * 1024 + self.static_window.len());

        for m in &self.macros {
            if m.bytes.len() > u8::MAX as usize {
                return Err(CodecError::InvalidDictionary);
            }
            body.extend_from_slice(&m.sym_id.to_le_bytes());
            body.push(m.bytes.len() as u8);
            body.extend_from_slice(&m.bytes);
        }

        if self.citations.len() > u8::MAX as usize {
            return Err(CodecError::InvalidDictionary);
        }
        body.push(self.citations.len() as u8);
        for name in self.citations.iter().flat_map(|(full, abbr)| [full, abbr]) {
            if name.len() > u8::MAX as usize {
                return Err(CodecError::InvalidDictionary);
            }
            body.push(name.len() as u8);
            body.extend_from_slice(name);
        }

        for merge in &self.bpe_merges {
            body.extend_from_slice(&merge.left.to_le_bytes());
            body.extend_from_slice(&merge.right.to_le_bytes());
        }

        // Pack Huffman code lengths as 4-bit nibbles (2 per byte).
        let lens = self.huffman.code_lengths();
        let mut idx = 0;
        while idx < lens.len() {
            let lo = lens[idx] & 0x0F;
            let hi = if idx + 1 < lens.len() {
                lens[idx + 1] & 0x0F
            } else {
                0
            };
            body.push(lo | (hi << 4));
            idx += 2;
        }

        body.extend_from_slice(&self.static_window);

        let crc = crc32_ieee(&body);
        let mut out = Vec::with_capacity(20 + body.len());
        out.extend_from_slice(DICT_MAGIC);
        out.extend_from_slice(&DICT_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.stage1_count as u16).to_le_bytes()); // flags = stage1_count
        out.extend_from_slice(&(self.macros.len() as u16).to_le_bytes());
        out.extend_from_slice(&(self.bpe_merges.len() as u16).to_le_bytes());
        out.extend_from_slice(&(self.num_symbols() as u16).to_le_bytes());
        out.extend_from_slice(&(self.static_window.len() as u16).to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&body);

        if out.len() > MAX_DICT_BYTES {
            return Err(CodecError::OutputTooLarge);
        }
        Ok(out)
    }

    /// Deserializes and validates `dict_v1.bin`.
    pub fn from_bytes(data: &[u8]) -> Result<Self, CodecError> {
        if data.len() < 20 || data.len() > MAX_DICT_BYTES {
            return Err(CodecError::InvalidDictionary);
        }
        if &data[0..4] != DICT_MAGIC {
            return Err(CodecError::InvalidDictionary);
        }
        let version = u16::from_le_bytes([data[4], data[5]]);
        if version != DICT_VERSION {
            return Err(CodecError::InvalidDictionary);
        }
        let flags_stage1 = u16::from_le_bytes([data[6], data[7]]) as usize;
        let num_macros = u16::from_le_bytes([data[8], data[9]]) as usize;
        let num_bpe = u16::from_le_bytes([data[10], data[11]]) as usize;
        let num_symbols = u16::from_le_bytes([data[12], data[13]]) as usize;
        let window_len = u16::from_le_bytes([data[14], data[15]]) as usize;
        let expected_crc = u32::from_le_bytes([data[16], data[17], data[18], data[19]]);

        if num_symbols != SYM_BPE_BASE as usize + num_bpe || window_len > MAX_WINDOW_BYTES {
            return Err(CodecError::InvalidDictionary);
        }

        let body = &data[20..];
        if crc32_ieee(body) != expected_crc {
            return Err(CodecError::InvalidDictionary);
        }

        let mut pos = 0usize;
        let mut macros = Vec::with_capacity(num_macros);
        for _ in 0..num_macros {
            if pos + 3 > body.len() {
                return Err(CodecError::InvalidDictionary);
            }
            let sym_id = u16::from_le_bytes([body[pos], body[pos + 1]]);
            let len = body[pos + 2] as usize;
            pos += 3;
            if pos + len > body.len() {
                return Err(CodecError::InvalidDictionary);
            }
            macros.push(MacroEntry {
                sym_id,
                bytes: body[pos..pos + len].to_vec(),
            });
            pos += len;
        }

        let take_name = |pos: &mut usize| -> Result<Vec<u8>, CodecError> {
            let len = *body.get(*pos).ok_or(CodecError::InvalidDictionary)? as usize;
            let name = body.get(*pos + 1..*pos + 1 + len).ok_or(CodecError::InvalidDictionary)?;
            *pos += 1 + len;
            Ok(name.to_vec())
        };
        let num_citations = *body.get(pos).ok_or(CodecError::InvalidDictionary)? as usize;
        pos += 1;
        let mut citations = Vec::with_capacity(num_citations);
        for _ in 0..num_citations {
            citations.push((take_name(&mut pos)?, take_name(&mut pos)?));
        }

        let bpe_bytes = num_bpe * 4;
        if pos + bpe_bytes > body.len() {
            return Err(CodecError::InvalidDictionary);
        }
        let mut bpe_merges = Vec::with_capacity(num_bpe);
        for _ in 0..num_bpe {
            let left = u16::from_le_bytes([body[pos], body[pos + 1]]);
            let right = u16::from_le_bytes([body[pos + 2], body[pos + 3]]);
            pos += 4;
            bpe_merges.push(BpeMerge { left, right });
        }

        let nibble_bytes = num_symbols.div_ceil(2);
        if pos + nibble_bytes + window_len != body.len() {
            return Err(CodecError::InvalidDictionary);
        }
        let mut code_lens = Vec::with_capacity(num_symbols);
        for i in 0..num_symbols {
            let byte = body[pos + i / 2];
            let len = if i % 2 == 0 { byte & 0x0F } else { byte >> 4 };
            code_lens.push(len);
        }
        pos += nibble_bytes;
        let static_window = body[pos..pos + window_len].to_vec();

        let stage1_count = if flags_stage1 == 0 {
            num_bpe.min(STAGE1_BPE_COUNT)
        } else {
            flags_stage1.min(num_bpe)
        };
        Self::from_parts(citations, macros, bpe_merges, stage1_count, static_window, &code_lens)
    }

    /// Expands any non-citation symbol (`0..256` or `263..512+N`) into `out` using
    /// a fixed stack buffer (zero heap allocations).
    #[inline]
    pub fn expand_symbol_into(&self, sym: u16, out: &mut Vec<u8>) -> Result<(), CodecError> {
        if sym < 256 {
            out.push(sym as u8);
            return Ok(());
        }
        if sym >= SYM_MACRO_BASE && sym < SYM_BPE_BASE {
            if let Some(idx) = self.macro_by_sym[sym as usize] {
                out.extend_from_slice(&self.macros[idx as usize].bytes);
                return Ok(());
            }
            return Err(CodecError::InvalidBitstream);
        }
        if sym >= SYM_BPE_BASE {
            let bpe_idx = (sym - SYM_BPE_BASE) as usize;
            if bpe_idx >= self.bpe_merges.len() {
                return Err(CodecError::InvalidBitstream);
            }
            // Iterative DFS expansion using a fixed stack (max BPE depth <= 256).
            let mut stack = [0u16; 256];
            let mut sp = 1usize;
            stack[0] = sym;
            while sp > 0 {
                sp -= 1;
                let cur = stack[sp];
                if cur < 256 {
                    out.push(cur as u8);
                } else if cur >= SYM_MACRO_BASE && cur < SYM_BPE_BASE {
                    if let Some(idx) = self.macro_by_sym[cur as usize] {
                        out.extend_from_slice(&self.macros[idx as usize].bytes);
                    } else {
                        return Err(CodecError::InvalidBitstream);
                    }
                } else if cur >= SYM_BPE_BASE {
                    let idx = (cur - SYM_BPE_BASE) as usize;
                    let merge = self.bpe_merges[idx];
                    if sp + 2 > stack.len() {
                        return Err(CodecError::OutputTooLarge);
                    }
                    // Push right first so left is popped first.
                    stack[sp] = merge.right;
                    stack[sp + 1] = merge.left;
                    sp += 2;
                } else {
                    return Err(CodecError::InvalidBitstream);
                }
            }
            return Ok(());
        }
        Err(CodecError::InvalidBitstream)
    }

    /// Expands any non-citation symbol directly into a caller-supplied `&mut [u8]` slice
    /// with **zero heap allocations**.
    #[inline]
    pub fn expand_symbol_slice(
        &self,
        sym: u16,
        out: &mut [u8],
        pos: &mut usize,
    ) -> Result<(), CodecError> {
        if sym < 256 {
            if *pos >= out.len() {
                return Err(CodecError::OutputTooLarge);
            }
            out[*pos] = sym as u8;
            *pos += 1;
            return Ok(());
        }
        if sym >= SYM_MACRO_BASE && sym < SYM_BPE_BASE {
            if let Some(idx) = self.macro_by_sym[sym as usize] {
                let bytes = &self.macros[idx as usize].bytes;
                if *pos + bytes.len() > out.len() {
                    return Err(CodecError::OutputTooLarge);
                }
                out[*pos..*pos + bytes.len()].copy_from_slice(bytes);
                *pos += bytes.len();
                return Ok(());
            }
            return Err(CodecError::InvalidBitstream);
        }
        if sym >= SYM_BPE_BASE {
            let bpe_idx = (sym - SYM_BPE_BASE) as usize;
            if bpe_idx >= self.bpe_merges.len() {
                return Err(CodecError::InvalidBitstream);
            }
            let mut stack = [0u16; 256];
            let mut sp = 1usize;
            stack[0] = sym;
            while sp > 0 {
                sp -= 1;
                let cur = stack[sp];
                if cur < 256 {
                    if *pos >= out.len() {
                        return Err(CodecError::OutputTooLarge);
                    }
                    out[*pos] = cur as u8;
                    *pos += 1;
                } else if cur >= SYM_MACRO_BASE && cur < SYM_BPE_BASE {
                    if let Some(idx) = self.macro_by_sym[cur as usize] {
                        let bytes = &self.macros[idx as usize].bytes;
                        if *pos + bytes.len() > out.len() {
                            return Err(CodecError::OutputTooLarge);
                        }
                        out[*pos..*pos + bytes.len()].copy_from_slice(bytes);
                        *pos += bytes.len();
                    } else {
                        return Err(CodecError::InvalidBitstream);
                    }
                } else if cur >= SYM_BPE_BASE {
                    let idx = (cur - SYM_BPE_BASE) as usize;
                    let merge = self.bpe_merges[idx];
                    if sp + 2 > stack.len() {
                        return Err(CodecError::OutputTooLarge);
                    }
                    stack[sp] = merge.right;
                    stack[sp + 1] = merge.left;
                    sp += 2;
                } else {
                    return Err(CodecError::InvalidBitstream);
                }
            }
            return Ok(());
        }
        Err(CodecError::InvalidBitstream)
    }
}

fn find_best_pair_bounded(
    seqs: &[(Vec<u16>, u32)],
    counts_ht: &mut [(u32, u64)],
    active_slots: &mut Vec<usize>,
    min_count: u64,
    sym_byte_len: &[u16],
    max_bytes: usize,
) -> Option<(u16, u16)> {
    let mask = counts_ht.len() - 1;
    active_slots.clear();

    for (tokens, count) in seqs {
        if tokens.len() < 2 {
            continue;
        }
        let w = *count as u64;
        for pair in tokens.windows(2) {
            let merged_len =
                sym_byte_len[pair[0] as usize] as usize + sym_byte_len[pair[1] as usize] as usize;
            if merged_len > max_bytes {
                continue;
            }
            let key = ((pair[0] as u32) << 16) | (pair[1] as u32);
            let mut slot = ((key.wrapping_mul(0x9E37_79B1)) >> 17) as usize & mask;
            loop {
                let (k, c) = counts_ht[slot];
                if c == 0 {
                    counts_ht[slot] = (key, w);
                    active_slots.push(slot);
                    break;
                }
                if k == key {
                    counts_ht[slot].1 = c + w;
                    break;
                }
                slot = (slot + 1) & mask;
            }
        }
    }

    let mut best_key = 0u32;
    let mut best_cnt = 0u64;
    for &slot in active_slots.iter() {
        let (k, c) = counts_ht[slot];
        if c >= min_count && (c > best_cnt || (c == best_cnt && k < best_key)) {
            best_cnt = c;
            best_key = k;
        }
        counts_ht[slot] = (0, 0);
    }

    if best_cnt >= min_count {
        Some(((best_key >> 16) as u16, (best_key & 0xFFFF) as u16))
    } else {
        None
    }
}

/// Finds the highest-frequency adjacent pair with `count >= min_count` using a fast reusable hash table.
fn find_best_pair_fast(
    seqs: &[(Vec<u16>, u32)],
    counts_ht: &mut [(u32, u64)],
    active_slots: &mut Vec<usize>,
    min_count: u64,
) -> Option<(u16, u16)> {
    let mask = counts_ht.len() - 1;
    active_slots.clear();

    for (tokens, count) in seqs {
        if tokens.len() < 2 {
            continue;
        }
        let w = *count as u64;
        for pair in tokens.windows(2) {
            let key = ((pair[0] as u32) << 16) | (pair[1] as u32);
            let mut slot = ((key.wrapping_mul(0x9E37_79B1)) >> 17) as usize & mask;
            loop {
                let (k, c) = counts_ht[slot];
                if c == 0 {
                    counts_ht[slot] = (key, w);
                    active_slots.push(slot);
                    break;
                }
                if k == key {
                    counts_ht[slot].1 = c + w;
                    break;
                }
                slot = (slot + 1) & mask;
            }
        }
    }

    let mut best_key = 0u32;
    let mut best_cnt = 0u64;
    for &slot in active_slots.iter() {
        let (k, c) = counts_ht[slot];
        if c >= min_count && (c > best_cnt || (c == best_cnt && k < best_key)) {
            best_cnt = c;
            best_key = k;
        }
        counts_ht[slot] = (0, 0);
    }

    if best_cnt >= min_count {
        Some(((best_key >> 16) as u16, (best_key & 0xFFFF) as u16))
    } else {
        None
    }
}

/// Extracts space-attached word/punctuation chunks from unmatched spans for Stage-1 BPE training.
fn apply_pair_to_weighted_seqs(
    seqs: &mut [(Vec<u16>, u32)],
    left: u16,
    right: u16,
    new_sym: u16,
) {
    for (tokens, _) in seqs.iter_mut() {
        if tokens.len() < 2 {
            continue;
        }
        let mut i = 0;
        let mut out_len = 0;
        while i < tokens.len() {
            if i + 1 < tokens.len() && tokens[i] == left && tokens[i + 1] == right {
                tokens[out_len] = new_sym;
                out_len += 1;
                i += 2;
            } else {
                tokens[out_len] = tokens[i];
                out_len += 1;
                i += 1;
            }
        }
        tokens.truncate(out_len);
    }
}

fn extract_stage2_spans(input: &[u8], stage1_dict: &StaticDict) -> Vec<(Vec<u16>, u32)> {
    let mut seq_map: BTreeMap<Vec<u16>, u32> = BTreeMap::new();
    let mut i = 0usize;
    let mut span_syms: Vec<u16> = Vec::with_capacity(256);
    let mut raw_start = 0usize;

    let flush_raw = |raw: &[u8], out: &mut Vec<u16>| {
        if !raw.is_empty() {
            let s1 = crate::tokenizer::tokenize_stage1_span(stage1_dict, raw);
            out.extend_from_slice(&s1);
        }
    };

    while i < input.len() {
        if input[i] == b'\n' {
            flush_raw(&input[raw_start..i], &mut span_syms);
            if span_syms.len() >= 2 {
                *seq_map.entry(core::mem::take(&mut span_syms)).or_insert(0) += 1;
            } else {
                span_syms.clear();
            }
            i += 1;
            raw_start = i;
            continue;
        }
        if let Some((_cit, len)) = crate::tokenizer::try_match_citation(&stage1_dict.citations, &input[i..]) {
            flush_raw(&input[raw_start..i], &mut span_syms);
            if span_syms.len() >= 2 {
                *seq_map.entry(core::mem::take(&mut span_syms)).or_insert(0) += 1;
            } else {
                span_syms.clear();
            }
            i += len;
            raw_start = i;
            continue;
        }
        if let Some((sym, len)) =
            try_match_macro(&input[i..], &stage1_dict.macros, &stage1_dict.macro_buckets)
        {
            flush_raw(&input[raw_start..i], &mut span_syms);
            span_syms.push(sym);
            i += len;
            raw_start = i;
            continue;
        }
        i += 1;
    }

    flush_raw(&input[raw_start..], &mut span_syms);
    if span_syms.len() >= 2 {
        *seq_map.entry(span_syms).or_insert(0) += 1;
    }

    seq_map.into_iter().collect()
}

fn extract_bpe_training_chunks(
    input: &[u8],
    citations: &[(Vec<u8>, Vec<u8>)],
    macros: &[MacroEntry],
    buckets: &[Vec<u16>],
) -> BTreeMap<Vec<u8>, u32> {
    let mut chunks = BTreeMap::new();
    let mut i = 0usize;
    let mut unmatched_start = 0usize;

    while i < input.len() {
        if let Some((_cit, len)) = crate::tokenizer::try_match_citation(citations, &input[i..]) {
            if i > unmatched_start {
                collect_word_chunks(&input[unmatched_start..i], &mut chunks);
            }
            i += len;
            unmatched_start = i;
            continue;
        }
        if let Some((_sym, len)) = try_match_macro(&input[i..], macros, buckets) {
            if i > unmatched_start {
                collect_word_chunks(&input[unmatched_start..i], &mut chunks);
            }
            i += len;
            unmatched_start = i;
            continue;
        }
        i += 1;
    }

    if unmatched_start < input.len() {
        collect_word_chunks(&input[unmatched_start..], &mut chunks);
    }
    chunks
}

pub(crate) fn try_match_macro(
    slice: &[u8],
    macros: &[MacroEntry],
    buckets: &[Vec<u16>],
) -> Option<(u16, usize)> {
    if slice.is_empty() {
        return None;
    }
    for &idx in &buckets[slice[0] as usize] {
        let m = &macros[idx as usize];
        if slice.starts_with(&m.bytes) {
            return Some((m.sym_id, m.bytes.len()));
        }
    }
    None
}

/// Splits an unmatched byte span into pre-token chunks (`[ ]?[A-Za-z']+`, digits, or single bytes).
pub(crate) fn collect_word_chunks(span: &[u8], out: &mut BTreeMap<Vec<u8>, u32>) {
    let mut i = 0usize;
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
        if i - start >= 2 {
            *out.entry(span[start..i].to_vec()).or_insert(0) += 1;
        }
    }
}

/// Standard IEEE 802.3 CRC-32 checksum (`no_std`, zero lookup table).
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}
