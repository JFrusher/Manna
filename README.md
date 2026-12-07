# Manna

**Offline, deniable distribution of Scripture and study notes, hidden inside ordinary photos and voice memos.**

Manna compresses biblical text with a domain-specific codec, encrypts it, protects it with Reed–Solomon error correction, and embeds it in everyday media files. The recipient opens a single `.html` file in any browser. It looks like a plain note-taking app until a key is entered. Nothing is installed, nothing goes over the network, and decrypted text exists only in memory.

<p align="center">
  <img src="docs/screenshots/1-decoy.png" width="32%" alt="Decoy scratchpad view">
  <img src="docs/screenshots/5-library.png" width="32%" alt="Library with a reassembled series">
  <img src="docs/screenshots/6-reader.png" width="32%" alt="Reader with a cross-reference popover">
</p>

> The engineering specification is in [`SPEC.md`](SPEC.md), written under the working title *Biblite*; the product is Manna. This repository implements all three of its milestones.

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
- [Continuous integration](#continuous-integration)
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
 PNG (Sobel-adaptive LSB)  ·  JPEG (QIM on DCT)  ·  voice memo (spread spectrum)
      │  Bluetooth, AirDrop, USB, messaging apps
      ▼
 dist/manna.html → Web Workers extract, authenticate and reassemble → in-memory reader
```

Every layer is written in Rust (`manna-core`) and compiled to a 237 KB WebAssembly module (90 KB gzipped). The module is inlined into the web app, so the native tests and the browser run the same code, including PNG decoding.

## Measured results

Numbers come from the test suites in this repository (`cargo test --release`, `node web/e2e.mjs`) checked against the targets in `SPEC.md` §8. Real-media rows use public-domain NASA photographs and a LibriVox recording (`crates/manna-core/tests/fixtures/SOURCES.md`).

| Criterion | Spec target | Measured |
| --- | --- | --- |
| Bundle size | < 350 KB, zero external requests | **157 KB**, CSP `connect-src 'none'`, 0 requests in the e2e run |
| Compression, 10 KB commentary | < 2.4 KB (> 75%) | **1,675 B (83.9%)** |
| PNG round trip | 100% bit-exact, PSNR > 52 dB | **bit-exact, 74.1 dB** (real 2016×1344 photo, 2 KB payload) |
| WAV round trip | 100% bit-exact, PSNR > 52 dB | **bit-exact, 58.0 dB** (real speech, 30 s) |
| JPEG re-encoded at Q75 | 100% recovery | **0 byte errors** on real photos after Q95 → Q75 and Q95 → Q70; full recovery after Chromium Q75 re-compression (e2e) |
| Voice memo transcoded | not in spec | **MP3 128k: 0 byte errors; AAC 96k: 6 byte errors, corrected by RS** (30 s speech at 48 kHz, 606 B payload) |
| Lost carrier | not in spec | Any one carrier of a series rebuilt **byte-exact** from a parity carrier (e2e) |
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
5. **Relay.** Write or paste Markdown, choose one or more cover files and press **Create carriers**. The text is shared out across the covers in proportion to what each can safely hold. The embedding mode follows the cover type, and each output is decoded again before it is offered for download. If a cover is too small, you are told how many bytes it can hold.
   - **Parity file.** Tick *Use the last cover as a parity file* and the last cover carries the XOR of the other parts' compressed streams. If any one file goes missing, the receiver rebuilds it, and the library shows *chunk N rebuilt from parity*.
   - **Covers.** Photos (PNG or JPEG) and voice memos (WAV, MP3, M4A) work. Voice memos are decoded and re-written as 48 kHz WAV.
   - **JPEG metadata.** Output JPEGs get a minimal, neutral EXIF block: the cover's own camera make and model, orientation, resolution, colour space and pixel size. Software, dates, GPS and every other tag from the cover are dropped.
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
| **C — DSSS** | Voice memo (WAV, MP3, M4A as cover) → 16-bit WAV | Informed spread spectrum: each 256-sample segment of channel 0 carries one bit on a keyed pseudo-noise vector band-limited to 3.5–7.5 kHz. The host's projection onto that vector is replaced by ±strength. Strength is 3% of segment energy (−30 dB), floored so that silence stays within ±1 LSB. Segments run in order from the start of the file and the length prefix is repeated 5×, so padding added by codecs does no harm. | Lossless transfer, MP3 128k, AAC 96k (not Opus) | ~680 B per 30 s at 48 kHz |

## Wire format

Each frame follows `SPEC.md` §4.2. No byte of a frame is a plaintext magic number.

| Offset | Field | Size | Notes |
| --- | --- | --- | --- |
| `0x00` | `SALT` | 16 B | Random; Argon2id salt (32 MiB, 3 passes) |
| `0x10` | `NONCE` | 12 B | Random; ChaCha20-Poly1305 nonce |
| `0x1C` | `ENC_HEADER` | 12 B | Encrypted: series ID, chunk index, total chunks, payload length, flags. A parity chunk has index = total and flag `FLAG_RAW` |
| `0x28` | `CIPHERTEXT` | N B | Compressed text (Canonical Huffman over domain tokens), or raw parity bytes when `FLAG_RAW` is set |
| `0x28+N` | `TAG` | 16 B | Poly1305 tag over header and ciphertext; salt and nonce are bound as associated data |
| `0x38+N` | `RS_PARITY` | P B | Interleaved systematic Reed–Solomon, 14–30% overhead |

## Security model

- **Key derivation.** Argon2id with 32 MiB of memory and 3 passes. The steganographic traversal key is also derived with Argon2id, using a fixed domain salt, and only then fed into HMAC-SHA256. A passphrase guess therefore costs a full Argon2 run whether it is tested against carrier positions or against frames.
- **Authenticated encryption.** ChaCha20-Poly1305. A wrong key or a tampered frame fails the tag check before anything is decompressed.
- **Indistinguishability.** Embedded bits are ciphertext, and positions and length are whitened by the keyed stream. Embedding density stays below the spec's statistical ceilings.
- **No network.** The Content Security Policy forbids every outbound connection (`connect-src 'none'`, `default-src 'none'`). The only scripts are inline scripts and the WASM module embedded in the page.
- **Volatile state.** Keys and decoded text live in JavaScript and WASM memory only. The app never writes to localStorage, IndexedDB or any cache.
- **Passphrase strength is the security.** The stego traversal salt is fixed (a per-file salt would need a detectable marker). An attacker can therefore test each passphrase guess against every seized file for the cost of one Argon2 run. Use a long passphrase.
- **Self-audit.** [`docs/security-self-audit.md`](docs/security-self-audit.md) records what was checked and fixed. It is not an independent review.
- **Steganalysis.** [`docs/steganalysis.md`](docs/steganalysis.md) runs Sample Pair Analysis against PNG carriers. A typical message does not register. A carrier filled to the 0.15 bpp ceiling is visible to an attacker who targets the edge pixels, so long texts should be split across more covers.

## Known limitations

These are deliberate scope limits or current gaps, listed so you can judge the tool's fit.

- **No Service Worker.** Browsers refuse to register service workers from `file://` pages and `blob:` URLs. The bundle already works fully offline when opened as a file.
- **Canvas fingerprinting defences** (Brave, Safari private browsing, Firefox `resistFingerprinting`) add noise to canvas readback. PNG carriers are now decoded in WASM and never touch the canvas. JPEG still goes through the canvas, and QIM tolerates that noise (the e2e test injects ±1 noise into every read).
- **Opus voice notes** (WhatsApp, Signal and Telegram voice messages at ~32 kbit/s) remove the 3.5–7.5 kHz band. Measured: the payload does not survive. Send voice memos as files, or use MP3/AAC.
- **Speaker-to-microphone playback** is not supported.
- **Image carriers** must not be resized or cropped. Messaging apps that downscale photos (most do by default unless sent "as file" or in HD) destroy the QIM grid. Transparency is flattened to opaque.
- **Real devices not tested.** The browser tests run Chromium on Linux, including iPhone-sized viewport emulation. Behaviour on iOS Safari, Android Chrome and inside real messaging apps has not been verified on hardware.
- **JavaScript strings** cannot be overwritten. Purge zeroes every byte buffer and drops all references, but immutable string copies stay in memory until the garbage collector reclaims them.
- **Not independently audited.** The cryptography uses the RustCrypto `argon2`, `chacha20poly1305`, `hmac` and `sha2` crates. The system as a whole has had only a self-audit, not an independent security review.

## Continuous integration

`.github/workflows/ci.yml` runs on every push and pull request. It runs all Rust suites, builds the bundle (enforcing the 350 KB budget and the no-external-URL check), and runs the Playwright e2e test. It installs ffmpeg so the MP3 and AAC survival tests run.

## Repository layout

```text
crates/
  manna-core/              Rust library (rlib + cdylib for wasm32)
    src/tokenizer.rs dict.rs corpus.rs     domain tokenizer + static dictionary trainer
    src/huffman.rs bitstream.rs codec.rs   Canonical Huffman entropy coder
    src/crypto.rs frame.rs                 Argon2id, ChaCha20-Poly1305, wire frame
    src/gf256.rs rs.rs                     Reed–Solomon over GF(2^8), interleaved
    src/stego/{lsb,qim,dsss}.rs            carrier engines
    src/png.rs                             PNG decode/encode (bypasses canvas noise)
    src/wasm_api.rs                        C/WASM ABI used by the web app
    tests/codec_suite.rs                   Milestone 1 acceptance tests
    tests/stego_suite.rs                   Milestone 2 acceptance tests
    tests/real_media.rs lossy_audio.rs     real photos and speech; MP3/AAC transcoding
    tests/png_codec.rs hostile_input.rs    PNG cross-check; mutation tests on untrusted input
    tests/fixtures/                        public-domain media (see SOURCES.md)
  manna-cli/               native pack / unpack / bench / train-dict tool
web/
  template.html            app source (decoy, library, reader, relay, workers)
  build.mjs                zero-dependency bundler → dist/manna.html
  e2e.mjs                  Playwright acceptance test (Milestone 3, parity, EXIF, phone viewport)
docs/screenshots/          images used in this README
SPEC.md                    product and engineering specification
```

## License

Dual-licensed under **MIT OR Apache-2.0**, as declared in `Cargo.toml`.
