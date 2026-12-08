# Product Specification: Biblite (Steganographic & Local-First Edition)

**Version:** 2.0

**Document Status:** Architectural & Engineering Specification

**Primary Objective:** Enable zero-install, deniable, offline-capable distribution of Scripture and theological commentary via everyday media carriers using domain-specific bitwise compression, forward error correction, and resilient steganography.

---

## 1. System Overview & Core Principles

**Biblite** is a self-contained, local-first software suite that turns ordinary digital files (images, audio clips, PDFs) into high-density, deniable carriers for compressed biblical texts and study commentary.

### 1.1 Design Pillars

1. **Zero Hardware & Zero Install Footprint:** Runs entirely inside any standard web browser (iOS Safari, Android Chrome, desktop browsers) from a single, cacheable `.html` bundle (< 350 KB) with zero external network calls, zero telemetry, and zero native app store dependencies.
2. **Volatile RAM-Only Decryption:** Extracted payloads are decoded, decompressed, and rendered strictly in browser memory (`ArrayBuffer` / DOM). Closing or refreshing the tab wipes all decrypted plaintext from the device.
3. **Bit-Level Density:** A static biblical and theological token dictionary paired with Canonical Huffman / tANS entropy coding compresses raw text by **75–85%**, fitting full commentary chapters into tiny steganographic capacity budgets.
4. **Channel Resilience:** Combines frequency-domain embedding with Reed-Solomon erasure coding so payloads survive both lossless peer-to-peer transfers (Bluetooth, AirDrop, Nearby Share, USB-C) and lossy re-encoding pipelines.
5. **Plausible Deniability:** Carrier files remain valid, viewable, and audible in standard OS galleries and media players. Without the pre-shared key and dictionary codec, embedded bits are statistically indistinguishable from camera sensor noise or audio quantization dither.

---

## 2. Threat Model & Operational Assumptions

| Threat Vector | Mitigation Strategy | Residual Risk / Boundary |
| --- | --- | --- |
| **Device Inspection (Gallery / File Manager)** | Carrier files are authentic user photos or voice memos; opening them shows normal media. The client `.html` file can be disguised as a benign offline utility (e.g., unit converter, recipe book) until unlocked via passphrase. | Browser history or cached Service Worker entries may reveal `.html` usage if forensic memory/storage extraction is performed. |
| **Automated Network / DPI Filtering** | Zero custom network protocols, ports, or servers. Files move over standard local P2P (Bluetooth/Nearby Share), physical microSD/USB drives, or standard image/audio attachments. | Platforms that strip all metadata and aggressively downscale images below 512px will destroy frequency-domain payloads unless sent as "Document/File." |
| **Statistical Steganalysis** | Payload bitstreams are whitened via authenticated stream cipher (ChaCha20-Poly1305) prior to embedding so bit distributions match uniform white noise, and embedding density is capped below **0.15 bits per pixel/sample**. | Over-stuffing a small carrier image (> 0.4 bpp) creates detectable high-frequency artifacts. Biblite enforces hard capacity ceilings and auto-splits oversized payloads. |
| **Corrupted / Partial Transfers** | Multi-chunk framing with per-chunk `CRC-32` and `RS(255, 223)` Reed-Solomon parity allows out-of-order reassembly and recovery from bit flips. | If a required chunk is completely lost and no parity carrier was transferred, that specific chapter remains locked. |

---

## 3. End-to-End Architecture

```text
[Raw Scripture / Commentary (USFM / Markdown)]
                     │
                     ▼
        ┌─────────────────────────┐
        │  1. Domain Tokenizer &  │ ◄── Pre-shared Static Dictionary (v1)
        │     Bitwise Compressor  │     (Books, Lemmas, Theological Terms)
        └────────────┬────────────┘
                     │ Compressed Bitstream (~1.5 - 6 KB)
                     ▼
        ┌─────────────────────────┐
        │  2. Chunk Slicer, FEC   │ ◄── Passphrase -> Argon2id -> ChaCha20
        │     & Stream Encryption │     + RS(255, 223) Parity
        └────────────┬────────────┘
                     │ Whitened Binary Frames
                     ▼
        ┌─────────────────────────┐
        │  3. Carrier Embedder    │ ◄── Cover Photo (JPEG/PNG) or
        │   (DCT / Audio / LSB)   │     Voice Note (WAV/MP3/Opus)
        └────────────┬────────────┘
                     │ Standard Media File (IMG_4821.jpg / memo.wav)
                     ▼
   [Offline P2P / USB / Local Storage / Messaging]
                     │
                     ▼
        ┌─────────────────────────┐
        │  4. Biblite Single-File │ ──► Extracts, Authenticates, Decompresses
        │     Offline Web Client  │     into Volatile RAM Reader UI
        └─────────────────────────┘

```

---

## 4. Compression & Binary Wire Protocol (`BBLT-S`)

### 4.1 Domain-Specific Compression Pipeline

General-purpose compression (Gzip/Deflate) performs poorly on small (< 4 KB) text blocks because the dictionary overhead exceeds the savings. Biblite embeds a **shared 64 KB static dictionary** inside the client bundle (shipped compressed and encrypted under a fixed key, so the bundle holds no readable training text):

1. **Structural & Citation Macro-Tokens (12-bit codes):** Maps all 66 book names, standard chapter:verse citation patterns (`Jn 3:16`, `Rom 8:28`), and recurring theological phrases (*"kingdom of heaven"*, *"according to the Scriptures"*, *"grace and peace"*) to 1.5-byte tokens.
2. **Morphological Stemming + Subword BPE (Byte-Pair Encoding):** Splits remaining English/target-language words into 4,096 common stems and suffixes.
3. **Canonical Huffman / Asymmetric Numeral Systems (tANS):** Entropy-encodes the token stream using static frequency tables trained on biblical prose and expository commentary.
4. **Result:** A 1,500-word commentary article (~9,500 bytes raw UTF-8) compresses to **~1,650–2,100 bytes**.

### 4.2 Encrypted Payload Frame Format

Before steganographic embedding, each compressed chunk is wrapped in a binary frame and encrypted so that extracted bits appear uniformly random.

| Offset | Field | Size | Description |
| --- | --- | --- | --- |
| `0x00` | `SALT` | 16 B | Random per-carrier salt used with passphrase to derive symmetric key |
| `0x10` | `NONCE` | 12 B | ChaCha20-Poly1305 AEAD nonce |
| `0x1C` | `ENC_HEADER` | 12 B | Encrypted metadata: `SERIES_ID` (4B), `CHUNK_IDX` (2B), `TOTAL_CHUNKS` (2B), `PAYLOAD_LEN` (2B), `FLAGS` (2B) |
| `0x28` | `CIPHERTEXT` | `N` B | ChaCha20-encrypted compressed `.bblt` commentary/scripture block |
| `0x28+N` | `POLY1305_TAG` | 16 B | 128-bit authentication tag (wrong passphrase fails fast with zero leakage) |
| `0x38+N` | `RS_PARITY` | `P` B | Systematic Reed-Solomon error-correction symbols (`14%` to `30%` overhead configurable) |

*Note: There is **no unencrypted magic header** (`"BBLT"`) in the embedded bits. Without the correct passphrase, Poly1305 authentication rejects the frame immediately.*

---

## 5. Steganographic Carrier Engines

Biblite implements three pluggable carrier codecs inside the single-file client, selected automatically based on the cover file supplied by the sender.

### 5.1 Mode A: Lossless Image Carrier (`PNG` / `WebP-Lossless` / `BMP`)

* **Target Channel:** Bluetooth file transfer, AirDrop, Nearby Share, USB/microSD swap, messaging "Send as Document/File".
* **Embedding Algorithm:** Keyed pseudo-random pixel traversal (seeded by `HMAC-SHA256(passphrase, image_dimensions)`) modifying only the **1–2 Least Significant Bits (LSBs)** of high-variance edge pixels (selected via a local Sobel gradient threshold so smooth sky/wall regions remain untouched).
* **Capacity:** ~12–25 KB per 1080p photo with zero visual difference (`PSNR > 54 dB`).

### 5.2 Mode B: Re-Compression-Resilient Image Carrier (`JPEG`)

* **Target Channel:** Messaging apps or image galleries that re-compress JPEGs at Quality 70–85.
* **Embedding Algorithm:** **Quantized Index Modulation (QIM)** on mid-frequency $8 \times 8$ **Discrete Cosine Transform (DCT)** AC coefficients (zig-zag indices 6 through 20). High-frequency coefficients (which JPEG quantization zeroes out) and DC coefficients (which affect brightness) are avoided.
* **Redundancy:** Each bit is spread across 3–5 pseudo-randomly selected $8 \times 8$ blocks combined with `RS(255, 191)` error correction.
* **Capacity:** ~1.5–3 KB per 12-megapixel photo, surviving standard Q75 JPEG re-encoding.

### 5.3 Mode C: Acoustic / Voice-Memo Carrier (`WAV` / `M4A` / `MP3`)

* **Target Channel:** Voice notes, audio recordings, or air-gapped speaker-to-microphone playback.
* **Embedding Algorithm:** **Direct-Sequence Spread Spectrum (DSSS) / Echo Hiding** tucked into the `3.5 kHz – 7.5 kHz` psychoacoustic masking band, modulated proportionally to instantaneous vocal energy so silence gaps remain completely silent.
* **Capacity:** ~400–800 bytes per 30-second voice memo.

---

## 6. Single-File Client Application (`biblite.html`)

### 6.1 Packaging & Footprints

* **Architecture:** Vanilla ES2022 JavaScript + compiled Rust-to-WASM module (`biblite_core.wasm`, ~85 KB gzipped) inlined as Base64 inside a single `index.html` file (~290 KB total).
* **Offline Persistence:** Registers a self-contained Blob/Cache-API Service Worker on first local open so it works offline indefinitely without needing the original file path.

### 6.2 User Experience & Steganographic UI ("Cover Mode")

1. **Decoy / Cover View:** On launch, the page renders as a clean, mundane utility (e.g., an **Offline Photo Metadata & Audio Level Inspector** or **Markdown Note Scratchpad**).
2. **Unlock Gesture / Passphrase:** Entering a configured passphrase (or clicking a subtle trigger) unlocks the Biblite session key in `sessionStorage` / volatile memory.
3. **Ingest & Reassembly Drawer:**
* User selects 1 or more carrier images/audio files via standard `<input type="file">`.
* Client scans files in parallel using Web Workers, verifies Poly1305 tags, and displays chunk assembly progress:
* *Example:* `Romans Study Series — Part 1: 100% Ready (3/3 carriers)`
* *Example:* `Romans Study Series — Part 2: 66% (Missing Chunk 2 of 3)`




4. **Distraction-Free Reader:**
* Clean typography with adjustable font size, dark/sepia themes, inline Scripture cross-reference popovers, and instant in-memory keyword search.
* **"Purge Session" Panic Button:** Instantly overwrites memory buffers, clears `sessionStorage`, and reverts the UI to the decoy view.



---

## 7. Security & Operational Hardening Rules

1. **Key Derivation:** Uses `Argon2id` (via WASM, 32 MB memory cost, 3 iterations) so brute-forcing carrier files against weak passphrases is computationally expensive.
2. **Metadata Scrubbing:** On encoding, Biblite automatically strips identifying EXIF/XMP/ID3 tags (GPS coordinates, camera serial numbers, software creator strings) from carrier files and synthesizes realistic, neutral EXIF headers matching standard phone cameras.
3. **Capacity Guardrail:** The encoder refuses to embed payloads that exceed safe statistical thresholds for the chosen cover file, prompting the user to select a higher-resolution photo or split the commentary across an additional carrier file.
4. **Zero-Trace Export Policy:** By default, decoded text is never offered as a plaintext `.txt` or `.pdf` download on the recipient device—only re-encodable into new carriers if the user chooses to relay it onward.

---

## 8. Verification & Acceptance Criteria

| Test Case | Metric / Target | Pass Criteria |
| --- | --- | --- |
| **Bundle Size** | Single `.html` file size | `< 350 KB` uncompressed, zero external HTTP requests |
| **Compression Ratio** | 10 KB raw commentary + verses | `< 2.4 KB` compressed payload (`> 75%` reduction) |
| **Lossless Stego Integrity** | PNG / WAV round-trip | `100%` bit-exact recovery; `PSNR > 52 dB` |
| **Lossy JPEG Survival** | Re-encoded at JPEG Quality 75 | `100%` recovery using QIM-DCT + Reed-Solomon FEC |
| **Wrong Passphrase Behavior** | Random key / garbage file | Fails Poly1305 check in `< 5 ms` with zero partial output |
| **Memory Hygiene** | Tab close / Panic Purge | Zero plaintext strings remaining in `localStorage`, `IndexedDB`, or Cache |

---

## 9. Implementation Roadmap

* **Milestone 1 — Core Codec (`biblite-core` in Rust/WASM):** Build the static biblical dictionary generator, tANS/Huffman bit-packer, ChaCha20-Poly1305 framer, and Reed-Solomon encoder/decoder.
* **Milestone 2 — Steganography Engines:** Implement Sobel-adaptive LSB (PNG), QIM-DCT (JPEG), and psychoacoustic DSSS (WAV) in Rust/WASM with automated PSNR and bit-error test suites.
* **Milestone 3 — Single-File Web App (`biblite.html`):** Build the decoy cover interface, Web Worker batch scanner, multi-chunk reassembler, and mobile-first Scripture/commentary reader, bundled via a zero-dependency build script.