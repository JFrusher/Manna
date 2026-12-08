// End-to-end acceptance test for dist/scratchpad.html (Milestone 3) using the preinstalled Playwright.
// Usage: node web/build.mjs && node web/e2e.mjs [screenshot-dir]
import { createRequire } from "node:module";
import { copyFileSync, mkdtempSync, writeFileSync, readFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";

// require() honours NODE_PATH, so a globally installed Playwright works without a package.json.
const { chromium, devices } = createRequire(import.meta.url)("playwright");

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const bundle = join(root, "dist/scratchpad.html");
const shots = process.argv[2];
const work = mkdtempSync(join(tmpdir(), "manna-e2e-"));
const PASS = "quiet harbor olive valley lantern";

const TEXT = `# Romans Study Series — Part 1

## Justified by faith

Paul opens with the gospel "promised beforehand through his prophets in the holy Scriptures" (Rom 1:2). The righteousness of God is revealed from faith for faith, as it is written, "The righteous shall live by faith" (Rom 1:17; Hab 2:4).

> For God so loved the world, that he gave his only Son (Jn 3:16).

## Questions for discussion

- How does Rom 1:17 shape the argument of chapters 3 and 4?
- Compare Rom 8:28 with Gen 50:20 (faith & works).
- What does "according to the Scriptures" mean in 1 Cor 15:3?

${"Grace and peace to you from God our Father and the Lord Jesus Christ. ".repeat(30)}

All Scripture is breathed out by God and profitable for teaching (2 Tim 3:16). We know that for those who love God all things work together for good (Rom 8:28).`;

/** 30 s mono 16 kHz voice-memo-like WAV. */
function voiceWav() {
  const rate = 16000, n = rate * 30, out = Buffer.alloc(44 + n * 2);
  out.write("RIFF", 0); out.writeUInt32LE(36 + n * 2, 4); out.write("WAVEfmt ", 8);
  out.writeUInt32LE(16, 16); out.writeUInt16LE(1, 20); out.writeUInt16LE(1, 22);
  out.writeUInt32LE(rate, 24); out.writeUInt32LE(rate * 2, 28); out.writeUInt16LE(2, 32); out.writeUInt16LE(16, 34);
  out.write("data", 36); out.writeUInt32LE(n * 2, 40);
  let s = 7;
  for (let i = 0; i < n; i++) {
    const t = i / rate, phrase = t % 3;
    s = (s * 1103515245 + 12345) & 0x7fffffff;
    const v = phrase > 2.2 ? 0 : Math.sin((phrase / 2.2) * Math.PI) * (5000 * Math.sin(2 * Math.PI * 150 * t) + 1500 * Math.sin(2 * Math.PI * 450 * t) + 700 * (s / 0x7fffffff - 0.5));
    out.writeInt16LE(Math.round(v), 44 + i * 2);
  }
  return out;
}

const browser = await chromium.launch();
const context = await browser.newContext({ acceptDownloads: true, viewport: { width: 1180, height: 820 }, deviceScaleFactor: shots ? 2 : 1 });
const page = await context.newPage();
const external = [];
page.on("request", (r) => { if (!/^(file|blob|data):/.test(r.url())) external.push(r.url()); });
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
await page.goto(pathToFileURL(bundle).href);
const shot = (name) => shots && page.screenshot({ path: join(shots, `${name}.png`) });

// Cover images rendered in-page: a textured photo-like scene.
const covers = await page.evaluate(async () => {
  const make = async (w, h, type, quality) => {
    const cv = new OffscreenCanvas(w, h), ctx = cv.getContext("2d");
    const g = ctx.createLinearGradient(0, 0, 0, h);
    g.addColorStop(0, "#8fb3d9"); g.addColorStop(0.35, "#dfe8ef"); g.addColorStop(0.36, "#6d7f4f"); g.addColorStop(1, "#3e4a2c");
    ctx.fillStyle = g; ctx.fillRect(0, 0, w, h);
    const img = ctx.getImageData(0, 0, w, h);
    let s = 1;
    for (let i = 0; i < img.data.length; i += 4) {
      const y = Math.floor(i / 4 / w), grain = y > h * 0.36 ? 26 : 3;
      for (let c = 0; c < 3; c++) { s = (s * 1664525 + 1013904223) >>> 0; img.data[i + c] = Math.max(0, Math.min(255, img.data[i + c] + ((s / 2 ** 32) - 0.5) * grain)); }
    }
    ctx.putImageData(img, 0, 0);
    for (let k = 0; k < 40; k++) { ctx.fillStyle = `hsl(${k * 37},35%,${30 + (k % 5) * 8}%)`; ctx.fillRect((k * 97) % w, h * 0.4 + ((k * 53) % (h * 0.5)), 40 + (k % 7) * 15, 30 + (k % 3) * 20); }
    const blob = await cv.convertToBlob(type === "jpeg" ? { type: "image/jpeg", quality } : { type: "image/png" });
    return Array.from(new Uint8Array(await blob.arrayBuffer()));
  };
  return { png: await make(1024, 768, "png"), jpeg: await make(1600, 1200, "jpeg", 0.9) };
});
writeFileSync(join(work, "garden.png"), Buffer.from(covers.png));
/** Big-endian EXIF like a phone's: camera, dates, orientation 6, GPS, a serial number and a thumbnail IFD. */
function coverExif() {
  const tiff = Buffer.alloc(1024);
  let data = 600; // out-of-line values live here
  const ifd = (at, entries, next) => {
    tiff.writeUInt16BE(entries.length, at);
    entries.forEach(([id, type, v], i) => {
      const e = at + 2 + i * 12;
      tiff.writeUInt16BE(id, e); tiff.writeUInt16BE(type, e + 2);
      if (type === 2) { tiff.writeUInt32BE(v.length + 1, e + 4); tiff.writeUInt32BE(data, e + 8); tiff.write(v + "\0", data); data += v.length + 2; }
      else { tiff.writeUInt32BE(1, e + 4); type === 3 ? tiff.writeUInt16BE(v, e + 8) : tiff.writeUInt32BE(v, e + 8); }
    });
    tiff.writeUInt32BE(next, at + 2 + entries.length * 12);
  };
  tiff.write("MM", 0); tiff.writeUInt16BE(42, 2); tiff.writeUInt32BE(8, 4);
  ifd(8, [[0x010f, 2, "Canon"], [0x0110, 2, "Canon EOS 5D Mark IV"], [0x0112, 3, 6], [0x0131, 2, "Adobe Lightroom 9.3"], [0x0132, 2, "2020:08:10 16:48:56"], [0x8769, 4, 200], [0x8825, 4, 400]], 500);
  ifd(200, [[0x9003, 2, "2020:08:10 16:48:56"], [0xa002, 4, 4000], [0xa003, 4, 3000], [0xa431, 2, "SERIAL123456"]], 0);
  ifd(400, [[0x0001, 2, "N"]], 0); // GPS IFD
  ifd(500, [[0x0201, 4, 0], [0x0202, 4, 0]], 0); // thumbnail IFD1
  const body = Buffer.concat([Buffer.from("Exif\0\0", "binary"), tiff.subarray(0, data)]);
  const len = Buffer.alloc(2); len.writeUInt16BE(body.length + 2);
  return Buffer.concat([Buffer.from([0xff, 0xe1]), len, body]);
}
/** Reads IFD0 and the Exif sub-IFD of a carrier: tag ids, a few values, and the IFD1 link. */
function exifTags(jpeg) {
  const app1 = jpeg.indexOf(Buffer.from("Exif\0\0", "binary"));
  assert.ok(app1 > 0, "carrier has an EXIF block");
  const t = jpeg.subarray(app1 + 6), le = t.toString("latin1", 0, 2) === "II";
  const u16 = (o) => (le ? t.readUInt16LE(o) : t.readUInt16BE(o)), u32 = (o) => (le ? t.readUInt32LE(o) : t.readUInt32BE(o));
  const ifd = (at) => Array.from({ length: u16(at) }, (_, i) => at + 2 + i * 12).map((e) => ({ id: u16(e), type: u16(e + 2), count: u32(e + 4), v: u16(e + 2) === 3 ? u16(e + 8) : u32(e + 8) }));
  const ifd0 = ifd(u32(4)), exif = ifd(ifd0.find((e) => e.id === 0x8769).v);
  const val = (list, id) => { const e = list.find((x) => x.id === id); return e && (e.type === 2 ? t.toString("latin1", e.v, e.v + e.count - 1) : e.v); };
  return {
    ifd0: ifd0.map((e) => e.id), exif: exif.map((e) => e.id), next: u32(u32(4) + 2 + ifd0.length * 12),
    make: val(ifd0, 0x010f), model: val(ifd0, 0x0110), orientation: val(ifd0, 0x0112), taken: val(exif, 0x9003),
    size: [val(exif, 0xa002), val(exif, 0xa003)],
  };
}
const jpegCover = Buffer.from(covers.jpeg);
writeFileSync(join(work, "holiday.jpg"), Buffer.concat([jpegCover.subarray(0, 2), coverExif(), jpegCover.subarray(2)]));
writeFileSync(join(work, "note.wav"), voiceWav());

// 1. Decoy is what loads.
assert.equal(await page.title(), "Scratchpad");
assert.ok(await page.isVisible("#decoy"));
assert.ok(await page.isHidden("#app"));
await shot("1-decoy");

async function unlock(pass) {
  await page.click("#settingsBtn");
  await page.fill("#syncKey", pass);
  await page.click("#syncBtn");
  await page.waitForSelector("#app:not(.hidden)", { timeout: 30000 });
}
async function purge() {
  await page.click("#purgeBtn");
  await page.waitForSelector("#decoy:not(.hidden)");
}

// 2. Relay: split the study across three different carrier types.
await unlock(PASS);
await page.click("[data-tab=relay]");
await page.fill("#composeText", "Amen");
await page.setInputFiles("#covers", [join(work, "garden.png"), join(work, "holiday.jpg")]);
await page.click("#makeBtn");
await page.waitForFunction(() => /too short|^Done/.test(document.getElementById("composeLog").textContent), null, { timeout: 60000 });
assert.match(await page.textContent("#composeLog"), /too short to split across 2 cover/);
await page.fill("#composeText", TEXT);
await page.setInputFiles("#covers", [join(work, "garden.png"), join(work, "holiday.jpg"), join(work, "note.wav")]);
await page.click("#makeBtn");
await page.waitForFunction(() => /^Done|safely holds|not survive|not a usable/.test(document.getElementById("composeLog").textContent), null, { timeout: 120000 });
const composeLog = await page.textContent("#composeLog");
assert.match(composeLog, /^Done\. 3 carrier/, composeLog);
await shot("3-relay");
const carriers = [];
for (const link of await page.$$("#outputs a")) {
  const [dl] = await Promise.all([page.waitForEvent("download"), link.click()]);
  const path = join(work, dl.suggestedFilename());
  await dl.saveAs(path);
  carriers.push(path);
}
assert.deepEqual(carriers.map((p) => p.split(".").pop()).sort(), ["jpg", "png", "wav"]);
for (const p of carriers) console.log(`carrier ${p.split("/").pop()}: ${statSync(p).size} B`);

// 2b. JPEG carrier keeps the cover's EXIF minus GPS, serial number and thumbnail; orientation 1, real size.
const exif = exifTags(readFileSync(carriers.find((p) => p.endsWith(".jpg"))));
assert.deepEqual(exif, {
  ifd0: [0x010f, 0x0110, 0x0112, 0x0131, 0x0132, 0x8769],
  exif: [0x9003, 0xa002, 0xa003],
  next: 0,
  make: "Canon",
  model: "Canon EOS 5D Mark IV",
  orientation: 1,
  taken: "2020:08:10 16:48:56",
  size: [1200, 1600], // orientation 6: the browser rotated the 1600x1200 pixels on decode
});

// 3. A messaging app re-compresses the JPEG at quality 75.
const jpgPath = carriers.find((p) => p.endsWith(".jpg"));
const recompressed = await page.evaluate(async (bytes) => {
  const bmp = await createImageBitmap(new Blob([new Uint8Array(bytes)]));
  const cv = new OffscreenCanvas(bmp.width, bmp.height);
  cv.getContext("2d").drawImage(bmp, 0, 0);
  return Array.from(new Uint8Array(await (await cv.convertToBlob({ type: "image/jpeg", quality: 0.75 })).arrayBuffer()));
}, Array.from(readFileSync(jpgPath)));
// ...and leaves a broken EXIF block behind (IFD0 offset past the segment): still readable.
const brokenExif = Buffer.from([0xff, 0xe1, 0, 16, ...Buffer.from("Exif\0\0"), 0x4d, 0x4d, 0, 42, 0, 0, 0x10, 0]);
writeFileSync(jpgPath, Buffer.concat([Buffer.from(recompressed).subarray(0, 2), brokenExif, Buffer.from(recompressed).subarray(2)]));

// 3b. The voice memo is transcoded to MP3 128k on the way (decoded length differs from the WAV).
const wavPath = carriers.find((p) => p.endsWith(".wav"));
const mp3Path = wavPath.replace(/\.wav$/, ".mp3");
execFileSync("ffmpeg", ["-v", "error", "-y", "-i", wavPath, "-c:a", "libmp3lame", "-b:a", "128k", mp3Path]);
carriers[carriers.indexOf(wavPath)] = mp3Path;
await purge();

// 4. Weak keys are refused; New key makes a valid one. A valid wrong key opens nothing.
await page.click("#settingsBtn");
for (const [weak, why] of [["grace and peace to you", /words from the built-in list/], ["quiet harbor olive", /at least 5 words/], ["quiet quiet harbor olive valley", /same word twice/]]) {
  await page.fill("#syncKey", weak);
  await page.click("#syncBtn");
  await page.waitForFunction((re) => new RegExp(re).test(document.getElementById("syncNote").textContent), why.source);
  assert.ok(await page.isHidden("#app"), `weak key "${weak}" must not unlock`);
}
await page.fill("#syncKey", "");
await page.click("#genBtn");
await page.waitForFunction(() => new Set(document.getElementById("syncKey").value.split(" ").filter(Boolean)).size === 5);
await page.click("#syncBtn");
await page.waitForSelector("#app:not(.hidden)"); // the generated key is accepted
await purge();
await unlock("Water  Harbor quiet olive valley"); // valid, but not the sender's key
await page.setInputFiles("#files", carriers);
await page.waitForFunction(() => /carrier\(s\) opened/.test(document.getElementById("scanLog").textContent), null, { timeout: 60000 });
assert.match(await page.textContent("#scanLog"), /^Nothing opened with this sync key\. .*0 carrier\(s\) opened · 3 with nothing/);
assert.ok(await page.$eval("#scanLog", (e) => e.classList.contains("err")), "wrong key must show as an error");
await purge();

// 5. Right passphrase, two of three carriers: series stays locked.
// From here on, simulate anti-fingerprinting canvas noise (Brave / Safari private): +/-1 on
// half of all channel values read back. PNG carriers bypass the canvas; JPEG QIM tolerates it.
await page.evaluate(() => {
  const read = OffscreenCanvasRenderingContext2D.prototype.getImageData;
  OffscreenCanvasRenderingContext2D.prototype.getImageData = function (...args) {
    const img = read.apply(this, args);
    for (let i = 0; i < img.data.length; i++) if ((i & 3) !== 3 && Math.random() < 0.5) img.data[i] += Math.random() < 0.5 ? 1 : -1;
    return img;
  };
});
await unlock(PASS);
await page.setInputFiles("#files", carriers.filter((p) => !p.endsWith(".mp3")));
await page.waitForFunction(() => /carrier\(s\) opened/.test(document.getElementById("scanLog").textContent), null, { timeout: 60000 });
assert.match(await page.textContent("#seriesList"), /67% \(missing chunk 3 of 3\)/);
await shot("4-partial");

// 6. Add the (MP3-transcoded) voice memo: series completes and reads back exactly.
await page.setInputFiles("#files", carriers.filter((p) => p.endsWith(".mp3")));
await page.waitForFunction(() => /Ready \(3\/3 carriers\)/.test(document.getElementById("seriesList").textContent), null, { timeout: 60000 });
assert.match(await page.textContent("#seriesList"), /Romans Study Series — Part 1100% Ready \(3\/3 carriers\)/);
await shot("5-library");
await page.click("#seriesList button.primary");
const read = await page.textContent("#reader");
assert.ok(read.includes("The righteous shall live by faith"));
assert.ok(read.includes("All Scripture is breathed out by God"));
await page.fill("#search", "grace and peace");
assert.equal(await page.textContent("#hits"), "30 matches");
await page.fill("#search", "amp"); // must not match inside the escaped "&amp;"
assert.equal(await page.textContent("#hits"), "0 matches");
await page.fill("#search", "&");
assert.equal(await page.textContent("#hits"), "1 match");
assert.ok((await page.textContent("#reader")).includes("(faith & works)"));
await page.fill("#search", "");
await page.click('.cite:text("Rom 8:28")');
assert.match(await page.textContent(".pop"), /Rom 8:28 — cited in 2 passages/);
await shot("6-reader");
await page.click("#themeBtn");
await page.click("#larger");
await page.keyboard.press("Escape");
await page.click("#reader");

// 7. Panic purge: back to the decoy with no plaintext in any storage.
await page.keyboard.press("Escape");
await page.keyboard.press("Escape");
await page.waitForSelector("#decoy:not(.hidden)");
const residue = await page.evaluate(async () => ({
  local: localStorage.length,
  session: sessionStorage.length,
  idb: (await indexedDB.databases()).length,
  caches: (await caches.keys().catch(() => [])).length,
  dom: document.body.innerText.includes("righteous"),
}));
assert.deepEqual(residue, { local: 0, session: 0, idb: 0, caches: 0, dom: false });

// 8. Parity: three covers, the last one parity. Lose the JPEG; the study is rebuilt exactly.
copyFileSync(join(work, "garden.png"), join(work, "garden-2.png"));
await unlock(PASS);
await page.click("[data-tab=relay]");
await page.fill("#composeText", TEXT);
await page.setInputFiles("#covers", [join(work, "garden.png"), join(work, "holiday.jpg"), join(work, "garden-2.png")]);
await page.check("#parity");
await page.click("#makeBtn");
await page.waitForFunction(() => /^Done|safely holds|not survive|not a usable/.test(document.getElementById("composeLog").textContent), null, { timeout: 120000 });
assert.match(await page.textContent("#outputs"), /part 1\/2.*part 2\/2.*parity/s);
const kept = [];
for (const link of await page.$$("#outputs a")) {
  const [dl] = await Promise.all([page.waitForEvent("download"), link.click()]);
  if (dl.suggestedFilename().endsWith(".jpg")) continue; // lost in transit
  const path = join(work, `parity-${dl.suggestedFilename()}`);
  await dl.saveAs(path);
  kept.push(path);
}
await purge();
await unlock(PASS);
await page.setInputFiles("#files", kept);
await page.waitForFunction(() => /carrier\(s\) opened/.test(document.getElementById("scanLog").textContent), null, { timeout: 60000 });
assert.match(await page.textContent("#seriesList"), /100% Ready \(2\/2 carriers, chunk 2 rebuilt from parity\)/);
await page.click("#seriesList button.primary");
assert.equal(await page.evaluate("current.text"), TEXT);
await purge();

// 9. Phone viewport: no view scrolls sideways, and the series opens and reads.
const phone = await (await browser.newContext({ ...devices["iPhone 13"], ...(shots ? {} : { deviceScaleFactor: 1 }) })).newPage();
phone.on("pageerror", (e) => errors.push(e.message));
phone.on("request", (r) => { if (!/^(file|blob|data):/.test(r.url())) external.push(r.url()); });
await phone.goto(pathToFileURL(bundle).href);
const overflow = () => phone.evaluate(() => document.documentElement.scrollWidth - innerWidth);
const views = { decoy: await overflow() };
await phone.click("#settingsBtn");
await phone.fill("#syncKey", PASS);
await phone.click("#syncBtn");
await phone.waitForSelector("#app:not(.hidden)", { timeout: 30000 });
await phone.setInputFiles("#files", kept);
await phone.waitForFunction(() => /Ready/.test(document.getElementById("seriesList").textContent), null, { timeout: 60000 });
views.library = await overflow();
await phone.click("[data-tab=relay]");
views.relay = await overflow();
await phone.click("[data-tab=library]");
await phone.click("#seriesList button.primary");
views.reader = await overflow();
if (shots) await phone.screenshot({ path: join(shots, "7-phone-reader.png") });
assert.deepEqual(views, { decoy: 0, library: 0, relay: 0, reader: 0 }, "horizontal overflow on phone");

assert.deepEqual(external, [], "no network requests");
assert.deepEqual(errors, [], "no page errors");
await browser.close();
console.log("e2e: all checks passed");
