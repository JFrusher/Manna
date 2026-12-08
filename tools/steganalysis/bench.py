"""Machine-learning steganalysis of the PNG and JPEG engines.

    python tools/steganalysis/bench.py <pairs_dir>

<pairs_dir> comes from `cargo run --release --example stego_bench -- <photos> <pairs_dir>`.
Needs numpy, scipy, scikit-learn and Pillow.

Detectors (the attacker knows the algorithm and trains on its own cover/stego pairs):
  PNG : SPAM-686 (Pevny, Bas & Fridrich 2010) on the R and G channels, plus whole-image SPA.
  JPEG: DCTR-8000 (Holub & Fridrich 2015) on the decompressed luminance.
Classifier: shrinkage LDA on standardised features, 10-fold cross-validation grouped by
photo, so no photo is in both training and test folds. P_E is the test error with equal
priors: 0.5 means the detector is guessing, 0 means it catches every file.
A positive control (random +/-1 matching carrying 0.4 bits per R and G sample) shows the
SPAM pipeline can detect a known-detectable embedding at this sample size.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.signal import fftconvolve
from sklearn.discriminant_analysis import LinearDiscriminantAnalysis
from sklearn.model_selection import GroupKFold
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler


def spam(ch, T=3):
    """Second-order SPAM: 8 directions of difference triples, averaged into 2 x 343."""
    x = ch.astype(np.int32)
    out = []
    for group in (("h", "v"), ("d", "m")):
        acc = np.zeros((2 * T + 1) ** 3)
        for direction in group:
            for flip in (False, True):
                y = x
                if direction == "h": d = y[:, :-1] - y[:, 1:]; trip = lambda d: (d[:, :-2], d[:, 1:-1], d[:, 2:])
                if direction == "v": d = y[:-1, :] - y[1:, :]; trip = lambda d: (d[:-2, :], d[1:-1, :], d[2:, :])
                if direction == "d": d = y[:-1, :-1] - y[1:, 1:]; trip = lambda d: (d[:-2, :-2], d[1:-1, 1:-1], d[2:, 2:])
                if direction == "m": d = y[1:, :-1] - y[:-1, 1:]; trip = lambda d: (d[2:, :-2], d[1:-1, 1:-1], d[:-2, 2:])
                if flip: d = -d[::-1, ::-1]
                a, b, c = (np.clip(t, -T, T) + T for t in trip(d))
                idx = (a * (2 * T + 1) + b) * (2 * T + 1) + c
                h = np.bincount(idx.ravel(), minlength=(2 * T + 1) ** 3).astype(float).reshape(-1, 2 * T + 1)
                pairs = h.sum(axis=1, keepdims=True)  # Markov: P(d3 | d1, d2), not the joint frequency
                acc += np.divide(h, pairs, out=np.zeros_like(h), where=pairs > 0).ravel()
        out.append(acc / 4)
    return np.concatenate(out)


def spa(rgb):
    """Sample Pair Analysis estimate of the LSB-replacement rate (horizontal pairs, RGB pooled)."""
    r, s = rgb[:, :-1].astype(int).ravel(), rgb[:, 1:].astype(int).ravel()
    n = r.size
    x = np.sum(((s % 2 == 0) & (r < s)) | ((s % 2 == 1) & (r > s)))
    y = np.sum(((s % 2 == 0) & (r > s)) | ((s % 2 == 1) & (r < s)))
    k = np.sum(r >> 1 == s >> 1)
    a, b, c = 2.0 * k, 2.0 * (2.0 * x - n), y - x
    disc = np.sqrt(max(b * b - 4 * a * c, 0.0))
    return 2.0 * min((-b + disc) / (2 * a), (-b - disc) / (2 * a))


def dct_kernels():
    m = np.arange(8)
    w = lambda k: 1 / np.sqrt(2) if k == 0 else 1.0
    return [(w(k) * w(l) / 4) * np.outer(np.cos(np.pi * k * (2 * m + 1) / 16), np.cos(np.pi * l * (2 * m + 1) / 16))
            for k in range(8) for l in range(8)]


KERNELS = dct_kernels()
FOLD = [0, 1, 2, 3, 4, 3, 2, 1]  # phase a and 8-a are merged


def dctr(y, quality=95, T=4):
    q = 8 * (2 - quality / 50)
    feats = []
    for B in KERNELS:
        u = np.minimum(np.rint(np.abs(fftconvolve(y, B, mode="valid")) / q), T).astype(int)
        hist = np.zeros((5, 5, T + 1))
        for a in range(8):
            for b in range(8):
                hist[FOLD[a], FOLD[b]] += np.bincount(u[a::8, b::8].ravel(), minlength=T + 1)
        hist /= hist.sum(axis=2, keepdims=True)
        feats.append(hist.ravel())
    return np.concatenate(feats)


def pm1_control(rgb, rate, seed):
    """Random +/-1 matching on `rate` of R and G samples (each carrying one bit)."""
    rng = np.random.default_rng(seed)
    x = rgb.astype(int)
    hit = (rng.random(x.shape) < rate) & (np.arange(3) < 2) & (rng.random(x.shape) < 0.5)
    step = np.where(rng.random(x.shape) < 0.5, 1, -1)
    step = np.where(x == 0, 1, np.where(x == 255, -1, step))
    return np.clip(x + hit * step, 0, 255).astype(np.uint8)


def p_e(cover, stego):
    X = np.vstack([cover, stego])
    y = np.r_[np.zeros(len(cover)), np.ones(len(stego))]
    groups = np.r_[np.arange(len(cover)), np.arange(len(stego))]
    errs = []
    for train, test in GroupKFold(n_splits=10).split(X, y, groups):
        clf = make_pipeline(StandardScaler(), LinearDiscriminantAnalysis(solver="lsqr", shrinkage="auto"))
        clf.fit(X[train], y[train])
        pred = clf.predict(X[test])
        t = y[test]
        errs.append(0.5 * (np.mean(pred[t == 0] == 1) + np.mean(pred[t == 1] == 0)))
    return np.mean(errs), np.std(errs)


def main():
    d = Path(sys.argv[1])
    stems = sorted(p.name[: -len(".cover.png")] for p in d.glob("*.cover.png"))
    load = lambda name: np.asarray(Image.open(d / name).convert("RGB"))
    rgb_spam = lambda rgb: np.concatenate([spam(rgb[..., 0]), spam(rgb[..., 1])])
    luma = lambda name: np.asarray(Image.open(d / name).convert("YCbCr"))[..., 0].astype(float)

    F = {k: [] for k in ("cover", "small", "full", "control", "jcover", "qim")}
    S = {k: [] for k in ("cover", "small", "full")}
    for i, s in enumerate(stems):
        for key, name in (("cover", "cover.png"), ("small", "lsb_small.png"), ("full", "lsb_full.png")):
            rgb = load(f"{s}.{name}")
            F[key].append(rgb_spam(rgb))
            S[key].append(spa(rgb))
            if key == "cover":
                F["control"].append(rgb_spam(pm1_control(rgb, 0.4, i)))
        F["jcover"].append(dctr(luma(f"{s}.cover.jpg")))
        F["qim"].append(dctr(luma(f"{s}.qim.jpg")))
        print(f"features {i + 1}/{len(stems)}", end="\r", flush=True)
    F = {k: np.array(v) for k, v in F.items()}
    print(f"\n{len(stems)} photos")

    rows = [
        ("PNG, positive control: random +/-1, 0.4 bits per R/G sample", "SPAM", F["cover"], F["control"]),
        ("PNG, 510 B (a 2 KB text frame)", "SPAM", F["cover"], F["small"]),
        ("PNG, full capacity (0.15 bpp)", "SPAM", F["cover"], F["full"]),
        ("JPEG, full capacity (QIM)", "DCTR", F["jcover"], F["qim"]),
    ]
    print("| Embedding | Detector | P_E (10-fold) |\n| --- | --- | --- |")
    for label, det, c, st in rows:
        m, sd = p_e(c, st)
        print(f"| {label} | {det} | {m:.3f} ± {sd:.3f} |")
    for key in ("small", "full"):
        shift = np.array(S[key]) - np.array(S["cover"])
        print(f"SPA shift, {key}: mean {shift.mean():+.4f}, max {shift.max():+.4f}; cover spread (sd) {np.std(S['cover']):.4f}")


if __name__ == "__main__":
    main()
