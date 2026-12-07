"""Renders docs/assets/inside-the-photo.gif: a zoom from the whole photo down to the bits
of one pixel, using the real engine output from readme_assets.rs.
Usage: python3 -I zoom_gif.py <raw-dir> <out-dir>   (needs Pillow and ffmpeg)"""
import json, math, subprocess, sys, tempfile
from PIL import Image, ImageDraw, ImageFilter, ImageFont

raw, out = sys.argv[1], sys.argv[2]
st = json.load(open(f"{raw}/stats.json"))
cover = Image.open(f"{raw}/cover.png").convert("RGB")
stego = Image.open(f"{raw}/stego.png").convert("RGB")
mask = Image.open(f"{raw}/eligible.png").convert("L")
W, H = stego.size
# Pre-blurred copies for zoomed-out frames: bilinear sampling alone would alias.
stego_soft, mask_soft = stego.filter(ImageFilter.BoxBlur(1)), mask.filter(ImageFilter.BoxBlur(1.5))
cp, sp = cover.load(), stego.load()
changed = [(x, y) for y in range(H) for x in range(W) if cp[x, y] != sp[x, y]]
assert len(changed) == st["changed_pixels"]
# Zoom target: the modified pixel whose channels moved the most.
# Each pixel in keyed order takes 6 bits: a whitened 32-bit length, then the frame.
bits_total = 32 + st["frame_bytes"] * 8
used = bits_total // 6
tx, ty = max(changed, key=lambda p: sum(abs(a - b) for a, b in zip(cp[p], sp[p])))

FW, PH, BAR = 800, 533, 76  # frame width, photo height, caption bar
FPS = 10
MONO = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 15)
MONO_B = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf", 15)
BIG = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf", 22)
SERIF = ImageFont.truetype("/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf", 26)
BG, INK, MUTED, GOLD, CYAN = (21, 18, 14), (236, 227, 208), (168, 153, 127), (224, 180, 90), (255, 236, 180)


def view(cx, cy, zoom, glow):
    """The photo region centred on (cx, cy) at `zoom` screen px per image px."""
    w, h = FW / zoom, PH / zoom
    box = (cx - w / 2, cy - h / 2, cx + w / 2, cy + h / 2)
    near = zoom >= 4
    img = (stego if zoom >= 1 else stego_soft).transform((FW, PH), Image.EXTENT, box, Image.NEAREST if near else Image.BILINEAR)
    if glow > 0:
        m = (mask if zoom >= 1 else mask_soft).transform((FW, PH), Image.EXTENT, box, Image.NEAREST if near else Image.BILINEAR)
        gain = 0.6 if zoom >= 1 else 2.2  # the blurred mask is sparse at full view
        img = Image.composite(Image.new("RGB", (FW, PH), GOLD), img, m.point(lambda v: int(min(255, v * gain) * 0.75 * glow)))
    return img, box


def markers(d, box, zoom, alpha):
    if alpha <= 0:
        return
    x0, y0, x1, y1 = box
    col = tuple(int(c * alpha + b * (1 - alpha)) for c, b in zip(CYAN, (60, 50, 30)))
    for x, y in changed:
        if x0 - 1 <= x <= x1 and y0 - 1 <= y <= y1:
            sx, sy = (x - x0) * zoom, (y - y0) * zoom
            if zoom >= 6:
                d.rectangle((sx, sy, sx + zoom - 1, sy + zoom - 1), outline=col, width=2 if zoom < 20 else 3)
            else:
                r = 2.4
                d.ellipse((sx - r, sy - r, sx + r, sy + r), fill=col)


def caption(d, line1, line2=""):
    d.rectangle((0, PH, FW, PH + BAR), fill=BG)
    d.text((18, PH + 14), line1, font=MONO_B, fill=INK)
    d.text((18, PH + 42), line2, font=MONO, fill=MUTED)


def ease(t):
    return t * t * (3 - 2 * t)


frames = []
cx0, cy0 = W / 2, H / 2
fit = FW / W  # whole photo on screen
ZMAX = 56.0

def scene(n, draw_fn):
    for i in range(n):
        frames.append(draw_fn(i / max(1, n - 1)))

def base(cx, cy, zoom, glow, mark, l1, l2, extra=None):
    img, box = view(cx, cy, zoom, glow)
    frame = Image.new("RGB", (FW, PH + BAR), BG)
    frame.paste(img, (0, 0))
    d = ImageDraw.Draw(frame)
    markers(d, box, zoom, mark)
    d.text((FW - 18, 14), f"zoom ×{zoom / fit:,.0f}" if zoom > fit * 1.01 else "zoom ×1", font=MONO_B, fill=INK, anchor="ra",
           stroke_width=3, stroke_fill=BG)
    caption(d, l1, l2)
    if extra:
        extra(d)
    return frame

# 1. The whole photo.
scene(12, lambda t: base(cx0, cy0, fit, 0, 0, f"sunrise.png  {W}×{H}  ({W * H:,} px)",
                         f"holds Psalm 23: {st['text_bytes']} B text → {st['frame_bytes']} B encrypted frame"))
# 2. Eligible pixels: the engine's own mask.
scene(12, lambda t: base(cx0, cy0, fit, ease(t), 0, f"eligible: Sobel(luma & 0xFC) ≥ 64 → {st['eligible_pixels']:,} px",
                         f"{st['eligible_pixels'] / (W * H):.1%} of the image · masked LSBs ⇒ same set after embedding"))
# 3. Modified pixels.
scene(12, lambda t: base(cx0, cy0, fit, 1 - 0.4 * t, ease(t), f"modified: {st['changed_pixels']} of {used} px written  (markers enlarged)",
                         f"keyed positions: HMAC-SHA256(key, mode‖dims) → ChaCha20 · max |Δ| = {st['max_delta']}"))
# 4. Zoom to the target pixel (log-linear zoom, centre glides to the target).
def zoom_frame(t):
    e = ease(t)
    zoom = fit * math.exp(e * math.log(ZMAX / fit))
    k = min(1, e * 1.4)
    cx, cy = cx0 + (tx + 0.5 - cx0) * k, cy0 + (ty + 0.5 - cy0) * k
    return base(cx, cy, zoom, 0.6 * (1 - e), 1, "zooming in to single pixels",
                f"target ({tx}, {ty}) · outlined = modified · others untouched")
scene(30, zoom_frame)

# 5. The target pixel's bytes, before and after.
a, b = cp[tx, ty], sp[tx, ty]
def bits_panel(t):
    def extra(d):
        px, py, pw = 16, 40, 340
        d.rounded_rectangle((px, py, px + pw, py + 250), 12, fill=BG, outline=GOLD, width=2)
        d.text((px + 16, py + 14), f"pixel ({tx}, {ty})", font=BIG, fill=INK)
        d.text((px + 16, py + 50), "      before      after", font=MONO, fill=MUTED)
        for k, (ch, va, vb) in enumerate(zip("RGB", a, b)):
            y = py + 78 + k * 34
            d.text((px + 16, y), ch, font=MONO_B, fill=INK)
            bx = px + 52
            for j, (sa, sb) in enumerate(zip(f"{va:08b}", f"{vb:08b}")):
                low = j >= 6
                show_after = t > 0.35
                d.text((bx + j * 11, y), sa, font=MONO, fill=GOLD if low else MUTED)
                d.text((bx + 116 + j * 11, y), sb if show_after else "·", font=MONO_B if low else MONO,
                       fill=(CYAN if sa != sb else GOLD) if low else MUTED)
            d.text((px + pw - 16, y), f"{va}→{vb}" if t > 0.35 else f"{va}", font=MONO, fill=INK, anchor="ra")
        d.text((px + 16, py + 190), "gold = 2 LSBs per channel", font=MONO, fill=GOLD)
        d.text((px + 16, py + 214), f"6 of {bits_total:,} bits written", font=MONO, fill=MUTED)
    return base(tx + 0.5, ty + 0.5, ZMAX, 0, 1, "one pixel = 6 payload bits",
                "only bits 0–1 of R, G, B may change · bits 2–7 decide eligibility", extra)
scene(22, bits_panel)

# 6. What the bits are: ciphertext, which only the key turns back into text.
cipher = " ".join(st["cipher_hex"][i:i + 2] for i in range(0, 48, 2))
def decode_card(t):
    def extra(d):
        d.rectangle((0, 0, FW, PH), fill=BG)
        d.text((40, 52), "keyed order → 32-bit length + frame; its ciphertext:", font=MONO_B, fill=MUTED)
        d.text((40, 84), cipher[:36], font=BIG, fill=GOLD)
        d.text((40, 116), cipher[36:], font=BIG, fill=GOLD)
        if t > 0.25:
            d.text((40, 176), "↓ Reed–Solomon repair → Argon2id(passphrase)", font=MONO_B, fill=INK)
            d.text((40, 204), "↓ ChaCha20-Poly1305 tag OK → Huffman decode", font=MONO_B, fill=INK)
        if t > 0.5:
            d.text((40, 262), "Psalm 23", font=SERIF, fill=INK)
            d.text((40, 302), "The LORD is my shepherd; I shall not want.", font=ImageFont.truetype(
                "/usr/share/fonts/truetype/liberation/LiberationSerif-Italic.ttf", 24), fill=INK)
        if t > 0.75:
            d.text((40, 380), "wrong key → different positions → no frame found", font=MONO, fill=MUTED)
    return base(tx + 0.5, ty + 0.5, ZMAX, 0, 0, f"{st['frame_bytes']} B frame · {st['compressed_bytes']} B compressed · {st['text_bytes']} B text",
                "the pixels hold only ciphertext; the text exists after decryption", extra)
scene(22, decode_card)

with tempfile.TemporaryDirectory() as tmp:
    for i, f in enumerate(frames):
        f.save(f"{tmp}/{i:04d}.png")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-framerate", str(FPS), "-i", f"{tmp}/%04d.png",
                    "-vf", "split[a][b];[a]palettegen=max_colors=104:stats_mode=full[p];[b][p]paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle",
                    "-loop", "0", f"{out}/inside-the-photo.gif"], check=True)
print(f"{len(frames)} frames, {len(frames) / FPS:.1f} s, target pixel ({tx}, {ty})")
