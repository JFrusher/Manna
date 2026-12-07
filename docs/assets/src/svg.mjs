// Writes the README's SVG graphics (banner, how-it-works, engines) in light and dark themes.
// Numbers come from the real engine run: see readme_assets.rs.
// Usage: node docs/assets/src/svg.mjs <stats.json> <out-dir>
import { readFileSync, writeFileSync } from "node:fs";

const [statsPath, out] = process.argv.slice(2);
const st = JSON.parse(readFileSync(statsPath, "utf8"));

const THEMES = {
  light: { bg: "#f4ecd8", panel: "#fbf4e2", ink: "#3b2f22", muted: "#7d6b55", line: "#e2d5b8", gold: "#b07a1e", soft: "#ecdcb4", pix: "#d9c7a0" },
  dark: { bg: "#15120e", panel: "#1e1a14", ink: "#ece3d0", muted: "#a8997f", line: "#3a3227", gold: "#e0b45a", soft: "#3b3020", pix: "#2c261d" },
};
const SERIF = `'Iowan Old Style','Palatino Linotype',Palatino,'Book Antiqua',Georgia,serif`;
const MONO = `ui-monospace,SFMono-Regular,Menlo,Consolas,monospace`;

/** Deterministic PRNG so the graphics are reproducible. */
function rng(seed) {
  return () => ((seed = (seed * 1103515245 + 12345) >>> 0) / 2 ** 32);
}
const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
const svg = (w, h, t, body, extraCss = "") => `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img">
<style>
text{font-family:${SERIF};fill:${t.ink}}
.m{fill:${t.muted}} .g{fill:${t.gold}} .mono{font-family:${MONO}}
.cap{font-size:13px;letter-spacing:.18em;fill:${t.muted}}
${extraCss}
</style>
<rect x="0.5" y="0.5" width="${w - 1}" height="${h - 1}" rx="18" fill="${t.bg}" stroke="${t.line}"/>
${body}
</svg>
`;

/** The grain mark: a seed shape built from pixel squares, a few of them gold. */
function grain(cx, cy, scale, t, twinkle) {
  const r = rng(23), s = 9 * scale, out = [];
  for (let y = -6; y <= 6; y++) {
    for (let x = -4; x <= 4; x++) {
      // Teardrop: an ellipse narrowing towards the top.
      const ny = y / 6.2, nx = x / (4.3 * (0.62 + 0.38 * (ny + 1) / 2));
      if (nx * nx + ny * ny > 1) continue;
      const gold = r() < 0.16;
      const px = cx + x * s - s / 2 + y * s * 0.18, py = cy + y * s - s / 2; // slight slant
      const anim = gold && twinkle ? ` style="animation:tw 4s ${(r() * 4).toFixed(2)}s infinite"` : "";
      out.push(`<rect x="${px.toFixed(1)}" y="${py.toFixed(1)}" width="${(s - 2 * scale).toFixed(1)}" height="${(s - 2 * scale).toFixed(1)}" rx="${scale.toFixed(1)}" fill="${gold ? t.gold : t.ink}"${gold ? "" : ' opacity=".82"'}${anim}/>`);
    }
  }
  return out.join("\n");
}

function banner(t) {
  const W = 1280, H = 380, cells = [];
  // The real sunrise photo as a mosaic; gold cells hold pixels Manna changed to hide Psalm 23.
  const mosaic = JSON.parse(readFileSync(new URL("./mosaic.json", import.meta.url), "utf8"));
  const r = rng(5);
  mosaic.forEach((row, y) => row.forEach(([R, G, B, hit], x) => {
    const px = 812 + x * 13, py = 21 + y * 13;
    const fill = hit ? t.gold : `rgb(${R},${G},${B})`;
    const anim = hit ? ` style="animation:tw 5s ${(r() * 5).toFixed(2)}s infinite"` : "";
    cells.push(`<rect x="${px}" y="${py}" width="11" height="11" rx="2" fill="${fill}"${hit ? "" : ' opacity=".9"'}${anim}/>`);
  }));
  const body = `
<defs><linearGradient id="fade" x1="0" x2="1"><stop offset="0" stop-color="${t.bg}"/><stop offset="1" stop-color="${t.bg}" stop-opacity="0"/></linearGradient></defs>
<g>${cells.join("")}</g>
<rect x="806" y="1" width="150" height="${H - 2}" fill="url(#fade)"/>
<text x="1258" y="366" font-size="12" text-anchor="end" class="m">gold: cells holding the ${st.changed_pixels} pixels that hold Psalm 23 (NASA photo, public domain)</text>
${grain(150, 192, 1.55, t, true)}
<text x="250" y="200" font-size="118" font-weight="600" letter-spacing="-1">Manna</text>
<text x="256" y="252" font-size="31" font-style="italic" class="m">Scripture, hidden in plain sight.</text>
<text x="257" y="306" class="cap">OFFLINE · ENCRYPTED · DENIABLE · ONE HTML FILE</text>`;
  return svg(W, H, t, body, `@keyframes tw{0%,100%{opacity:1}50%{opacity:.3}}`);
}

/** A stage card. `n` is the step number; `lines` are [text, class] pairs. */
function card(x, y, w, h, n, title, lines, t, delay) {
  const body = lines.map(([s, cls], i) => `<text x="${x + 20}" y="${y + 82 + i * 22}" font-size="15" class="${cls ?? ""}">${esc(s)}</text>`).join("");
  return `<g>
<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="14" fill="${t.panel}" stroke="${t.line}"/>
<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="14" fill="none" stroke="${t.gold}" stroke-width="2.5" opacity="0" style="animation:hl 12s ${delay}s infinite"/>
<circle cx="${x + 32}" cy="${y + 34}" r="15" fill="${t.soft}"/>
<text x="${x + 32}" y="${y + 40}" font-size="16" font-weight="700" text-anchor="middle" class="g">${n}</text>
<text x="${x + 58}" y="${y + 41}" font-size="21" font-weight="600">${esc(title)}</text>
${body}</g>`;
}

function howItWorks(t) {
  const H = 800, cw = 262, ch = 196, gap = 30, x0 = 56;
  const xs = [0, 1, 2, 3].map((i) => x0 + i * (cw + gap));
  const yTop = 156, yBot = 516;
  const pct = Math.round((1 - st.compressed_bytes / st.text_bytes) * 100);
  const hex = st.compressed_hex.match(/../g).slice(0, 8).join(" ");
  const top = [
    ["Write", [["Psalm 23 in Markdown", "m"], [`${st.text_bytes} bytes of text`], ["“The LORD is my shepherd;", "m"], ["  I shall not want.”", "m"]]],
    ["Compress", [["Biblical codec: 66 book", "m"], ["names, 4,096 phrases", "m"], [`${st.compressed_bytes} bytes (−${pct}%)`], [hex, "mono m"]]],
    ["Encrypt", [["Argon2id key from passphrase", "m"], ["ChaCha20-Poly1305 + tag", "m"], ["Reed–Solomon repair bytes", "m"], [`${st.frame_bytes} bytes of noise`]]],
    ["Hide", [["Keyed spots in edge pixels", "m"], ["2 low bits per colour", "m"], [`${st.changed_pixels} of ${(st.width * st.height / 1e6).toFixed(1)}M pixels move`], [`by at most ±${st.max_delta}`, "m"]]],
  ];
  const bot = [
    ["Read", [["Rendered in memory only", "m"], ["Search, cross-references", "m"], ["Purge wipes every buffer", "m"], ["Nothing written to disk", "m"]]],
    ["Verify", [["Poly1305 tag must match", "m"], ["Reed–Solomon fixes damage", "m"], ["Chunks reassemble by", "m"], ["series and index", "m"]]],
    ["Find", [["Same key → same spots", "m"], ["Web Workers scan files", "m"], ["Wrong key: nothing found,", "m"], ["the file looks untouched", "m"]]],
    ["Unlock", [["manna.html looks like", "m"], ["a plain notes app", "m"], ["Settings → “Sync key”", "m"], ["opens the library", "m"]]],
  ];
  // The packet's route: along the top row, down the right side, back along the bottom row.
  const xStart = x0 - 26, midR = xs[3] + cw + 34, travel = 10, period = 12, W = midR + x0 - 26;
  const seg = midR - xStart, L = 2 * seg + (yBot - yTop);
  // Each card lights up when the packet reaches its centre.
  const at = (d) => ((d / L) * travel - 0.35).toFixed(2);
  const cards = [
    ...top.map(([ti, l], i) => card(xs[i], yTop, cw, ch, i + 1, ti, l, t, at(xs[i] + cw / 2 - xStart))),
    ...bot.map(([ti, l], i) => card(xs[i], yBot, cw, ch, 8 - i, ti, l, t, at(seg + (yBot - yTop) + midR - xs[i] - cw / 2))),
  ].join("\n");
  const arrow = (x1, y1, x2, y2) => `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="${t.muted}" stroke-width="2" marker-end="url(#ah)"/>`;
  const arrows = [0, 1, 2].map((i) => arrow(xs[i] + cw + 5, yTop + ch / 2, xs[i + 1] - 7, yTop + ch / 2)).join("")
    + [0, 1, 2].map((i) => arrow(xs[i + 1] - 5, yBot + ch / 2, xs[i] + cw + 7, yBot + ch / 2)).join("");
  const route = `M ${xStart} ${yTop + ch / 2} H ${midR} V ${yBot + ch / 2} H ${xStart}`;
  const bandY = yTop + ch + 28, bandH = yBot - yTop - ch - 84;
  const body = `
<defs><marker id="ah" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path d="M0,0 L10,5 L0,10 z" fill="${t.muted}"/></marker></defs>
<text x="${x0}" y="62" font-size="32" font-weight="600">How a psalm travels</text>
<text x="${x0}" y="94" font-size="17" class="m">Real numbers from Manna's engine hiding Psalm 23 in a photo. The same Rust code runs in the browser as WebAssembly.</text>
<text x="${x0}" y="${yTop - 14}" class="cap">SENDER · RELAY TAB</text>
<text x="${x0}" y="${yBot - 14}" class="cap">RECIPIENT · LIBRARY TAB</text>
<path d="${route}" fill="none" stroke="${t.line}" stroke-width="2" stroke-dasharray="2 7" stroke-linecap="round"/>
<g><circle r="16" fill="${t.gold}" opacity=".25"/><circle r="9" fill="${t.gold}"/>
<animateMotion dur="${period}s" repeatCount="indefinite" path="${route}" keyPoints="0;1;1" keyTimes="0;${(travel / period).toFixed(3)};1" calcMode="linear"/></g>
${arrows}
<g transform="translate(${x0} ${bandY})">
  <rect width="${xs[3] + cw - x0}" height="${bandH}" rx="12" fill="${t.soft}"/>
  <g transform="translate(26 ${bandH / 2 - 20})">
    <rect width="56" height="40" rx="5" fill="${t.panel}" stroke="${t.muted}" stroke-width="1.5"/>
    <circle cx="38" cy="14" r="6" fill="${t.gold}"/>
    <path d="M4 36 L20 20 L30 30 L38 24 L52 36 Z" fill="${t.muted}"/>
  </g>
  <text x="104" y="${bandH / 2 - 4}" font-size="19" font-weight="600">Sent as an ordinary photo</text>
  <text x="104" y="${bandH / 2 + 20}" font-size="15" class="m">AirDrop · Bluetooth · USB · SD card · messaging apps (JPEG carriers survive re-compression)</text>
</g>
${cards}
<text x="${x0}" y="${H - 34}" font-size="15" class="m">No server, no account, no network: the page's Content Security Policy blocks every outbound request.</text>`;
  return svg(W, H, t, body, `@keyframes hl{0%,8%{opacity:0}2%,5%{opacity:1}}`);
}

function engines(t) {
  const W = 1280, H = 520, pw = 376, gap = 30, x0 = 56, y0 = 118;
  const panel = (i, title, sub, inner, foot) => {
    const x = x0 + i * (pw + gap);
    return `<g transform="translate(${x} ${y0})">
<rect width="${pw}" height="350" rx="14" fill="${t.panel}" stroke="${t.line}"/>
<text x="22" y="40" font-size="22" font-weight="600">${title}</text>
<text x="22" y="64" font-size="14" class="m">${sub}</text>
${inner}
${foot.map((f, k) => `<text x="22" y="${306 + k * 22}" font-size="14" class="${k ? "m" : ""}">${f}</text>`).join("")}
</g>`;
  };
  // PNG: pixel grid with edge pixels (along a diagonal edge) eligible; one pixel's byte expanded.
  const r = rng(3), px = [];
  for (let y = 0; y < 9; y++) for (let x = 0; x < 12; x++) {
    const edge = Math.abs(x - 2.5 - y * 0.9) < 1.0;
    const dark = x - 2.5 - y * 0.9 > 0;
    const fill = edge ? t.gold : dark ? t.muted : t.pix;
    px.push(`<rect x="${22 + x * 18}" y="${86 + y * 18}" width="16" height="16" rx="2" fill="${fill}" opacity="${edge ? (r() < 0.6 ? 1 : 0.6) : dark ? 0.7 : 1}"/>`);
  }
  const bits = "10110110".split("").map((b, k) => `<rect x="${250 + (k % 4) * 27}" y="${110 + Math.floor(k / 4) * 34}" width="24" height="28" rx="4" fill="${k % 4 >= 2 && k >= 4 ? t.gold : t.soft}"/><text x="${262 + (k % 4) * 27}" y="${130 + Math.floor(k / 4) * 34}" font-size="15" text-anchor="middle" class="mono">${b}</text>`).join("");
  const png = panel(0, "Photos · PNG", "Sobel-adaptive LSB", `${px.join("")}
<text x="250" y="100" font-size="13" class="m">one colour byte</text>${bits}
<text x="250" y="198" font-size="13" class="m">gold = message bits</text>
<text x="250" y="216" font-size="13" class="m">(2 lowest of 8)</text>
<text x="22" y="268" font-size="13" class="m">Only high-contrast edge pixels carry data.</text>`,
    ["Bit-exact; PSNR above 52 dB", "Smooth areas like sky are never touched"]);

  // JPEG: 8x8 DCT block with the 15 mid-band coefficients, plus a QIM lattice.
  const mid = new Set([3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40]);
  const blk = [];
  for (let k = 0; k < 64; k++) {
    const x = k % 8, y = Math.floor(k / 8);
    blk.push(`<rect x="${22 + x * 20}" y="${84 + y * 20}" width="18" height="18" rx="2" fill="${mid.has(k) ? t.gold : t.pix}" opacity="${mid.has(k) ? 1 : 0.8 - (x + y) * 0.04}"/>`);
  }
  const lat = [];
  for (let k = 0; k <= 6; k++) {
    const x = 230 + k * 21;
    lat.push(`<line x1="${x}" y1="${k % 2 ? 140 : 128}" x2="${x}" y2="${k % 2 ? 160 : 172}" stroke="${k % 2 ? t.gold : t.ink}" stroke-width="2.5"/>`);
  }
  const jpg = panel(1, "Photos · JPEG", "QIM on mid-frequency DCT", `${blk.join("")}
<text x="216" y="100" font-size="13" class="m">snap each chosen</text><text x="216" y="117" font-size="13" class="m">coefficient to a grid</text>
<line x1="222" y1="150" x2="364" y2="150" stroke="${t.line}" stroke-width="2"/>${lat.join("")}
<text x="231" y="194" font-size="13" text-anchor="middle" class="mono">0</text><text x="252" y="194" font-size="13" text-anchor="middle" class="mono g">1</text><text x="273" y="194" font-size="13" text-anchor="middle" class="mono">0</text><text x="294" y="194" font-size="13" text-anchor="middle" class="mono g">1</text>
<circle cx="273" cy="150" r="6" fill="none" stroke="${t.gold}" stroke-width="2.5"/>
<text x="216" y="222" font-size="13" class="m">step 40, 5 copies per bit</text>
<text x="22" y="268" font-size="13" class="m">Steps wider than the JPEG quantiser survive it.</text>`,
    ["Survives Q95 → Q75 re-compression", "Re-encoded by messaging apps: still reads"]);

  // Audio: waveform with the 3.5–7.5 kHz band and a spread-spectrum chip sequence.
  const wave = [], chips = [];
  for (let i = 0; i <= 160; i++) {
    const x = 22 + i * 2.1, env = Math.sin(Math.PI * i / 160);
    wave.push(`${x.toFixed(1)},${(120 + env * 30 * Math.sin(i * 0.55) * Math.cos(i * 0.13)).toFixed(1)}`);
  }
  const cr = rng(11);
  for (let i = 0; i < 24; i++) chips.push(`<rect x="${22 + i * 14}" y="${cr() < 0.5 ? 180 : 191}" width="12" height="12" rx="2" fill="${t.gold}" opacity=".85"/>`);
  const spec = [];
  for (let i = 0; i < 40; i++) {
    const f = i * 0.25, inBand = f >= 3.5 && f <= 7.5, hgt = 8 + 34 * Math.exp(-f / 2.6);
    spec.push(`<rect x="${22 + i * 8.4}" y="${262 - hgt}" width="6.4" height="${hgt.toFixed(1)}" fill="${inBand ? t.gold : t.pix}"/>`);
  }
  const wav = panel(2, "Voice memos", "Spread spectrum, 3.5–7.5 kHz", `<polyline points="${wave.join(" ")}" fill="none" stroke="${t.ink}" stroke-width="1.6" opacity=".8"/>
<text x="22" y="170" font-size="13" class="m">keyed noise pattern, one bit per 256 samples</text>${chips.join("")}
${spec.join("")}<text x="${22 + 14 * 8.4}" y="${276}" font-size="12" class="m">3.5 kHz</text><text x="${22 + 30 * 8.4}" y="${276}" font-size="12" class="m">7.5 kHz</text>`,
    ["Survives MP3 128k and AAC 96k", "Silence stays silent; −30 dB below the voice"]);

  const body = `
<text x="${x0}" y="62" font-size="32" font-weight="600">Three ways to hide</text>
<text x="${x0}" y="94" font-size="17" class="m">Manna picks the engine from the cover you give it. Every engine uses keyed positions and stays under the spec's density ceilings.</text>
${png}${jpg}${wav}`;
  return svg(W, H, t, body);
}

for (const [name, t] of Object.entries(THEMES)) {
  writeFileSync(`${out}/banner-${name}.svg`, banner(t));
  writeFileSync(`${out}/how-it-works-${name}.svg`, howItWorks(t));
  writeFileSync(`${out}/engines-${name}.svg`, engines(t));
}
console.log("wrote banner, how-it-works, engines (light + dark)");
