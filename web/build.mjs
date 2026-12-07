// Zero-dependency bundler: builds manna-core for wasm32 and inlines it into dist/manna.html.
// Usage: node web/build.mjs
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { gzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";

const MAX_BUNDLE_BYTES = 350 * 1024; // SPEC.md Section 8
const root = join(dirname(fileURLToPath(import.meta.url)), "..");

execFileSync("cargo", ["build", "-p", "manna-core", "--release", "--target", "wasm32-unknown-unknown"], { cwd: root, stdio: "inherit" });
const wasm = readFileSync(join(root, "target/wasm32-unknown-unknown/release/manna_core.wasm"));
const template = readFileSync(join(root, "web/template.html"), "utf8");
if (!template.includes('"__MANNA_WASM_B64__"')) throw new Error("template is missing the WASM placeholder");

// Gzipped; the page inflates it with the browser's native DecompressionStream.
const html = template.replace("__MANNA_WASM_B64__", gzipSync(wasm, { level: 9 }).toString("base64"));
if (/\b(?:src|href)\s*=\s*["']?(?:https?:)?\/\//i.test(html)) throw new Error("bundle references an external URL");
const bytes = Buffer.byteLength(html, "utf8");
if (bytes > MAX_BUNDLE_BYTES) throw new Error(`bundle is ${bytes} B, over the ${MAX_BUNDLE_BYTES} B budget`);

mkdirSync(join(root, "dist"), { recursive: true });
writeFileSync(join(root, "dist/manna.html"), html);
console.log(`dist/manna.html: ${bytes} B (wasm ${wasm.length} B before gzip) — budget ${MAX_BUNDLE_BYTES} B`);
