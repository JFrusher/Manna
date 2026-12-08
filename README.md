<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg">
    <img src="docs/assets/banner-light.svg" width="100%" alt="Manna: Scripture, hidden in plain sight. Offline, encrypted, deniable, one HTML file.">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/JFrusher/Manna/actions/workflows/ci.yml"><img src="https://github.com/JFrusher/Manna/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <img src="https://img.shields.io/badge/app-one%20193%20KB%20HTML%20file-b07a1e?style=flat-square" alt="One 193 KB HTML file">
  <img src="https://img.shields.io/badge/network%20requests-0-b07a1e?style=flat-square" alt="Zero network requests">
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-7d6b55?style=flat-square" alt="License: MIT OR Apache-2.0"></a>
</p>

Manna hides Scripture and study notes inside ordinary photos and voice memos, and reads them back in a single HTML file that looks like a notes app.

It is built for believers in places where a Bible is banned, confiscated or watched for. In those places a Bible app on a phone, or a PDF in a chat, can be evidence. A holiday photo is not. Manna puts the text inside the photo, encrypted, where nobody looking through the phone will see it.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/phones-dark.png">
    <img src="docs/assets/phones-light.png" width="100%" alt="Three phone screens: a plain notes app, the Manna library showing Psalm 23 ready, and the reader showing Psalm 23.">
  </picture>
</p>

---

## Contents

- [What it does](#what-it-does)
- [See it work](#see-it-work)
- [How it works](#how-it-works)
- [The same photo, before and after](#the-same-photo-before-and-after)
- [Three ways to hide](#three-ways-to-hide)
- [Who it is for](#who-it-is-for)
- [Measured results](#measured-results)
- [Quick start](#quick-start)
- [Using the web app](#using-the-web-app)
- [Command-line tool](#command-line-tool)
- [Carrier engines](#carrier-engines)
- [Wire format](#wire-format)
- [Security model](#security-model)
- [Known limitations](#known-limitations)
- [Continuous integration](#continuous-integration)
- [Regenerating the graphics](#regenerating-the-graphics)
- [Repository layout](#repository-layout)
- [License](#license)

---

## What it does

| | |
| --- | --- |
| **Hides text in everyday files** | PNG and JPEG photos, and WAV, MP3 or M4A voice memos. The file still opens and looks or sounds the same. |
| **Looks like something else** | The app opens as *Scratchpad*, a working Markdown notepad. The library appears only after a key is typed into **Settings → Sync key**. |
| **Encrypts everything** | Argon2id turns the sync key into an encryption key; ChaCha20-Poly1305 encrypts and authenticates. Without the key, the hidden bits read as noise. |
| **Survives the trip** | JPEG carriers survive re-compression at quality 75. Voice memos survive MP3 128k and AAC 96k. Reed–Solomon codes repair damaged bytes. |
| **Splits long texts** | A study can be spread over several photos, with an optional parity file that rebuilds any one that goes missing. |
| **Fits on anything** | The whole app is one 193 KB HTML file. Copy it to a phone, USB stick or SD card. It needs no install, account or connection, and its Content Security Policy blocks every network request. |
| **Keeps text in memory only** | Decrypted text is never written to storage. **Purge**, or pressing **Esc** twice, clears it and returns to the notepad. |

## See it work

<table>
<tr>
<td width="380"><img src="docs/assets/demo.gif" width="360" alt="Screen recording on a phone: the notes app, typing the sync key, two photos opening as Psalm 23, searching for 'shepherd', then purging back to the notes app."></td>
<td>

Recorded from the real app on an iPhone-sized screen:

1. The page opens as a shopping-list notepad.
2. The sync key goes into **Settings**.
3. Two NASA photos are opened. Each holds half of Psalm 23, and the library joins them.
4. The reader opens the psalm, and a search for *shepherd* highlights it.
5. Pressing **Esc** twice wipes the session and the notepad is back.

The two photos were made a moment earlier in the app's **Relay** tab, from the same NASA pictures the tests use.

</td>
</tr>
</table>

## How it works

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/how-it-works-dark.svg">
    <img src="docs/assets/how-it-works-light.svg" width="100%" alt="Diagram. Sender: write (733 bytes), compress (359 bytes), encrypt (479 bytes), hide in 638 pixels. The photo travels by AirDrop, Bluetooth, USB or messaging app. Recipient: unlock, find, verify, read.">
  </picture>
</p>

The sender writes or pastes Markdown in the **Relay** tab and picks one or more cover files. Manna compresses the text with a codec trained on biblical vocabulary, encrypts it, adds error-correcting bytes, and writes the result into positions picked by a stream keyed from the passphrase. Every output file is decoded again before it is offered for download.

The recipient opens the app, enters the same passphrase, and opens the files. The same key gives the same positions, so the app knows where to look. A wrong key gives different positions, so the app finds nothing in the file and shows nothing.

Every layer is Rust (`manna-core`), compiled to a 260 KB WebAssembly module (113 KB gzipped) and inlined into the page. The native tests and the browser run the same code.

## The same photo, before and after

<p align="center">
  <img src="docs/assets/inside-the-photo.gif" width="800" alt="Animation. The sunrise photo; the pixels the engine may use glow gold along the grass; the 638 modified pixels appear; the view zooms 141 times into one pixel, whose red, green and blue bytes change only in their two lowest bits; the collected bits are ciphertext that decrypts to 'The LORD is my shepherd; I shall not want.'">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hidden-dark.png">
    <img src="docs/assets/hidden-light.png" width="100%" alt="A sunrise photo shown three times: the original, the copy holding Psalm 23, which looks identical, and a map of the 638 changed pixels, all on edges in the grass and waterline. Below, a zoomed block of pixels before and after, with RGB values.">
  </picture>
</p>

Both images were produced by the PNG engine itself (`crates/manna-core/examples/readme_assets.rs`). Each pixel it writes takes 6 bits, the two lowest of red, green and blue. Psalm 23 needs 3,864 bits (a 32-bit length, then the 479-byte frame), so it uses 644 pixels. Six of them already held the right bits, which leaves 638 changed out of the photo's 2.7 million. No colour value moved by more than 3. The engine writes only where the picture already has strong edges, here the grass and the waterline. The sky is never touched, because changes in flat areas are the easiest to spot.

## Three ways to hide

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/engines-dark.svg">
    <img src="docs/assets/engines-light.svg" width="100%" alt="Three panels: PNG photos use the two lowest bits on edge pixels; JPEG photos snap mid-frequency DCT coefficients to a grid; voice memos add a keyed noise pattern in the 3.5 to 7.5 kHz band.">
  </picture>
</p>

The engine follows the cover file. Lossless PNGs carry the most text. JPEGs carry less, but survive being re-compressed by a messaging app. Voice memos survive MP3 and AAC encoding. The [carrier engines](#carrier-engines) section has the parameters and capacities.

## Who it is for

- A pastor or teacher sending study notes to a house group, a few photos at a time, over whatever channel is safest that week.
- A traveller crossing a border with a phone that may be searched, carrying a gallery of ordinary pictures.
- A family sending psalms to a relative in a country where a parcel with a Bible would be opened.
- A believer keeping their own reading on a shared or inspected phone, behind a notepad nobody would look at twice.

Manna helps when files can travel but their contents are inspected. It cannot protect a passphrase that is given up under pressure, and it has not been independently audited. Read the [security model](#security-model) and [known limitations](#known-limitations) before relying on it.

## Measured results

Numbers come from the test suites in this repository (`cargo test --release`, `node web/e2e.mjs`) checked against the targets in `SPEC.md` §8. Real-media rows use public-domain NASA photographs and a LibriVox recording (`crates/manna-core/tests/fixtures/SOURCES.md`).

| Criterion | Spec target | Measured |
| --- | --- | --- |
| Bundle size | < 350 KB, zero external requests | **193 KB**, CSP `connect-src 'none'`, 0 requests in the e2e run |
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

Build the single-file web app (writes `dist/scratchpad.html`):

```bash
node web/build.mjs
```

To give the file another name, pass it: `node web/build.mjs notes.html`. The build fails if the file name, the page, or the WASM inside it (decoded from base64 and gzip, as a forensic tool would) contains a word such as *manna*, *bible*, *psalm* or *jesus*.

Run the Rust test suites (codec, crypto, FEC, steganography):

```bash
cargo test --release --workspace
```

Run the browser acceptance test against the built bundle:

```bash
node web/e2e.mjs
```

`dist/scratchpad.html` is self-contained. Copy it to a phone, a USB stick or a microSD card and open it from there.

## Using the web app

1. **Decoy.** The page opens as *Scratchpad*, a working offline Markdown notepad.
2. **Unlock.** Open **⚙ Settings**, type the shared key into **Sync key** and press **Connect**. To make a key, press **New key** and give it to the other person face to face. A key is 5 or more different words from the built-in list (the [EFF large wordlist](https://www.eff.org/dice)); case and extra spaces don't matter. The app refuses anything else, so a key like `password` or `grace and peace` can't be used. It never stores the key or checks whether it is the right one, so any valid key "connects": the wrong one just finds nothing.
3. **Library.** Choose or drop carrier files. A pool of Web Workers extracts and authenticates each one in parallel. Chunks are grouped by series and progress is shown, e.g. *100% Ready (3/3 carriers)* or *67% (missing chunk 3 of 3)*. A series opens only once it is complete.
4. **Reader.** Serif typography, adjustable font size, light, sepia and dark themes, and in-memory search. Tap a citation such as *Rom 8:28* to see every loaded passage that cites it.
5. **Relay.** Write or paste Markdown, choose one or more cover files and press **Create carriers**. The text is shared out across the covers in proportion to what each can safely hold. The embedding mode follows the cover type, and each output is decoded again before it is offered for download. If a cover is too small, you are told how many bytes it can hold.
   - **Parity file.** Tick *Use the last cover as a parity file* and the last cover carries the XOR of the other parts' compressed streams. If any one file goes missing, the receiver rebuilds it, and the library shows *chunk N rebuilt from parity*.
   - **Covers.** Photos (PNG, JPEG, WebP, BMP) and voice memos (WAV, MP3, M4A) work. A PNG cover gives a PNG; every other photo gives a JPEG. Voice memos are decoded and re-written as 48 kHz WAV.
   - **JPEG metadata.** An output JPEG keeps the cover's own EXIF (camera, dates, exposure settings), so it looks like the photo it came from. GPS, serial numbers, owner and artist names, maker notes, embedded XMP/IPTC/ICC and the thumbnail are removed. Orientation is set to 1 because the pixels are already rotated, and the pixel size is set to the output's. A cover without EXIF gives a JPEG without EXIF. Two traces remain: the quantisation tables are the browser's (quality 95), not the camera's, and the colour profile is dropped.
6. **Purge.** The **Purge** button, pressing **Esc** twice, or leaving the page zeroes the key and decoded buffers, ends the workers, clears the DOM and returns to the decoy.

## Command-line tool

`manna-cli` packs and unpacks raw frames and benchmarks the codec. It does not embed into media; use the web app for that.

```bash
cargo run --release -p manna-cli -- new-key
```

```bash
cargo run --release -p manna-cli -- pack --in study.md --out study.mn --pass "quiet harbor olive valley lantern"
```

```bash
cargo run --release -p manna-cli -- unpack --in study.mn --out study.md --pass "quiet harbor olive valley lantern"
```

`pack` takes the same keys as the app: 5 or more different lowercase words from the list, separated by single spaces.

```bash
cargo run --release -p manna-cli -- bench
```

```bash
cargo run --release -p manna-cli -- train-dict --out dict_v1.bin
```

The app ships a pre-trained dictionary, compressed and encrypted, in `crates/manna-core/src/default_dict.bin`. After changing the training text or the tokenizer, regenerate it (a test fails until you do):

```bash
cargo run --release -p manna-cli -- train-dict --sealed --out crates/manna-core/src/default_dict.bin
```

`pack` and `unpack` also accept `--dict`, `--series`, `--chunk`, `--total`, `--overhead <14..30>` (Reed–Solomon overhead in percent) and `--fast-kdf` (a test-only Argon2 profile).

## Carrier engines

All three engines live in `crates/manna-core/src/stego/`. Each carries a length prefix whitened by the keyed stream, followed by the encrypted frame. Embedding positions come from a ChaCha20 stream seeded with `HMAC-SHA256(stego_key, mode ‖ dimensions)`.

| Mode | Cover | Technique | Survives | Capacity |
| --- | --- | --- | --- | --- |
| **A — LSB matching** | PNG | 2 low bits of R and G in pixels whose blue-channel Sobel gradient is ≥ 64. Each value moves by the smallest ±1 or ±2 step that gives the wanted bits (matching, not replacement, so SPA's pairs-of-values signature is absent). Blue is never changed, so sender and receiver select the same pixels. Capped at 0.15 bits per image pixel. Smooth areas such as sky are never touched. | Lossless transfer | ~17 KB per 1280×720 photo |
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
- **Nothing in the app names it.** The app file holds no Bible text, no project name and no path from the build machine. The compression dictionary, trained on Scripture, ships compressed and encrypted under a key that is also in the file. That defeats keyword scans and string searches, not someone who reverse-engineers the app. The build enforces this with a scan.
- **Key strength is the security.** The stego traversal salt is fixed (a per-file salt would need a detectable marker). An attacker can therefore test each key guess against every seized file for the cost of one Argon2 run. So the app only accepts keys of 5 or more different words from a 7,773-word list. A key made with **New key** (or `manna-cli new-key`) picks each word uniformly with the browser's or OS's secure random generator, giving about 64 bits: at a million Argon2 guesses a second, searching half the space takes over 250,000 years. A key whose words you pick yourself passes the same check but is much weaker, because people choose predictable words. Use **New key**.
- **Self-audit.** [`docs/security-self-audit.md`](docs/security-self-audit.md) records what was checked and fixed. It is not an independent review.
- **Steganalysis.** [`docs/steganalysis.md`](docs/steganalysis.md) tests the engines against SPA and against trained machine-learning detectors on 71 photos. **PNG:** a typical message is not detected (P_E 0.49, chance is 0.50). Against full carriers the detector reaches about two-thirds balanced accuracy (P_E 0.33), so split long texts across more covers. **JPEG: carriers are detected** (P_E 0.007). The coarse quantisation that lets a message survive re-compression is exactly what the detector sees. The app therefore tells senders to use a PNG cover sent as a file whenever they can, and to keep JPEG for when a messaging app is the only way to send. It marks every JPEG output with that warning.

## Known limitations

These are deliberate scope limits or current gaps, listed so you can judge the tool's fit.

- **No Service Worker.** Browsers refuse to register service workers from `file://` pages and `blob:` URLs. The bundle already works fully offline when opened as a file.
- **Canvas fingerprinting defences** (Brave, Safari private browsing, Firefox `resistFingerprinting`) add noise to canvas readback. PNG carriers are now decoded in WASM and never touch the canvas. JPEG still goes through the canvas, and QIM tolerates that noise (the e2e test injects ±1 noise into every read).
- **Audio outputs are WAV.** Browsers cannot write MP3 offline, and AAC/M4A writing is missing from some browsers, so voice memos come out as 16-bit WAV (about 2.9 MB for 30 s). Phones rarely record WAV, so the file itself can draw attention. Send it as a file. The receiver can still read it after MP3 128k or AAC 96k conversion.
- **Opus voice notes** (WhatsApp, Signal and Telegram voice messages at ~32 kbit/s) remove the 3.5–7.5 kHz band. Measured: the payload does not survive. Send voice memos as files, or use MP3/AAC.
- **Speaker-to-microphone playback** is not supported.
- **Image carriers** must not be resized or cropped. Messaging apps that downscale photos (most do by default unless sent "as file" or in HD) destroy the QIM grid. Transparency is flattened to opaque.
- **Real devices not tested.** The browser tests run Chromium on Linux, including iPhone-sized viewport emulation. Behaviour on iOS Safari, Android Chrome and inside real messaging apps has not been verified on hardware.
- **JavaScript strings** cannot be overwritten. Purge zeroes every byte buffer and drops all references, but immutable string copies stay in memory until the garbage collector reclaims them.
- **Not independently audited.** The cryptography uses the RustCrypto `argon2`, `chacha20poly1305`, `hmac` and `sha2` crates. The system as a whole has had only a self-audit, not an independent security review.

## Continuous integration

`.github/workflows/ci.yml` runs on every push and pull request. It runs all Rust suites, builds the bundle (enforcing the 350 KB budget and the no-external-URL check), and runs the Playwright e2e test. It installs ffmpeg so the MP3 and AAC survival tests run.

## Regenerating the graphics

Every image in this README is produced from the real code by scripts in `docs/assets/src/`:

```bash
cargo run --release -p manna-core --example readme_assets -- /tmp/raw
```

```bash
python3 docs/assets/src/figure_hidden.py /tmp/raw docs/assets
```

```bash
cp /tmp/raw/stats.json docs/assets/src/stats.json
node docs/assets/src/svg.mjs docs/assets/src/stats.json docs/assets
```

```bash
python3 docs/assets/src/zoom_gif.py /tmp/raw docs/assets
```

```bash
node web/build.mjs && node docs/assets/src/demo.mjs
```

The first command embeds `docs/assets/psalm23.md` into the NASA sunrise photo and writes the numbers the diagrams use (`stats.json`, which `figure_hidden.py` and `svg.mjs` read). The figure and GIF scripts need Pillow, ffmpeg and the Liberation and DejaVu fonts at their Debian paths under `/usr/share/fonts/truetype/` (`apt install fonts-liberation fonts-dejavu-core`). The last command drives the built app in Chromium to record the phone screens and the demo GIF.

## Repository layout

```text
crates/
  manna-core/              Rust library (rlib + cdylib for wasm32)
    src/tokenizer.rs dict.rs corpus.rs     domain tokenizer + static dictionary trainer
    src/default_dict.bin                   the shipped dictionary, sealed (see train-dict --sealed)
    src/huffman.rs bitstream.rs codec.rs   Canonical Huffman entropy coder
    src/crypto.rs frame.rs                 Argon2id, ChaCha20-Poly1305, wire frame
    src/passphrase.rs words.txt            sync-key rule and generator (EFF large wordlist, CC BY 3.0)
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
  build.mjs                zero-dependency bundler + giveaway scan → dist/scratchpad.html
  e2e.mjs                  Playwright acceptance test (Milestone 3, parity, EXIF, phone viewport)
docs/assets/               README graphics; src/ holds the scripts that generate them
SPEC.md                    product and engineering specification
```

## License

Dual-licensed under **MIT OR Apache-2.0**, as declared in `Cargo.toml`.

`crates/manna-core/src/words.txt` is the [EFF large wordlist](https://www.eff.org/dice) by the Electronic Frontier Foundation, licensed [CC BY 3.0 US](https://creativecommons.org/licenses/by/3.0/us/), with three words removed (`landlord`, `overlord`, `stegosaur`) because the bundle scan rejects them.
