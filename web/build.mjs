// Zero-dependency bundler: builds manna-core for wasm32 and inlines it into one HTML file in dist/.
// Usage: node web/build.mjs [file-name.html]   (default scratchpad.html, written to dist/)
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { gunzipSync, gzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";
import { homedir } from "node:os";

const MAX_BUNDLE_BYTES = 350 * 1024; // SPEC.md Section 8
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const name = process.argv[2] ?? "scratchpad.html";
if (!/^[\w.-]+\.html$/.test(name)) throw new Error(`output name must be a plain file name ending in .html, got "${name}"`);
// Words a keyword scan of a seized phone would look for. The bundle must contain none.
const GIVEAWAYS = /manna|steg|scripture|bible|jesus|christ|gospel|psalm|lord/i;

// rustc keeps source paths for panic locations. Rewrite them so the bundle names neither the
// project nor the builder's home directory (the last matching prefix wins).
const cargoHome = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
const remap = [[cargoHome, "dep"], [root, "."], ["crates/manna-core", "lib"], ["crates/manna-core/src/stego", "lib/src/c"]];
const rustflags = remap.map(([from, to]) => `--remap-path-prefix=${from}=${to}`).join("\x1f");
execFileSync("cargo", ["build", "-p", "manna-core", "--release", "--target", "wasm32-unknown-unknown"],
  { cwd: root, stdio: "inherit", env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: rustflags } });
const wasm = readFileSync(join(root, "target/wasm32-unknown-unknown/release/manna_core.wasm"));
const template = readFileSync(join(root, "web/template.html"), "utf8");
if (!template.includes('"__WASM_B64__"')) throw new Error("template is missing the WASM placeholder");

// Gzipped; the page inflates it with the browser's native DecompressionStream.
const html = template.replace("__WASM_B64__", gzipSync(wasm, { level: 9 }).toString("base64"));
if (/\b(?:src|href)\s*=\s*["']?(?:https?:)?\/\//i.test(html)) throw new Error("bundle references an external URL");
const bytes = Buffer.byteLength(html, "utf8");
if (bytes > MAX_BUNDLE_BYTES) throw new Error(`bundle is ${bytes} B, over the ${MAX_BUNDLE_BYTES} B budget`);

scan(name, html);

mkdirSync(join(root, "dist"), { recursive: true });
writeFileSync(join(root, "dist", name), html);
console.log(`dist/${name}: ${bytes} B (wasm ${wasm.length} B before gzip) — budget ${MAX_BUNDLE_BYTES} B`);

/** Fails the build if the file name, the page text, or the WASM it carries (decoded the way a
 *  forensic tool would: base64, then gzip) contains a giveaway word. The base64 itself is
 *  skipped: random base64 matches short words by chance. */
function scan(fileName, page) {
  const blob = page.match(/const WASM_B64 = "([A-Za-z0-9+/=]+)"/)?.[1];
  if (!blob) throw new Error("bundle scan: WASM blob not found");
  const parts = { "file name": fileName, page: page.replace(blob, ""), wasm: gunzipSync(Buffer.from(blob, "base64")).toString("latin1") };
  for (const [where, text] of Object.entries(parts)) {
    const hit = text.match(GIVEAWAYS);
    if (hit) throw new Error(`bundle scan: ${where} contains "${hit[0]}" near …${text.slice(Math.max(0, hit.index - 40), hit.index + 40)}…`);
  }
}
