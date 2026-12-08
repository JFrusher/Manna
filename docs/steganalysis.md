# Steganalysis benchmark

Two benchmarks, both run against the current engines:

1. **SPA on the two fixture photos** (in CI): `cargo test --release --test steganalysis -- --nocapture`
2. **Machine-learning detectors on 71 photos** (run by hand, about 20 minutes):

```bash
cargo run --release --example stego_bench -- <folder of JPEG photos> <pairs folder>
```

```bash
python tools/steganalysis/bench.py <pairs folder>
```

The 71 photos were picsum.photos IDs 0–69 at 1024×768 (Unsplash photos, not committed to the repository).

## 1. Sample Pair Analysis (PNG)

**Detector.** SPA (Dumitrescu, Wu and Wang, 2003) estimates the fraction of LSBs that were replaced, over horizontal pixel pairs. It is checked first against random LSB replacement at known rates (0.1, 0.3 and 0.5) and must read them to within 0.05.

**Attacker.** The attacker is given the eligible-pixel map. Computing it needs no key, because it is a Sobel filter on the blue channel, which the engine never changes. So SPA runs twice: on the whole image, and on pairs of eligible pixels only.

| Photo | Payload | Whole image | Eligible pixels only |
| --- | --- | --- | --- |
| sunrise | cover | 0.0113 | 0.4612 |
| sunrise | 2 KB text (510 B) | +0.0000 | +0.0032 |
| sunrise | full capacity (50.8 KB) | +0.0002 | +0.0356 |
| crew | cover | 0.0264 | 0.1313 |
| crew | 2 KB text (510 B) | +0.0000 | +0.0007 |
| crew | full capacity (50.8 KB) | +0.0004 | +0.0034 |

The engine used to replace the two low bits. At full capacity, replacement moved the eligible-pixel reading by +0.151 and +0.063. The engine now changes R and G by the smallest ±1 or ±2 step that gives the wanted bits (LSB matching). That removes the pairs-of-values signature SPA reads, and the shifts fell to +0.036 and +0.003. On the 71 photos, the largest whole-image shift at full capacity was +0.0018, against a spread of 0.045 between clean covers.

SPA is built for replacement, so a low SPA reading on a matching engine is expected and proves little on its own. The next section uses detectors that target ±1 changes.

## 2. Machine-learning detectors (PNG and JPEG)

**Attacker.** The attacker knows the algorithm and can make as many cover/stego pairs as it likes to train on. This is the strongest realistic adversary.

**Detectors.**
- PNG: SPAM-686 features (Pevný, Bas and Fridrich, 2010) on the R and G channels. SPAM was designed for ±1 embedding.
- JPEG: DCTR-8000 features (Holub and Fridrich, 2015) on the decompressed luminance.

**Classifier.** Shrinkage LDA on standardised features, with 10-fold cross-validation grouped by photo, so a photo's cover and stego versions are never split between training and test.

**Score.** P_E is the average of the false-alarm rate and the miss rate (one minus balanced accuracy). A P_E of 0.5 means the detector is guessing; 0 means it catches every file.

**Positive control.** Random ±1 changes carrying 0.4 bits per R and G sample. This checks that the pipeline can detect a known-detectable embedding with only 71 photos.

**Payloads.** Random bytes stand in for ciphertext. Both cover and stego JPEGs are saved at quality 95, as the app does.

| Embedding | Payload on a 1024×768 photo | Detector | P_E |
| --- | --- | --- | --- |
| Positive control | ±1 at 0.4 bits per R/G sample | SPAM | 0.000 ± 0.000 |
| PNG engine | 510 B (a 2 KB text frame) | SPAM | **0.493** ± 0.021 |
| PNG engine | 14.7 KB (full capacity, 0.15 bpp) | SPAM | **0.330** ± 0.112 |
| JPEG engine (QIM) | 384 B (full capacity) | DCTR | **0.007** ± 0.021 |

## What this means

**PNG, typical message: not detected.** With a 2 KB text frame, the trained detector is at chance.

**PNG, full carrier: partly detected.** The detector's balanced accuracy is about two-thirds: averaged over clean and full files, it labels about two in three correctly. That does not mean it catches two in three carriers; the split between missed carriers and false alarms is not reported here. That is far from reliable on one file, but an attacker scanning many files would flag full carriers more often than clean ones. Splitting long texts across more covers keeps each one near the typical-message case.

**JPEG: detected.** DCTR separates QIM carriers from clean photos almost perfectly. The quantisation step (Δ = 40) is what makes the message survive re-compression at Q75, and it is also what DCTR sees. At this photo size, full capacity is 384 B, smaller than a 2 KB text frame (510 B). In practice every JPEG carrier is at or near full capacity, so **JPEG carriers should be treated as detectable** by an attacker who trains on this engine. Making QIM survive re-compression without leaving this signature is open work.

## Not covered

- **Audio (DSSS)** was not tested against an audio steganalysis detector.
- **Deep-learning detectors** (SRNet and similar) were not tested. They are typically stronger than SPAM and DCTR.
- **Sample size.** 71 photos is small for training a detector. A larger set would probably make the full-capacity PNG result worse, not better.
- **Single source.** All photos came from one stock-photo site, resized to 1024×768. Phone photos at full resolution have more sensor noise, which usually helps hide changes, but this was not measured.
