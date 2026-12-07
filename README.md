# Manna

**Offline, deniable distribution of Scripture and study notes, hidden inside ordinary photos and voice memos.**

Manna compresses biblical text with a domain-specific codec, encrypts it, protects it with Reed–Solomon error correction, and embeds it in everyday media files. The recipient opens a single `.html` file in any browser. It looks like a plain note-taking app until a key is entered. Nothing is installed, nothing goes over the network, and decrypted text exists only in memory.

<p align="center">
  <img src="docs/screenshots/1-decoy.png" width="32%" alt="Decoy scratchpad view">
  <img src="docs/screenshots/5-library.png" width="32%" alt="Library with a reassembled series">
  <img src="docs/screenshots/6-reader.png" width="32%" alt="Reader with a cross-reference popover">
</p>

> The engineering specification is in [`SPEC.md`](SPEC.md) (product name *Biblite*). This repository implements all three of its milestones.

---

## Contents

- [How it works](#how-it-works)
- [Measured results](#measured-results)
- [Quick start](#quick-start)
- [Using the web app](#using-the-web-app)
- [Command-line tool](#command-line-tool)
- [Carrier engines](#carrier-engines)
- [Wire format](#wire-format)
- [Security model](#security-model)
- [Known limitations](#known-limitations)
- [Repository layout](#repository-layout)
- [License](#license)

---

## How it works

```text
 Markdown text
      │  domain tokenizer: 66 books, citation macros, theological phrases, 4,096 BPE merges
      ▼
 Canonical Huffman bitstream ............ ~84% smaller than UTF-8
      │  Argon2id(passphrase, salt) → ChaCha20-Poly1305, encrypted chunk header
      ▼
 Authenticated frame + RS(255,223) or RS(255,191) parity
      │  keyed traversal: HMAC-SHA256(Argon2id key, mode ‖ dimensions) → ChaCha20 PRNG
      ▼
 PNG (Sobel-adaptive LSB)  ·  JPEG (QIM on DCT)  ·  WAV (spread spectrum)
      │  Bluetooth, AirDrop, USB, messaging apps
      ▼
 dist/manna.html → Web Workers extract, authenticate and reassemble → in-memory reader
```

Every layer is written in Rust (`manna-core`) and compiled to a 192 KB WebAssembly module. The module is inlined into the web app, so the native tests and the browser run the same code.

## Measured results

Numbers come from the test suites in this repository (`cargo test --release`, `node web/e2e.mjs`) checked against the targets in `SPEC.md` §8.

| Criterion | Spec target | Measured |
| --- | --- | --- |
| Bundle size | < 350 KB, zero external requests | **287.7 KB**, CSP `connect-src 'none'`, 0 requests in the e2e run |
| Compression, 10 KB commentary | < 2.4 KB (> 75%) | **1,675 B (83.9%)** |
| PNG round trip | 100% bit-exact, PSNR > 52 dB | **bit-exact, 69.6 dB** (1280×720, 2 KB payload) |
| WAV round trip | 100% bit-exact, PSNR > 52 dB | **bit-exact, 52.8 dB** (30 s voice memo, 510 B payload) |
| JPEG re-encoded at Q75 | 100% recovery | **0 byte errors** after Q95 → Q75 (Rust); full recovery after Chromium Q75 re-compression (e2e) |
| Wrong passphrase | Poly1305 fails in < 5 ms, no output | **0.25 ms**, no partial plaintext |
| Memory hygiene | No plaintext in storage after purge | localStorage, sessionStorage, IndexedDB and Cache all empty (e2e) |

Compression across payload sizes (`manna-cli bench`):

| Input | Raw | Compressed | Reduction | Encrypted wire frame |
| --- | ---: | ---: | ---: | ---: |
| Snippet | 100 B | 33 B | 67.0% | 121 B |
| Paragraph | 1 KB | 177 B | 82.7% | 297 B |
| Study | 4 KB | 666 B | 83.7% | 850 B |
| Romans 8 commentary | 10.1 KB | 1,675 B | 83.9% | 1,987 B |

## Quick start

**Requirements:** a Rust stable toolchain with the `wasm32-unknown-unknown` target, and Node.js 18 or later. The end-to-end test also needs Playwright with Chromium.

```bash
rustup target add wasm32-unknown-unknown
```

Build the single-file web app (writes `dist/manna.html`):

```bash
node web/build.mjs
```

Run the Rust test suites (codec, crypto, FEC, steganography):

```bash
cargo test --release --workspace
```

Run the browser acceptance test against the built bundle:

```bash
node web/e2e.mjs
```

`dist/manna.html` is self-contained. Copy it to a phone, a USB stick or a microSD card and open it from there.

## Using the web app

1. **Decoy.** The page opens as *Scratchpad*, a working offline Markdown notepad.
2. **Unlock.** Open **⚙ Settings**, type the shared passphrase into **Sync key** and press **Connect**. The app never stores or checks the key, so any key "connects": the wrong one just finds nothing.
3. **Library.** Choose or drop carrier files. A pool of Web Workers extracts and authenticates each one in parallel. Chunks are grouped by series and progress is shown, e.g. *100% Ready (3/3 carriers)* or *67% (missing chunk 3 of 3)*. A series opens only once it is complete.
4. **Reader.** Serif typography, adjustable font size, light, sepia and dark themes, and in-memory search. Tap a citation such as *Rom 8:28* to see every loaded passage that cites it.
5. **Relay.** Write or paste Markdown, choose one or more cover files and press **Create carriers**. The text is split across the covers. The embedding mode follows the cover type, and each output is decoded again before it is offered for download. If a cover is too small, you are told how many bytes it can hold.
6. **Purge.** The **Purge** button, pressing **Esc** twice, or leaving the page zeroes the key and decoded buffers, ends the workers, clears the DOM and returns to the decoy.

## Command-line tool

`manna-cli` packs and unpacks raw frames and benchmarks the codec. It does not embed into media; use the web app for that.

```bash
cargo run --release -p manna-cli -- pack --in study.md --out study.mn --pass "shared passphrase"
```

```bash
cargo run --release -p manna-cli -- unpack --in study.mn --out study.md --pass "shared passphrase"
```

```bash
cargo run --release -p manna-cli -- bench
```

```bash
cargo run --release -p manna-cli -- train-dict --out dict_v1.bin
```

`pack` and `unpack` also accept `--dict`, `--series`, `--chunk`, `--total`, `--overhead <14..30>` (Reed–Solomon overhead in percent) and `--fast-kdf` (a test-only Argon2 profile).

## Carrier engines

All three engines live in `crates/manna-core/src/stego/`. Each carries a length prefix whitened by the keyed stream, followed by the encrypted frame. Embedding positions come from a ChaCha20 stream seeded with `HMAC-SHA256(stego_key, mode ‖ dimensions)`.

| Mode | Cover | Technique | Survives | Capacity |
| --- | --- | --- | --- | --- |
| **A — LSB** | PNG, WebP, BMP | 2 LSBs of R, G and B in pixels whose Sobel gradient is ≥ 64. The gradient is computed with those LSBs masked off, so sender and receiver select the same pixels. Capped at 0.15 bits per image pixel. Smooth areas such as sky are never touched. | Lossless transfer | ~17 KB per 1280×720 photo |
| **B — QIM** | JPEG | Dithered quantisation index modulation (Δ = 40) on luma DCT coefficients at zig-zag positions 6–20. Each bit goes into 5 keyed (block, coefficient) slots (15 for the length prefix) and is soft-decoded. Paired with RS(255,191) frames. Changes R, G and B equally, so colour is untouched. | Re-compression at Q75 | 0.25 bits per 8×8 block, ~940 B per 2 MP photo |
| **C — DSSS** | 16-bit PCM WAV | Informed spread spectrum: each 256-sample segment of channel 0 carries one bit on a keyed pseudo-noise vector band-limited to 3.5–7.5 kHz. The host's projection onto that vector is replaced by ±strength, where strength scales with segment energy and is floored below 1 LSB, so silence stays within ±1 LSB. | Lossless transfer | ~640 B per 30 s at 44.1 kHz |

## Wire format

Each frame follows `SPEC.md` §4.2. No byte of a frame is a plaintext magic number.

| Offset | Field | Size | Notes |
| --- | --- | --- | --- |
| `0x00` | `SALT` | 16 B | Random; Argon2id salt (32 MiB, 3 passes) |
| `0x10` | `NONCE` | 12 B | Random; ChaCha20-Poly1305 nonce |
| `0x1C` | `ENC_HEADER` | 12 B | Encrypted: series ID, chunk index, total chunks, payload length, flags |
| `0x28` | `CIPHERTEXT` | N B | Compressed text (Canonical Huffman over domain tokens) |
| `0x28+N` | `TAG` | 16 B | Poly1305 tag over header and ciphertext; salt and nonce are bound as associated data |
| `0x38+N` | `RS_PARITY` | P B | Interleaved systematic Reed–Solomon, 14–30% overhead |

## Security model

- **Key derivation.** Argon2id with 32 MiB of memory and 3 passes. The steganographic traversal key is also derived with Argon2id, using a fixed domain salt, and only then fed into HMAC-SHA256. A passphrase guess therefore costs a full Argon2 run whether it is tested against carrier positions or against frames.
- **Authenticated encryption.** ChaCha20-Poly1305. A wrong key or a tampered frame fails the tag check before anything is decompressed.
- **Indistinguishability.** Embedded bits are ciphertext, and positions and length are whitened by the keyed stream. Embedding density stays below the spec's statistical ceilings.
- **No network.** The Content Security Policy forbids every outbound connection (`connect-src 'none'`, `default-src 'none'`). The only scripts are inline scripts and the WASM module embedded in the page.
- **Volatile state.** Keys and decoded text live in JavaScript and WASM memory only. The app never writes to localStorage, IndexedDB or any cache.

## Known limitations

These are deliberate scope limits or current gaps, listed so you can judge the tool's fit.

- **No Service Worker.** Browsers refuse to register service workers from `file://` pages and `blob:` URLs. The bundle already works fully offline when opened as a file.
- **Canvas fingerprinting defences** (Brave, Safari private browsing, Firefox `resistFingerprinting`) add noise to canvas readback, and that noise breaks PNG LSB extraction. The Relay self-check rejects covers this would affect on the sender's side; recipients using such browsers should prefer JPEG carriers.
- **Audio** supports 16-bit PCM WAV only. MP3 and M4A, and recovery from speaker-to-microphone playback, are not implemented or tested.
- **Image carriers** must not be resized or cropped. Transparency is flattened to opaque.
- **EXIF.** Outputs carry no metadata, because the canvas strips it. The spec's synthetic camera EXIF is not implemented.
- **JavaScript strings** cannot be overwritten. Purge zeroes every byte buffer and drops all references, but immutable string copies stay in memory until the garbage collector reclaims them.
- **Not audited.** The cryptography uses the RustCrypto `argon2`, `chacha20poly1305`, `hmac` and `sha2` crates, but the system as a whole has not had an independent security review.

## Repository layout

```text
crates/
  manna-core/              Rust library (rlib + cdylib for wasm32)
    src/tokenizer.rs dict.rs corpus.rs     domain tokenizer + static dictionary trainer
    src/huffman.rs bitstream.rs codec.rs   Canonical Huffman entropy coder
    src/crypto.rs frame.rs                 Argon2id, ChaCha20-Poly1305, wire frame
    src/gf256.rs rs.rs                     Reed–Solomon over GF(2^8), interleaved
    src/stego/{lsb,qim,dsss}.rs            carrier engines
    src/wasm_api.rs                        C/WASM ABI used by the web app
    tests/codec_suite.rs                   Milestone 1 acceptance tests
    tests/stego_suite.rs                   Milestone 2 acceptance tests
  manna-cli/               native pack / unpack / bench / train-dict tool
web/
  template.html            app source (decoy, library, reader, relay, workers)
  build.mjs                zero-dependency bundler → dist/manna.html
  e2e.mjs                  Playwright acceptance test (Milestone 3)
docs/screenshots/          images used in this README
SPEC.md                    product and engineering specification
```

## License

Dual-licensed under **MIT OR Apache-2.0**, as declared in `Cargo.toml`.
