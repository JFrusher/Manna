# Steganalysis benchmark

Reproduce with:

```bash
cargo test --release --test steganalysis -- --nocapture
```

## What was tested

**Detector.** Sample Pair Analysis (SPA; Dumitrescu, Wu and Wang, 2003). SPA is the standard detector for LSB replacement. It estimates the fraction of samples whose LSB was replaced, over horizontal pixel pairs, pooling R, G and B.

**Attacker.** The attacker is given Manna's eligible-pixel map. Computing it needs no key, because it is a Sobel filter on luma with the low bits masked off. The detector therefore runs twice: on the whole image, and on pairs of adjacent eligible pixels only.

**Covers.** The two public-domain photos in `crates/manna-core/tests/fixtures`, both 2016×1344.

**Payloads.**
- A real 2 KB text frame (510 B after compression and encryption).
- A full-capacity payload (0.15 bpp, the spec's ceiling) of random bytes, which stand in for ciphertext.

**Calibration.** Before any reading on a Manna carrier is trusted, SPA is checked against random LSB replacement at known rates. It reads 0.1, 0.3 and 0.5 to within 0.015 on both photos. The test asserts this, with a tolerance of 0.05.

## Results

The table shows the SPA estimate on the cover, then the change after embedding.

| Photo | Payload | Whole image | Eligible pixels only |
| --- | --- | --- | --- |
| sunrise | cover | 0.0113 | 0.5108 |
| sunrise | 2 KB text (510 B) | −0.0000 | −0.0021 |
| sunrise | full capacity (50.8 KB) | +0.0013 | **+0.1513** |
| crew | cover | 0.0264 | 0.1106 |
| crew | 2 KB text (510 B) | +0.0000 | +0.0004 |
| crew | full capacity (50.8 KB) | +0.0042 | **+0.0627** |

## What this means

**A typical message is invisible to SPA.** One chapter of text with commentary moves the estimate by at most 0.002, even when the attacker targets the eligible pixels. That is far smaller than the gap between the two clean covers. The test asserts that the shift stays below 0.01.

**Whole-image SPA misses even a full carrier.** Spreading the payload over edge pixels dilutes it below the variation between ordinary photos (0.011 against 0.026).

**A targeted attacker can see a full carrier.** On the eligible pixels, full capacity adds 0.06 to 0.15. Whether one image gets flagged depends on how much clean photos vary on this measure. Two photos are not enough to say: the sunrise cover already reads 0.51 there, because SPA's model fits high-gradient subsets poorly. Treat the 0.15 bpp ceiling as detectable by a targeted attacker. To stay out of reach, split long texts across more covers rather than filling one.

## Not covered

- **JPEG (QIM)** was not tested against a JPEG steganalysis detector (calibration or DCT-histogram features).
- **Audio (DSSS)** was not tested against an audio steganalysis detector.
- **Machine-learning detectors** were not tested. For example, SRM with an ensemble classifier is stronger than SPA.
