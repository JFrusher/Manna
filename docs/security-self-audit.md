# Security self-audit

**This is not an independent review.** It was carried out by the same agent that wrote the code, in December 2026. It looks for defects that can be shown with evidence. It cannot replace a review by someone with no stake in the design.

## Scope

Everything that handles bytes from outside the app, or keys:

| Area | Code | Who controls the input |
| --- | --- | --- |
| PNG decoding | `src/png.rs` | anyone who sends a file |
| Stego extraction | `src/stego/{lsb,qim,dsss}.rs` | anyone who sends a file |
| FEC, AEAD, frame header | `src/rs.rs`, `src/frame.rs`, `src/crypto.rs` | anyone who sends a file (up to the tag check) |
| Codec | `src/codec.rs` | key holders only (runs after authentication) |
| WASM ABI | `src/wasm_api.rs` | the page's own JavaScript |
| WAV / EXIF parsing, reader HTML | `web/template.html` | anyone who sends a file; key holders for reader text |

## Method

- **Mutation tests** (`tests/hostile_input.rs`, fixed seeds, debug build so integer overflow traps):
  - PNG: 20,000 mutated files.
  - Frames: 300 mutated wire frames.
  - Codec: 20,000 random streams.
  - Stego extractors: 400 random carriers with hostile dimensions, lengths, channel counts and sample rates.
  - Result: no panics.
- **Reading** every size computation on the paths above, for both 64-bit and 32-bit `usize` (WASM is 32-bit).
- **Probes** on the built WASM module and the page's parsers, to confirm or refute each theory before changing code.

## Findings

| # | Finding | Evidence | Severity | Status |
| --- | --- | --- | --- | --- |
| 1 | A received JPEG with a malformed EXIF block was reported *unreadable*, although its payload was intact. Camera tags were parsed on every JPEG read, and a bad IFD offset threw `RangeError`. | Probe threw `RangeError: Offset is outside the bounds of the DataView`. The e2e run with a broken EXIF block in the received JPEG fails on the old code (`1 unreadable`) and passes on the fix. | Medium (availability) | Fixed: camera tags are read only from covers; malformed EXIF means no camera. A regression check is in `web/e2e.mjs`. |
| 2 | LSB/QIM length checks compute `width * height * 4` in `usize`, which wraps on wasm32. Inconsistent dimensions could then pass the check and panic on indexing (a bounds-checked trap, not memory corruption). | By arithmetic: w = 65,536, h = 16,385 wraps to 262,144. It cannot be reached from files: PNG is capped at 64 MP and canvas dimensions come from the browser. | Low | Fixed: the check is done in `u64`. |
| 3 | The i16 PCM entry points cast a `pad_alloc` byte buffer to `*const i16`. That relies on an allocator guarantee nobody wrote down. | 5,000 mixed alloc/free calls in the built module: 0 misaligned pointers (dlmalloc returns 8-byte alignment). It does not happen today. | Low (latent) | Fixed: misaligned pointers return the *invalid* status. |

## Missed by this audit, found by automated review (CodeRabbit)

Each of these was reproduced before it was fixed:

- **Plaintext residue.** After packing, the compressed stream remained in WASM memory. It can be decoded with the public dictionary alone. A memory search found it, and it is gone after zeroizing.
- **Open document survived Purge.** It was still referenced in the reader's state. Purge now drops the reference.
- **Worker pool race.** Concurrent scans spawned two pools: 8 workers on 4 cores. Workers that were still initialising when Purge ran were not terminated. Workers are now registered before their init starts.
- **Purged sessions kept running.** A Relay or scan that was still running when Purge happened could continue into the next session. Both now stop when their session is gone.
- **Search inside escaped entities.** Searching "amp" matched inside the escaped `&amp;` and corrupted the displayed text. Search now runs on rendered text nodes.
- **`no_std` build.** It failed to compile.
- **Lower-severity items:**
  - Decoding of selected files was unbounded.
  - Object URLs for output files were never revoked.
  - Short text spread over several covers produced empty parts.

DSSS clipping did not reproduce on random full-scale or hard-clipped audio (16 keys). It did reproduce on a constructed segment: full scale and anti-correlated with its PN vector. Clipping blocked the shift, `embed` returned Ok, and the bit read back flipped (projection −17880). `embed` now re-reads each written segment and refuses the carrier (`InvalidCarrier`) if the sign is wrong. The margin is not enforced, because rounding can swallow a small shift on near-silent segments while the sign stays correct. Both tests are kept.

## Checked, no defect found

- **Reader HTML.** All decrypted text is escaped before any tag is inserted. The only tags added afterwards are fixed (`strong`, `em`, `mark`, `a.cite`), and the citation pattern matches only letters, digits, spaces, `:` and `-`. This matters because the single-file CSP must allow `'unsafe-inline'` scripts.
- **AEAD.** Every frame uses a random 16-byte salt and a random 12-byte nonce under a per-frame Argon2id key, so nonce reuse is not possible. Salt and nonce are bound as associated data, and the chunk header is inside the ciphertext. A wrong key fails the tag before decompression.
- **Argon2id.** 32 MiB, t = 3, p = 1, above OWASP's minimum profiles.
- **Length prefixes.** A stego length prefix larger than the carrier's capacity returns `NotFound` before any allocation. Decompression is capped at a fixed output size.
- **Parity chunks.** Their lengths are read only after authentication. If the part count does not match the series, an error is thrown.
- **WAV parser (JS).** Truncated or hostile chunks throw, and the scan counts the file as unreadable. Sizes are clamped to the buffer.

## Accepted risks (design, not defects)

- **Fixed stego salt.** A per-file salt would need a detectable marker. One Argon2 run per passphrase guess therefore tests every seized file at once. The defence is key strength: since Phase 1 the app and CLI accept only keys of 5+ distinct words from a 7,773-word list (about 64 bits when generated).
- **Steganalysis.** Statistical detectability was not measured against modern detectors (for example SRNet or a rich-model ensemble). Embedding rates follow the spec's ceilings, not a measured detection rate.
- **JS strings.** Immutable string copies of decrypted text remain until garbage collection.
