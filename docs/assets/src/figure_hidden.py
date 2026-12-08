"""Composes docs/assets/hidden-{light,dark}.png from the raw output of
`cargo run --release -p manna-core --example readme_assets -- <raw-dir>`.
Usage: python3 -I figure_hidden.py <raw-dir> <out-dir>"""
import json, sys
from PIL import Image, ImageDraw, ImageFont

raw, out = sys.argv[1], sys.argv[2]
stats = json.load(open(f"{raw}/stats.json"))
cover = Image.open(f"{raw}/cover.png").convert("RGB")
stego = Image.open(f"{raw}/stego.png").convert("RGB")
W, H = cover.size
cp, sp = cover.load(), stego.load()
changed = [(x, y) for y in range(H) for x in range(W) if cp[x, y] != sp[x, y]]
assert len(changed) == stats["changed_pixels"]

SERIF = "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf"
SERIF_B = "/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf"
MONO = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"
font = lambda path, size: ImageFont.truetype(path, size)

# Zoom window: the 14x9 block holding the most changed pixels.
ZW, ZH = 14, 9
best = max(changed, key=lambda p: sum(1 for q in changed if p[0] <= q[0] < p[0] + ZW and p[1] <= q[1] < p[1] + ZH))
zx, zy = best

THEMES = {
    "light": dict(bg="#f4ecd8", panel="#fbf4e2", ink="#3b2f22", muted="#7d6b55", line="#e2d5b8", gold="#b07a1e", dot=(214, 150, 30)),
    "dark": dict(bg="#15120e", panel="#1e1a14", ink="#ece3d0", muted="#a8997f", line="#3a3227", gold="#e0b45a", dot=(255, 196, 70)),
}
PW = 520; PH = PW * H // W; M = 40; GAP = 24
FW = M * 2 + PW * 3 + GAP * 2

for name, t in THEMES.items():
    FH = 1060
    fig = Image.new("RGB", (FW, FH), t["bg"])
    d = ImageDraw.Draw(fig)
    d.text((M, 34), "The same photo, before and after", font=font(SERIF_B, 34), fill=t["ink"])
    d.text((M, 80), f"Psalm 23 ({stats['text_bytes']} bytes of text) hidden in a {W}×{H} NASA photograph by Manna's real PNG engine.",
           font=font(SERIF, 19), fill=t["muted"])

    top = 130
    small = lambda im: im.resize((PW, PH), Image.LANCZOS)
    # Difference panel: darkened cover, edge pixels Manna may use, and every changed pixel (dot enlarged).
    diff = small(cover).point(lambda v: v * 0.22)
    # The engine's exact eligible-pixel mask (high-gradient pixels), averaged down to panel size.
    edges = Image.open(f"{raw}/eligible.png").convert("L").resize((PW, PH), Image.BOX).point(lambda v: min(255, v * 2))
    tint = Image.new("RGB", diff.size, t["dot"])
    diff = Image.composite(tint, diff, edges.point(lambda v: v * 3 // 5))
    dd = ImageDraw.Draw(diff)
    for x, y in changed:
        px, py = x * PW / W, y * PH / H
        dd.ellipse((px - 2.2, py - 2.2, px + 2.2, py + 2.2), fill=(255, 236, 180))
    zr = (zx * PW / W - 6, zy * PH / H - 6, (zx + ZW) * PW / W + 6, (zy + ZH) * PH / H + 6)
    dd.rectangle(zr, outline=(255, 255, 255), width=2)

    panels = [(small(cover), "Original"), (small(stego), "With Psalm 23 inside"), (diff, f"What changed: {stats['changed_pixels']} pixels")]
    for i, (im, label) in enumerate(panels):
        x = M + i * (PW + GAP)
        fig.paste(im, (x, top))
        d.rectangle((x - 1, top - 1, x + PW, top + PH), outline=t["line"])
        d.text((x, top + PH + 14), label, font=font(SERIF_B, 22), fill=t["ink"])
    sub = [f"{W * H / 1e6:.1f} million pixels", f"Identical to the eye · max change ±{stats['max_delta']}",
           "Glow: edge pixels Manna may use · dots enlarged"]
    for i, s in enumerate(sub):
        d.text((M + i * (PW + GAP), top + PH + 44), s, font=font(SERIF, 17), fill=t["muted"])

    # Zoom row: the same 14x9 pixels before and after, changed ones outlined with their values.
    zt = top + PH + 100
    d.text((M, zt), f"Zoomed to single pixels ({ZW}×{ZH} block, outlined box above)", font=font(SERIF_B, 24), fill=t["ink"])
    cell = 37
    zy0 = zt + 46
    for j, (src, label) in enumerate([(cp, "before"), (sp, "after")]):
        x0 = M + j * (ZW * cell + 60)
        for yy in range(ZH):
            for xx in range(ZW):
                c = src[zx + xx, zy + yy]
                d.rectangle((x0 + xx * cell, zy0 + yy * cell, x0 + (xx + 1) * cell - 1, zy0 + (yy + 1) * cell - 1), fill=c)
                if cp[zx + xx, zy + yy] != sp[zx + xx, zy + yy]:
                    d.rectangle((x0 + xx * cell + 1, zy0 + yy * cell + 1, x0 + (xx + 1) * cell - 2, zy0 + (yy + 1) * cell - 2), outline=(255, 255, 255), width=3)
        d.text((x0, zy0 + ZH * cell + 10), label, font=font(SERIF, 18), fill=t["muted"])

    # Value list for the changed pixels in the window.
    lx = M + 2 * (ZW * cell + 60) - 20
    ch = [(x, y) for x, y in changed if zx <= x < zx + ZW and zy <= y < zy + ZH][:7]
    d.text((lx, zy0 - 2), "RGB before → after", font=font(SERIF_B, 19), fill=t["ink"])
    for k, (x, y) in enumerate(ch):
        a, b = cp[x, y], sp[x, y]
        d.text((lx, zy0 + 34 + k * 30), f"{a[0]:3} {a[1]:3} {a[2]:3} → {b[0]:3} {b[1]:3} {b[2]:3}", font=font(MONO, 17), fill=t["ink"])
    d.text((lx, zy0 + 34 + len(ch) * 30 + 10), "Only the two lowest bits of\neach colour channel ever move.", font=font(SERIF, 17), fill=t["muted"])
    bottom = zy0 + ZH * cell + 50
    fig = fig.crop((0, 0, FW, bottom))
    fig.save(f"{out}/hidden-{name}.png", optimize=True)
    print(name, fig.size)

# Banner mosaic: the cover averaged into a cell grid, flagging cells that hold changed pixels.
MX, MY = 34, 26
small = cover.resize((MX, MY), Image.BOX).load()
hits = {(x * MX // W, y * MY // H) for x, y in changed}
mosaic = [[list(small[x, y]) + [int((x, y) in hits)] for x in range(MX)] for y in range(MY)]
json.dump(mosaic, open(f"{out}/src/mosaic.json", "w"), separators=(",", ":"))
