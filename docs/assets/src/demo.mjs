// Records the README's phone screenshots and demo GIF from the real app (dist/scratchpad.html).
// Usage: node web/build.mjs && node docs/assets/src/demo.mjs
import { createRequire } from "node:module";
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { execFileSync } from "node:child_process";

const { chromium, devices } = createRequire(import.meta.url)("playwright");
const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const assets = join(root, "docs/assets");
const app = pathToFileURL(join(root, "dist/scratchpad.html")).href;
const fixtures = join(root, "crates/manna-core/tests/fixtures");
const work = mkdtempSync(join(tmpdir(), "manna-demo-"));
const PASS = "quiet harbor olive valley lantern";
const PSALM = readFileSync(join(assets, "psalm23.md"), "utf8");

const browser = await chromium.launch();

// 1. Sender: hide Psalm 23 across the two NASA photos with the Relay tab.
const desk = await (await browser.newContext({ acceptDownloads: true })).newPage();
await desk.goto(app);
await unlock(desk);
await desk.click("[data-tab=relay]");
await desk.fill("#composeText", PSALM);
await desk.setInputFiles("#covers", [join(fixtures, "sunrise.jpg"), join(fixtures, "crew.jpg")]);
await desk.click("#makeBtn");
await desk.waitForFunction(() => /^Done|safely holds|not survive|not a usable/.test(document.getElementById("composeLog").textContent), null, { timeout: 120000 });
const log = await desk.textContent("#composeLog");
if (!/^Done\. 2 carrier/.test(log)) throw new Error(`relay failed: ${log}`);
const carriers = [];
for (const link of await desk.$$("#outputs a")) {
  const [dl] = await Promise.all([desk.waitForEvent("download"), link.click()]);
  const path = join(work, dl.suggestedFilename());
  await dl.saveAs(path);
  carriers.push(path);
}

async function unlock(page, typed) {
  await page.click("#settingsBtn");
  if (typed) for (const ch of PASS) { await page.type("#syncKey", ch); await typed(70); }
  else await page.fill("#syncKey", PASS);
  await page.click("#syncBtn");
  await page.waitForSelector("#app:not(.hidden)", { timeout: 30000 });
}

/** Phone walkthrough in one theme. Returns the GIF frame list when `record` is set. */
async function walkthrough(theme, record) {
  const page = await (await browser.newContext({ ...devices["iPhone 13"] })).newPage();
  await page.goto(app);
  await page.evaluate((t) => { document.getElementById("theme0").value = t; setTheme(t); }, theme);
  const frames = [];
  const snap = async (ms) => {
    if (!record) return;
    const path = join(work, `${theme}-${String(frames.length).padStart(3, "0")}.png`);
    await page.screenshot({ path });
    frames.push([path, ms]);
  };
  const still = (name) => page.screenshot({ path: join(work, `${theme}-${name}.png`) });

  await page.waitForTimeout(300);
  await still("decoy");
  await snap(2200);
  await unlock(page, record ? snap : null);
  await snap(900);
  await page.setInputFiles("#files", carriers);
  await snap(500);
  await page.waitForFunction(() => /Ready/.test(document.getElementById("seriesList").textContent), null, { timeout: 60000 });
  await still("library");
  await snap(2000);
  await page.click("#seriesList button.primary");
  await page.waitForTimeout(200);
  await still("reader");
  await snap(2200);
  if (record) {
    for (const ch of "shepherd") { await page.type("#search", ch); await snap(90); }
    await snap(2000);
  }
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await page.waitForSelector("#decoy:not(.hidden)");
  await snap(2400);
  return frames;
}

const frames = await walkthrough("sepia", true);
await walkthrough("dark", false);
await browser.close();

// Demo GIF: per-frame durations through ffmpeg's concat demuxer, one shared palette.
const list = frames.map(([p, ms]) => `file '${p}'\nduration ${ms / 1000}`).join("\n") + `\nfile '${frames.at(-1)[0]}'\n`;
writeFileSync(join(work, "frames.txt"), list);
execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", join(work, "frames.txt"),
  "-vf", "scale=360:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4",
  "-loop", "0", join(assets, "demo.gif")]);

// Phone mockups: three framed screenshots per theme, rendered as one image.
const shotsPage = await (await chromium.launch()).newPage({ viewport: { width: 1360, height: 900 }, deviceScaleFactor: 1.5 });
for (const [theme, name, bg, ink, muted] of [["sepia", "light", "#f4ecd8", "#3b2f22", "#7d6b55"], ["dark", "dark", "#15120e", "#ece3d0", "#a8997f"]]) {
  const phone = (img, n, title, sub) => `<figure><div class="phone"><img src="data:image/png;base64,${readFileSync(join(work, `${theme}-${img}.png`)).toString("base64")}"></div>
    <figcaption><b>${n}</b> ${title}<span>${sub}</span></figcaption></figure>`;
  await shotsPage.setContent(`<style>
    body{margin:0;background:${bg};font-family:'Iowan Old Style','Palatino Linotype',Palatino,Georgia,serif;color:${ink}}
    main{display:flex;gap:56px;justify-content:center;padding:44px 40px 36px}
    figure{margin:0;width:340px}
    .phone{border-radius:52px;padding:11px;background:#1b1915;box-shadow:0 24px 50px rgba(40,25,5,.28),inset 0 0 0 2px #3a352d}
    .phone img{display:block;width:100%;border-radius:42px}
    figcaption{margin-top:22px;font-size:21px;text-align:center}
    figcaption b{display:inline-block;width:30px;height:30px;line-height:30px;border-radius:50%;background:${theme === "dark" ? "#3b3020" : "#ecdcb4"};color:${theme === "dark" ? "#e0b45a" : "#b07a1e"};font-size:16px;margin-right:6px}
    figcaption span{display:block;font-size:16px;color:${muted};margin-top:6px}
  </style><main>
    ${phone("decoy", 1, "A plain notes app", "What anyone looking at the phone sees")}
    ${phone("library", 2, "Your library", "Carriers found, decrypted, reassembled")}
    ${phone("reader", 3, "Read", "In memory only; Esc Esc wipes it")}
  </main>`);
  await shotsPage.waitForTimeout(300);
  await (await shotsPage.$("main")).screenshot({ path: join(assets, `phones-${name}.png`) });
}
await shotsPage.context().browser().close();
rmSync(work, { recursive: true, force: true });
console.log(`demo.gif (${frames.length} frames), phones-light.png, phones-dark.png`);
