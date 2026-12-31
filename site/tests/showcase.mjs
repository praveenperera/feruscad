// Verify homepage showcase tabs, 3D viewer motion/explode controls, downloads, and responsive layout
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { extname, join, normalize, resolve } from "node:path";

const require = createRequire(import.meta.url);
const { chromium } = require("playwright-core");

function findChromium() {
  if (process.env.CHROMIUM) return process.env.CHROMIUM;
  const defaultPath = chromium.executablePath();
  if (defaultPath && existsSync(defaultPath)) return defaultPath;
  const cacheDir = join(homedir(), ".cache", "ms-playwright");
  if (!existsSync(cacheDir)) return undefined;
  const entries = readdirSync(cacheDir)
    .filter((name) => name.startsWith("chromium_headless_shell-") || name.startsWith("chromium-"))
    .sort()
    .reverse();
  for (const dir of entries) {
    for (const rel of [
      "chrome-headless-shell-linux64/chrome-headless-shell",
      "chrome-linux/chrome",
      "chrome-linux64/chrome",
    ]) {
      const candidate = join(cacheDir, dir, rel);
      if (existsSync(candidate)) return candidate;
    }
  }
  return undefined;
}

// parse `input name: Type = default in min..=max` lines from a .fcad file
function parseFcadInputs(source) {
  const out = [];
  const re = /^input\s+(\w+)\s*:\s*(\w+)\s*=\s*(-?\d+(?:\.\d+)?)([a-z]*)\s+in\s+(-?\d+(?:\.\d+)?)([a-z]*)\.\.=(-?\d+(?:\.\d+)?)([a-z]*)/gm;
  for (const match of source.matchAll(re)) {
    const [, name, type, defVal, defUnit, minVal, minUnit, maxVal, maxUnit] = match;
    assert.equal(defUnit, minUnit, `${name} unit mismatch`);
    assert.equal(defUnit, maxUnit, `${name} unit mismatch`);
    out.push({
      name,
      kind: type.toLowerCase(),
      defaultValue: Number(defVal),
      min: Number(minVal),
      max: Number(maxVal),
      unit: defUnit,
    });
  }
  return out;
}

const SITE_DIR = resolve("site");
const SCREENSHOT_DIR = process.env.SCREENSHOT_DIR ? resolve(process.env.SCREENSHOT_DIR) : "";
if (SCREENSHOT_DIR) mkdirSync(SCREENSHOT_DIR, { recursive: true });

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".woff2": "font/woff2",
  ".webp": "image/webp",
  ".png": "image/png",
  ".json": "application/json; charset=utf-8",
  ".fcad": "text/plain; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
  ".3mf": "model/3mf",
  ".step": "application/step",
  ".stl": "model/stl",
  ".gz": "application/gzip",
};

const FEATURED_SLUGS = ["drawer-organizer", "cable-organizer", "battery-tray", "plant-pot"];
const MORE_SLUGS = ["phone-stand", "sensor-enclosure", "planetary-gearbox", "wall-bracket", "barrel-hinge", "spur-gears"];

const DEMOS = [
  { slug: "drawer-organizer", moving: false, multiPart: false },
  { slug: "cable-organizer", moving: false, multiPart: false },
  { slug: "battery-tray", moving: false, multiPart: false },
  { slug: "plant-pot", moving: true, multiPart: true },
  { slug: "phone-stand", moving: true, multiPart: true },
  { slug: "sensor-enclosure", moving: false, multiPart: true },
  { slug: "planetary-gearbox", moving: true, multiPart: true },
  { slug: "wall-bracket", moving: false, multiPart: false },
  { slug: "barrel-hinge", moving: false, multiPart: false },
  { slug: "spur-gears", moving: true, multiPart: true },
];

const VIEWPORTS = [
  { name: "desktop", width: 1440, height: 900, hasTouch: false, isMobile: false },
  { name: "mobile", width: 390, height: 844, hasTouch: true, isMobile: true },
];

// verify every demo model.fcad follows the top-level doc-comment spacing convention
for (const { slug } of DEMOS) {
  const source = readFileSync(join(SITE_DIR, "demos", slug, "model.fcad"), "utf8");
  const lines = source.split("\n");
  const headerEnd = lines.findIndex((line) => /^fn\s+build\b/.test(line));
  assert.ok(headerEnd > 0, `${slug}/model.fcad must declare fn build`);
  for (let i = 0; i < headerEnd; i += 1) {
    const line = lines[i];
    if (/^\/\/\//.test(line)) {
      const next = lines[i + 1] ?? "";
      assert.ok(
        /^(?:\/\/\/|input\s+|let\s+|enum\s+)/.test(next),
        `${slug}/model.fcad:${i + 1}: /// doc comment must sit directly above its declaration`,
      );
      const prev = i > 0 ? lines[i - 1] : "";
      if (i > 0 && !/^\/\/\//.test(prev)) {
        assert.equal(
          prev,
          "",
          `${slug}/model.fcad:${i + 1}: documented declaration must be separated from previous line by one blank line`,
        );
      }
      if (i > 1 && prev === "") {
        assert.notEqual(
          lines[i - 2],
          "",
          `${slug}/model.fcad:${i + 1}: use a single blank line before documented declarations`,
        );
      }
    }
    if (/^let\s+/.test(line) && i >= 2 && lines[i - 1] === "" && /^let\s+/.test(lines[i - 2])) {
      assert.fail(`${slug}/model.fcad:${i + 1}: keep uncommented top-level let group compact`);
    }
  }
}

// verify barrel-hinge.3mf contains a single interlocked print-in-place object and check.txt keeps first-layer:hinge
{
  const hinge3mf = join(SITE_DIR, "demos", "barrel-hinge", "barrel-hinge.3mf");
  const modelXml = execFileSync("unzip", ["-p", hinge3mf, "3D/3dmodel.model"], { encoding: "utf8" });
  const objects = modelXml.match(/<object\b/g) || [];
  const items = modelXml.match(/<item\b/g) || [];
  assert.equal(objects.length, 1, `barrel-hinge.3mf must contain 1 interlocked object, got ${objects.length}`);
  assert.equal(items.length, 1, `barrel-hinge.3mf must place 1 build item on the bed, got ${items.length}`);
  const hingeCheck = readFileSync(join(SITE_DIR, "demos", "barrel-hinge", "check.txt"), "utf8");
  assert.match(hingeCheck, /^holds first-layer:hinge:/m, "barrel-hinge check.txt must verify first-layer:hinge");
  assert.match(hingeCheck, /^holds body-gap:hinge:/m, "barrel-hinge check.txt must verify body-gap:hinge");
}

const FORBIDDEN_PUBLIC_COPY = /\b(?:webassembly|wasm|web\s*worker|worker|cadmpeg|codegen|lto|readback|read-back|native_verified|allow-fixed|srcdoc|blob:|buffer\s+limit|protocol\s+mismatch|showcase\s+modeler|local\s+cli|physical\s+testing|unprinted|verified\s+in\s+cad|no\s+printed\s+photos|not\s+(?:yet\s+)?physically\s+printed|not\s+a\s+recorded\s+user\s+prompt|reconstructed|press\s+play|drag\s+explode|click\s+reassemble|turn\s+on\s+cross-section|test-opened|will\s+print\s+successfully|guaranteed\s+to\s+print|checked\s+in\s+[\d.]+\s*ms|drag\s+a\s+slider|adjust\s+sliders\s+or\s+edit\s+code|release\s+to\s+update|until\s+[\d.]+\s+is\s+(?:released|live|published)|source\s+tab\s+until|before\s+[\d.]+\s+is\s+(?:released|live|published))\b|~?\d+[–-]\d+\s*s\b|\(\d+\s*ms\)/i;

function assertPublicPlaygroundCopy(text, label) {
  const match = FORBIDDEN_PUBLIC_COPY.exec(text || "");
  assert.equal(
    match,
    null,
    `${label}: forbidden internal term "${match?.[0]}" appeared in rendered UI copy: ${JSON.stringify(text)}`,
  );
}

async function assertCleanPublicCopy(page, label) {
  const prose = await page.evaluate(() => {
    const chunks = [];
    for (const sel of ['meta[name="description"]', 'meta[property="og:description"]']) {
      const content = document.querySelector(sel)?.getAttribute("content");
      if (content) chunks.push(content);
    }
    const noscript = document.querySelector("noscript")?.textContent;
    if (noscript) chunks.push(noscript);
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) {
      const el = node.parentElement;
      if (!el) continue;
      if (el.closest("script, style, noscript, pre, code, textarea, .cmd, .cad-meta, #playground-gutter")) continue;
      if (el.closest("[hidden]")) continue;
      const text = node.textContent.trim();
      if (text) chunks.push(text);
    }
    const viewer = document.getElementById("demo-view")?.contentDocument;
    if (viewer?.body) chunks.push(viewer.body.innerText);
    return chunks.join("\n");
  });
  const match = FORBIDDEN_PUBLIC_COPY.exec(prose);
  assert.equal(match, null, `${label}: forbidden implementation jargon "${match?.[0]}" in rendered public copy`);
}

const EXPECTED_TITLES = {
  "cable-organizer": "Cable organizer",
  "battery-tray": "Battery tray",
  "plant-pot": "Plant pot & tray",
  "phone-stand": "Adjustable phone stand",
  "sensor-enclosure": "Snap enclosure",
  "planetary-gearbox": "Planetary gearbox",
  "drawer-organizer": "Drawer organizer",
  "wall-bracket": "Wall bracket",
  "barrel-hinge": "Barrel hinge",
  "spur-gears": "Spur gears",
};

const SHORT_IPHONE_VIEWPORTS = [
  { name: "iphone-safari", width: 390, height: 664, hasTouch: true, isMobile: true },
  { name: "iphone-se", width: 375, height: 667, hasTouch: true, isMobile: true },
];

// optional gitignored multi-format CAD manifests may be absent in a clean checkout
function isOptionalAbsentCadManifest(urlPath) {
  const match = /^\/demos\/([a-z0-9-]+)\/downloads\/downloads\.json$/.exec(urlPath);
  return Boolean(match && !existsSync(join(SITE_DIR, "demos", match[1], "downloads", "downloads.json")));
}

function isOptionalAbsentCadConsoleError(msg, origin) {
  const locUrl = msg.location()?.url || "";
  if (!locUrl.startsWith(`${origin}/`) || !msg.text().includes("404")) return false;
  try {
    return isOptionalAbsentCadManifest(new URL(locUrl).pathname);
  } catch {
    return false;
  }
}

// A rebuilt model takes the place of the last one inside of the open viewer page. This runs in each page and notes, in a viewer inside of the
// main page, which text the model came from and how the orientation cube looks in its first frame. The main page counts the viewer pages
function noteShownModels() {
  if (window === window.top) return;
  let api;
  Object.defineProperty(window, "fcadViewer", {
    configurable: true,
    get: () => api,
    set: (own) => {
      api = own;
      window.top.viewerPages = (window.top.viewerPages || 0) + 1;
      const { updateHtml } = own;
      if (!updateHtml) return;
      own.updateHtml = (html, isUnchecked) => {
        const isShown = updateHtml(html, isUnchecked);
        if (isShown) {
          window.shownHtml = html;
          window.firstAxes = null;
          // the viewer asked for its own frame earlier, so it has drawn by then
          requestAnimationFrame(() => { window.firstAxes = document.getElementById("axesSvg").innerHTML; });
        }
        return isShown;
      };
    },
  });
  window.modelOf = (html) => {
    const start = html.indexOf("\n  var DATA = "), bin = html.indexOf("\n  var BIN_B64 = ");
    if (start < 0 || bin < 0) throw new Error("this is no viewer page");
    return html.slice(start, html.indexOf("\n", bin + 1));
  };
  window.shownModel = async () => window.modelOf(window.shownHtml ?? await (await fetch(location.href)).text());
}

// waits for a check that itself waits, which waitForFunction would take for one that has passed
// a low frame on a phone keeps the tools of the viewer in a menu
async function showTools(viewer) {
  const menu = viewer.locator("#btnTools");
  if (await menu.isVisible() && await menu.getAttribute("aria-expanded") === "false") await menu.click();
}

// what a finger presses has at least 44 px each way, and no two of them share a place. The cube counts as one, see assertCubeTargets
async function assertTouchTargets(label, viewer) {
  const { targets, frame } = await viewer.locator("#app").evaluate((app) => {
    const own = app.ownerDocument, frame = app.getBoundingClientRect();
    const all = [...own.querySelectorAll("button, select, input, .part-row, #axesSvg")].filter((node) => node.checkVisibility({ checkVisibilityCSS: true }));
    return {
      frame: { width: frame.width, height: frame.height },
      targets: all.map((node) => {
        const box = node.getBoundingClientRect(), hit = own.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
        return {
          name: node.id || node.textContent, left: box.left, top: box.top, right: box.right, bottom: box.bottom,
          isRow: node.matches(".part-row"), isOnPanel: Boolean(node.closest("#tools.open, #legend")), isHit: Boolean(hit && (node.contains(hit) || hit.closest("#legend, #tools.open"))),
        };
      }),
    };
  });
  for (const [at, own] of targets.entries()) {
    const width = own.right - own.left, height = own.bottom - own.top;
    assert.ok(width >= 43.9 && height >= 43.9, `${label}: ${own.name} is only ${width.toFixed(1)}x${height.toFixed(1)}`);
    const x = (own.left + own.right) / 2, y = (own.top + own.bottom) / 2;
    // a row of controls too long for the frame scrolls sideways
    if (x > 0 && y > 0 && x < frame.width - 8 && y < frame.height) assert.ok(own.isHit, `${label}: something lies over ${own.name}`);
    for (const other of targets.slice(at + 1)) {
      // an open panel lies over the rest of the viewer
      if (own.isRow || other.isRow || own.isOnPanel !== other.isOnPanel) continue;
      assert.ok(own.right <= other.left + 0.6 || other.right <= own.left + 0.6 || own.bottom <= other.top + 0.6 || other.bottom <= own.top + 0.6,
        `${label}: ${own.name} and ${other.name} share a place`);
    }
  }
  return targets.map((own) => own.name);
}

// A face that looks straight at the eye has 44 px each way. A face at an angle is smaller than that, and so are the arrows around a
// face, which only lead to its neighbors: there a press counts for the nearest one
async function assertCubeTargets(label, page, viewer) {
  const cube = viewer.locator("#axesSvg");
  const look = () => cube.evaluate((el) => JSON.parse(el.ownerDocument.defaultView.fcadViewer.view()).link.match(/view=([a-z]+)/)?.[1] ?? "iso");
  const press = async (x, y) => {
    await page.touchscreen.tap(x, y);
    await page.waitForTimeout(330);
    return look();
  };
  const centers = () => cube.evaluate((el) => {
    const frame = el.ownerDocument.defaultView.frameElement?.getBoundingClientRect() ?? { left: 0, top: 0 };
    return [...el.querySelectorAll("[data-look]:not(.turn)")].map((face) => {
      const box = face.querySelector("path").getBoundingClientRect();
      return { look: face.dataset.look, x: frame.left + box.left + box.width / 2, y: frame.top + box.top + box.height / 2, width: box.width, height: box.height };
    }).filter((face) => face.width > 0);
  });
  for (const name of ["top", "front", "right"]) {
    await viewer.locator("#btnReset").evaluate((el) => el.click());
    await page.waitForTimeout(330);
    const seen = await centers();
    assert.deepEqual(seen.map((own) => own.look).sort(), ["front", "right", "top"], label);
    const own = seen.find((face) => face.look === name);
    assert.equal(await press(own.x, own.y), name, `${label}: a press in the middle of ${name}`);
    const [face, ...others] = await centers();
    assert.deepEqual([face.look, others], [name, []], `${label}: ${name} looks straight at the eye`);
    assert.ok(face.width >= 44 && face.height >= 44, `${label}: ${name} is only ${face.width.toFixed(1)}x${face.height.toFixed(1)}`);
    for (const [x, y] of [[-21, 0], [21, 0], [0, -21], [0, 21], [21, 21]]) {
      await cube.evaluate((el, target) => {
        el._faceHits = 0;
        el._onFaceHit = (ev) => {
          if (ev.target.closest("[data-look]:not(.turn)")?.dataset.look === target) el._faceHits += 1;
        };
        el.addEventListener("click", el._onFaceHit);
      }, name);
      const after = await press(face.x + x, face.y + y);
      const hits = await cube.evaluate((el) => {
        el.removeEventListener("click", el._onFaceHit);
        return el._faceHits;
      });
      assert.equal(hits, 1, `${label}: a press ${x}, ${y} px beside the middle of ${name} must hit the face`);
      assert.equal(after, name, `${label}: a press ${x}, ${y} px beside the middle of ${name}`);
    }
  }
  await viewer.locator("#btnReset").evaluate((el) => el.click());
  await page.waitForTimeout(330);
}

async function until(page, isTrue, arg) {
  const end = Date.now() + 30000;
  while (!(await page.evaluate(isTrue, arg))) {
    if (Date.now() > end) throw new Error(`still not true after 30 s: ${isTrue}`);
    await page.waitForTimeout(20);
  }
}

const notFound = [];
const server = createServer((req, res) => {
  const urlPath = new URL(req.url, "http://127.0.0.1").pathname;
  const clean = urlPath.replace(/^\/+/, "");
  const rel = urlPath.endsWith("/") ? `${clean}index.html` : clean;
  const full = resolve(SITE_DIR, normalize(rel));
  if (!full.startsWith(SITE_DIR + "/") && full !== SITE_DIR) {
    res.writeHead(403).end();
    return;
  }
  if (!existsSync(full) || !statSync(full).isFile()) {
    if (!isOptionalAbsentCadManifest(urlPath)) notFound.push(urlPath);
    res.writeHead(404).end();
    return;
  }
  const type = MIME[extname(full)] || "application/octet-stream";
  res.writeHead(200, { "Content-Type": type });
  res.end(readFileSync(full));
});

const browser = await chromium.launch({
  executablePath: findChromium(),
  args: [
    "--use-gl=angle",
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--ignore-gpu-blocklist",
  ],
});

try {
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const origin = `http://127.0.0.1:${server.address().port}`;

  for (const vp of VIEWPORTS) {
    const errors = [];
    const wasmRequests = [];
    const workerRequests = [];
    const context = await browser.newContext({
      viewport: { width: vp.width, height: vp.height },
      hasTouch: vp.hasTouch,
      isMobile: vp.isMobile,
    });
    context.on("request", (req) => {
      const url = req.url();
      if (url.includes("feruscad_model.wasm")) wasmRequests.push(url);
      if (url.includes("model-worker.js")) workerRequests.push(url);
      if (!url.startsWith(`${origin}/`) && !url.startsWith("data:") && !url.startsWith("blob:")) {
        errors.push(`external request: ${url}`);
      }
    });
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    // allow a single test-flagged refusal reply without altering normal WASM worker execution
    await page.addInitScript(() => {
      const RealWorker = window.Worker;
      window.modelWorkerCount = 0;
      window.Worker = class TestModelWorker extends RealWorker {
        constructor(...args) {
          super(...args);
          window.modelWorkerCount += 1;
        }

        postMessage(message, transfer) {
          if (window.__delayNextRebuildMs && message?.op === "preview") {
            const delay = window.__delayNextRebuildMs;
            window.__delayNextRebuildMs = 0;
            setTimeout(() => super.postMessage(message, transfer), delay);
            return;
          }
          if (
            window.__injectInternalErrorOnce &&
            message?.op === "preview" &&
            message?.request?.overrides?.width === "87mm"
          ) {
            window.__injectInternalErrorOnce = false;
            queueMicrotask(() => {
              this.onmessage?.({
                data: {
                  protocol: message.protocol,
                  id: message.id,
                  op: message.op,
                  error: "Failed to load showcase modeler WASM (500).",
                },
              });
            });
            return;
          }
          if (
            window.__injectRefusalOnce &&
            message?.op === "preview" &&
            message?.request?.overrides?.width === "89mm"
          ) {
            window.__injectRefusalOnce = false;
            queueMicrotask(() => {
              this.onmessage?.({
                data: {
                  protocol: message.protocol,
                  id: message.id,
                  op: message.op,
                  result: {
                    ok: false,
                    viewerHtml: "",
                    threemfBytes: new Uint8Array(0),
                    patchedSource: "",
                    summary: {
                      ok: false,
                      check_text: "refused: simulated refusal at width=89mm\n",
                      errors: ["simulated refusal at width=89mm"],
                      warnings: [],
                      parts: [],
                    },
                  },
                },
              });
            });
            return;
          }
          return super.postMessage(message, transfer);
        }
      };
    });
    page.on("console", (msg) => {
      if (msg.type() !== "error") return;
      if (isOptionalAbsentCadConsoleError(msg, origin)) return;
      errors.push(`console.error: ${msg.text()}`);
    });
    page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
    page.on("response", (res) => {
      if (res.status() < 400) return;
      if (res.status() === 404) {
        try {
          if (isOptionalAbsentCadManifest(new URL(res.url()).pathname)) return;
        } catch {}
      }
      errors.push(`HTTP ${res.status()} ${res.url()}`);
    });

    await page.goto(`${origin}/`, { waitUntil: "networkidle" });
    await assertCleanPublicCopy(page, `${vp.name}: initial homepage`);
    assert.equal(await page.getAttribute("#demo-view", "loading"), "lazy");
    assert.ok(await page.isVisible("#demo-params"), "stage 2 must render live parameter sliders");
    assert.deepEqual(wasmRequests, [], `${vp.name}: initial load must not fetch WASM`);
    assert.deepEqual(workerRequests, [], `${vp.name}: initial load must not spawn model worker`);

    // verify approved featured 4-model order (drawer-organizer first & selected) and More examples lineup
    const lineup = await page.evaluate(() => ({
      featured: [...document.querySelectorAll(".parts-tabs [data-demo]")].map((el) => el.dataset.demo),
      more: [...document.querySelectorAll(".more-pills [data-demo]")].map((el) => el.dataset.demo),
      pillHeight: Math.min(...Array.from(document.querySelectorAll(".more-pills button"), (el) => el.getBoundingClientRect().height)),
      renders: Array.from(document.querySelectorAll(".parts-tabs img"), (img) => [
        img.getAttribute("src"), img.naturalWidth, img.naturalHeight, img.getAttribute("width"), img.getAttribute("height"),
      ]),
      initialActive: document.querySelector("[data-demo][aria-selected=true]")?.dataset.demo,
    }));
    assert.deepEqual(lineup.featured, FEATURED_SLUGS, "featured lineup order mismatch");
    assert.deepEqual(lineup.more, MORE_SLUGS, "more examples lineup mismatch");
    assert.ok(lineup.pillHeight >= 44);
    assert.deepEqual(lineup.renders, FEATURED_SLUGS.map((slug) => [`demos/${slug}/render.webp`, 1600, 1152, "1600", "1152"]));
    assert.equal(lineup.initialActive, "drawer-organizer", "drawer-organizer should be active on load");

    for (const demo of DEMOS) {
      const tabSelector = `#d-${demo.slug}`;
      await page.click(tabSelector);
      await page.waitForFunction(
        (slug) => document.querySelector(`#d-${slug}`)?.getAttribute("aria-selected") === "true",
        demo.slug,
      );

      // wait for source, check results, and viewer iframe to finish loading for this demo
      await page.waitForFunction(
        (slug) => {
          const src = document.querySelector("#demo-source")?.textContent || "";
          const chk = document.querySelector("#demo-check")?.textContent || "";
          const cmd = document.querySelector("#demo-command")?.textContent || "";
          return cmd.includes(`${slug}.fcad`) && src.includes("fn build") && chk.includes("ok");
        },
        demo.slug,
      );

      // check downloads resolve and .3mf has valid ZIP magic PK\x03\x04
      const dl = await page.evaluate(() => ({
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        dl3mf: document.getElementById("demo-3mf").getAttribute("download"),
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
        dlFcad: document.getElementById("demo-get").getAttribute("download"),
      }));
      assert.equal(dl.dl3mf, `${demo.slug}.3mf`);
      assert.equal(dl.dlFcad, `${demo.slug}.fcad`);

      const res3mf = await context.request.get(new URL(dl.href3mf, `${origin}/`).href);
      assert.equal(res3mf.status(), 200, `${demo.slug} .3mf status`);
      const bytes3mf = await res3mf.body();
      assert.ok(bytes3mf.length > 500, `${demo.slug} .3mf too small (${bytes3mf.length})`);
      assert.deepEqual(
        [bytes3mf[0], bytes3mf[1], bytes3mf[2], bytes3mf[3]],
        [0x50, 0x4b, 0x03, 0x04],
        `${demo.slug} .3mf must start with ZIP magic PK\\x03\\x04`,
      );

      const resFcad = await context.request.get(new URL(dl.hrefFcad, `${origin}/`).href);
      assert.equal(resFcad.status(), 200, `${demo.slug} .fcad status`);
      const textFcad = await resFcad.text();
      assert.ok(textFcad.includes("fn build()"), `${demo.slug} .fcad missing fn build()`);

      // if verified multi-format CAD downloads are staged, verify menu opens and all listed files resolve
      if (existsSync(join(SITE_DIR, "demos", demo.slug, "downloads", "downloads.json"))) {
        await page.waitForFunction(
          () => {
            const menu = document.getElementById("demo-cad-menu");
            return menu && !menu.hidden && document.querySelectorAll("#demo-cad-list a").length > 0;
          },
        );
        const cadLinks = await page.evaluate(() =>
          [...document.querySelectorAll("#demo-cad-list a")].map((a) => ({
            href: a.getAttribute("href"),
            download: a.getAttribute("download"),
          }))
        );
        assert.ok(cadLinks.length >= 6, `${demo.slug} expected >=6 extra CAD downloads, got ${cadLinks.length}`);
        for (const item of cadLinks) {
          const resCad = await context.request.get(new URL(item.href, `${origin}/`).href);
          assert.equal(resCad.status(), 200, `${demo.slug} ${item.download} HTTP status`);
          const bytes = await resCad.body();
          assert.ok(bytes.length > 200, `${demo.slug} ${item.download} too small (${bytes.length})`);
          if (/\.(f3d|fcstd)$/i.test(item.download)) {
            assert.deepEqual(
              [bytes[0], bytes[1], bytes[2], bytes[3]],
              [0x50, 0x4b, 0x03, 0x04],
              `${demo.slug} ${item.download} must start with ZIP magic`,
            );
          }
        }
      }

      // check prompt transparency, material guidance, absence of internal status/testing filler, and exact Stage 2 parameter parity against model.fcad
      const meta = await page.evaluate((slug) => ({
        promptBadge: document.getElementById("demo-prompt-badge").textContent.trim(),
        prompt: document.getElementById("demo-prompt").textContent.trim(),
        hasTestBadge: document.getElementById("demo-test-badge") !== null,
        hasTestingRow: document.getElementById("demo-testing") !== null,
        cardsText: document.querySelector(".demo-cards")?.textContent.replace(/\s+/g, " ").trim() || "",
        filament: document.getElementById("demo-filament").textContent.trim(),
        orientation: document.getElementById("demo-orientation").textContent.trim(),
        constraints: document.getElementById("demo-constraints").textContent.trim(),
        inputs: window.FERUSCAD_SHOWCASE.getParameters(slug),
      }), demo.slug);
      assert.equal(meta.promptBadge, "Sample prompt");
      assert.ok(meta.prompt.length > 40, `${demo.slug} prompt too short`);
      assert.equal(meta.hasTestBadge, false, `${demo.slug}: #demo-test-badge status filler must be removed`);
      assert.equal(meta.hasTestingRow, false, `${demo.slug}: #demo-testing Physical testing block must be removed`);
      assertPublicPlaygroundCopy(meta.cardsText, `${vp.name} (${demo.slug}) demo cards`);
      assert.ok(meta.filament.length > 20, `${demo.slug} missing filament guidance`);
      assert.ok(meta.orientation.length > 20, `${demo.slug} missing orientation guidance`);
      assert.ok(meta.constraints.length > 20, `${demo.slug} missing material constraints`);

      const expectedInputs = parseFcadInputs(textFcad);
      assert.deepEqual(
        meta.inputs.filter((p) => p.kind !== "choice").map(({ name, kind, defaultValue, min, max, unit }) => ({
          name, kind, defaultValue, min, max, unit,
        })),
        expectedInputs,
        `${demo.slug} Stage 2 input metadata must match model.fcad declarations`,
      );

      assert.equal(await page.isVisible("#demo-assembly"), demo.slug === "plant-pot");
      if (["cable-organizer", "battery-tray", "plant-pot"].includes(demo.slug)) {
        const data = JSON.parse(readFileSync(join(SITE_DIR, "demos", demo.slug, "meta.json"), "utf8"));
        assert.equal(await page.textContent("#demo-about"), data.summary);
        assert.equal(meta.prompt, data.sample_prompt);
        assert.equal(meta.filament, data.print_guide.material);
        assert.equal(meta.constraints, data.print_guide.constraints);
        for (const instruction of Object.values(data.print_guide.orientation)) assert.ok(meta.orientation.includes(instruction));
        assert.equal(await page.textContent("#demo-assembly"), data.print_guide.assembly ?? "");
        assert.deepEqual(meta.inputs.map((p) => [p.name, p.label, p.defaultValue, p.step, p.choices]),
          data.sliders.map((p) => [p.name, p.label, p.default, p.step, p.choices]));
      }
      if (demo.slug === "battery-tray") {
        assert.match(textFcad, /input battery: Battery = \.AA\b/);
        const group = page.getByRole("group", { name: "Battery size" });
        const choices = await group.getByRole("button").evaluateAll((buttons) => buttons.map((b) => [
          b.value, b.textContent, b.getAttribute("aria-pressed"), b.getBoundingClientRect().height >= 44,
        ]));
        assert.deepEqual(choices, [
          ["AAA", "AAA", "false", true], ["AA", "AA", "true", true],
          ["C", "C", "false", true], ["Li18650", "18650", "false", true],
        ]);
        await group.getByRole("button", { name: "AA", exact: true }).click();
      }

      const readPlaygroundChromeText = async () =>
        page.evaluate(() => {
          const clone = document.getElementById("demo-workbench").cloneNode(true);
          for (const sel of ["#demo-editor", "#demo-source", "#demo-check", "#demo-command", "#playground-gutter"]) {
            clone.querySelector(sel)?.remove();
          }
          return clone.textContent.replace(/\s+/g, " ").trim();
        });

      // check rendered playground copy on initial idle state has no internal implementation jargon
      assertPublicPlaygroundCopy(await readPlaygroundChromeText(), `${vp.name} (${demo.slug}) idle`);
      const psGuideState = await page.evaluate(() => {
        const guide = document.getElementById("phone-stand-guide");
        const inline = document.getElementById("phone-stand-inline");
        const svg = guide?.querySelector("svg");
        const svgRect = svg?.getBoundingClientRect();
        return {
          guideHidden: guide?.hidden ?? true,
          inlineHidden: inline?.hidden ?? true,
          guideText: guide?.textContent.replace(/\s+/g, " ").trim() || "",
          inlineText: inline?.textContent.replace(/\s+/g, " ").trim() || "",
          boltTexts: [...document.querySelectorAll("[data-ps-bolt]")].map((el) => el.textContent.trim()),
          stepCount: guide?.querySelectorAll(".ps-step-list li").length ?? 0,
          svgWidth: svgRect?.width ?? 0,
          svgHeight: svgRect?.height ?? 0,
        };
      });
      if (demo.slug === "phone-stand") {
        assert.equal(psGuideState.guideHidden, false, `${vp.name}: #phone-stand-guide must be visible for phone-stand`);
        assert.equal(psGuideState.inlineHidden, false, `${vp.name}: #phone-stand-inline must be visible for phone-stand`);
        assert.equal(psGuideState.stepCount, 4, `${vp.name}: phone-stand assembly must have 4 steps`);
        assert.ok(psGuideState.svgWidth > 120 && psGuideState.svgHeight > 50, `${vp.name}: phone-stand SVG must render`);
        assert.ok(psGuideState.boltTexts.length >= 4 && psGuideState.boltTexts.every((t) => t === "M6 × 90 mm"),
          `${vp.name}: default 76mm phone-stand must display M6 × 90 mm, got ${JSON.stringify(psGuideState.boltTexts)}`);
        assert.match(psGuideState.guideText, /nylon-insert locknut/i);
        assert.match(psGuideState.guideText, /2× M6 outer flat washers/i);
        assert.match(psGuideState.guideText, /2× 0\.5 mm friction washers/i);
        assert.match(psGuideState.guideText, /preview pose only/i);
        assert.match(psGuideState.guideText, /clamping tension/i);
        assert.match(psGuideState.guideText, /holding torque has not been physically tested/i);
        assertPublicPlaygroundCopy(psGuideState.guideText, `${vp.name} phone-stand guide`);
        assertPublicPlaygroundCopy(psGuideState.inlineText, `${vp.name} phone-stand inline`);
      } else {
        assert.equal(psGuideState.guideHidden, true, `${vp.name}: #phone-stand-guide must be hidden on ${demo.slug}`);
        assert.equal(psGuideState.inlineHidden, true, `${vp.name}: #phone-stand-inline must be hidden on ${demo.slug}`);
      }
      const sliderDom = await page.evaluate(() => {
        const inputs = [...document.querySelectorAll("#demo-params input.param-range")];
        const reset = document.getElementById("playground-reset");
        const runBtn = document.getElementById("playground-run");
        const tabs = [...document.querySelectorAll("#demo-workbench [role=tab]")];
        return {
          customizeSelected: document.getElementById("customize-tab")?.getAttribute("aria-selected"),
          resetDisabled: reset?.disabled ?? null,
          resetHeight: reset?.getBoundingClientRect().height ?? 0,
          runHeight: runBtn?.getBoundingClientRect().height ?? 0,
          minTabHeight: Math.min(...tabs.map((t) => t.getBoundingClientRect().height)),
          statusState: document.getElementById("playground-status")?.dataset.state ?? "",
          statusText: document.getElementById("playground-status")?.textContent.trim() ?? "",
          statusBarVisible: document.getElementById("playground-status-bar")?.dataset.visible ?? "",
          progressActive: document.getElementById("playground-progress")?.dataset.active ?? "",
          aboutText: document.getElementById("demo-about")?.textContent.trim() ?? "",
          editorText: document.getElementById("demo-editor")?.value ?? "",
          gutterCount: document.querySelectorAll("#playground-gutter span").length,
          sliders: inputs.map((el) => ({
            name: el.dataset.param,
            min: Number(el.min),
            max: Number(el.max),
            value: Number(el.value),
            step: Number(el.step),
            hasLabel: Boolean(document.querySelector(`label[for="${el.id}"]`)),
            height: el.getBoundingClientRect().height,
          })),
        };
      });
      assert.equal(sliderDom.customizeSelected, "true", `${demo.slug} Customize tab must be selected`);
      assert.equal(sliderDom.resetDisabled, true, `${demo.slug} Reset to example must start disabled`);
      assert.equal(sliderDom.statusState, "idle", `${demo.slug} status must start idle`);
      assert.equal(sliderDom.statusText, "", `${demo.slug} idle status must not show control tutorial or timing filler`);
      assert.equal(sliderDom.statusBarVisible, "false", `${demo.slug} idle status bar must stay hidden`);
      assert.equal(sliderDom.progressActive, "false", `${demo.slug} idle progress bar must stay inactive`);
      if (demo.slug === "planetary-gearbox") {
        assert.equal(
          sliderDom.aboutText,
          "With the outer ring fixed, four turns of the center gear turn the carrier once.",
          "planetary-gearbox about copy must be a concise one-sentence description",
        );
      }
      assert.equal(sliderDom.editorText, textFcad, `${demo.slug} editor textarea must match model.fcad`);
      assert.equal(sliderDom.gutterCount, textFcad.split("\n").length, `${demo.slug} gutter line count mismatch`);
      assert.deepEqual(
        sliderDom.sliders.map(({ name, min, max, value }) => ({ name, min, max, defaultValue: value })),
        expectedInputs.map(({ name, min, max, defaultValue }) => ({ name, min, max, defaultValue })),
        `${demo.slug} rendered sliders must match model.fcad`,
      );
      for (const s of sliderDom.sliders) {
        assert.equal(s.hasLabel, true, `${demo.slug} slider ${s.name} missing associated <label>`);
        assert.ok(s.step > 0, `${demo.slug} slider ${s.name} step must be positive`);
        if (vp.isMobile) {
          assert.ok(s.height >= 44, `${demo.slug} mobile slider ${s.name} touch target too small (${s.height}px)`);
        }
      }
      if (vp.isMobile) {
        assert.ok(sliderDom.resetHeight >= 44, `${demo.slug} mobile Reset button touch target too small (${sliderDom.resetHeight}px)`);
        assert.ok(sliderDom.runHeight >= 44, `${demo.slug} mobile Run button touch target too small (${sliderDom.runHeight}px)`);
        assert.ok(sliderDom.minTabHeight >= 44, `${demo.slug} mobile workspace tab touch target too small (${sliderDom.minTabHeight}px)`);
      }

      if (demo.slug === "wall-bracket") {
        assert.match(meta.orientation, /perpendicular to the arm root/i);
        assert.match(meta.orientation, /weak direction/i);
      }
      if (demo.slug === "sensor-enclosure") {
        assert.match(meta.constraints, /0\.3 mm/i);
        assert.match(meta.constraints, /fit test/i);
        assert.match(meta.filament, /PETG/i);
      }

      // Checks tab: compact user-facing summary with raw output collapsed behind "Show technical details"
      const checkSummary = await page.evaluate(() => {
        const details = document.getElementById("demo-check-details");
        const summaryBtn = details?.querySelector("summary")?.textContent.trim() || "";
        const summaryText = document.getElementById("demo-check-summary")?.textContent.replace(/\s+/g, " ").trim() || "";
        const badgeText = document.querySelector("#demo-check-summary .check-badge")?.textContent.trim() || "";
        const facts = [...document.querySelectorAll("#demo-check-summary .check-facts li")].map((li) => li.textContent.trim());
        const partsText = [...document.querySelectorAll("#demo-check-summary .check-parts li")].map((li) => li.textContent.replace(/\s+/g, " ").trim());
        return {
          detailsOpen: details?.open ?? true,
          summaryBtn,
          summaryText,
          badgeText,
          facts,
          partsText,
        };
      });
      assertPublicPlaygroundCopy(await page.textContent("#demo-check"), `${vp.name} ${demo.slug} technical details`);
      assert.equal(checkSummary.detailsOpen, false, `${demo.slug}: technical check details must start collapsed`);
      assert.equal(checkSummary.summaryBtn, "Show technical details");
      assert.match(checkSummary.badgeText, /\d+ geometry checks passed/i);
      assert.ok(!/\[evidence:|holds\s+closed:|digest\s+[0-9a-f]{16}/i.test(checkSummary.summaryText),
        `${demo.slug}: raw check log leaked into user-facing Checks summary: ${checkSummary.summaryText}`);
      assertPublicPlaygroundCopy(checkSummary.summaryText, `${vp.name} (${demo.slug}) checks summary`);
      assert.ok(checkSummary.facts.includes("No open edges or flat triangles"), `${demo.slug}: missing measured closed-edges fact`);
      if (demo.slug === "drawer-organizer") {
        assert.ok(checkSummary.partsText.some((p) => p.includes("140 × 100 × 40 mm")), "drawer-organizer dimensions missing");
        assert.ok(checkSummary.facts.includes("One solid piece"), "drawer-organizer should report One solid piece");
      } else if (demo.slug === "phone-stand") {
        assert.ok(checkSummary.partsText.some((p) => p.includes("base") && p.includes("76 × 118 × 18 mm")));
        assert.ok(checkSummary.partsText.some((p) => p.includes("arm") && p.includes("59 × 100 × 12 mm")));
        assert.ok(checkSummary.facts.some((f) => f.includes("Moving clearance: 0.3 mm")));
      } else if (demo.slug === "barrel-hinge") {
        assert.ok(checkSummary.facts.includes("2 separate interlocked bodies"));
        assert.ok(checkSummary.facts.some((f) => f.includes("Internal gap between bodies: 0.35 mm")));
      } else if (demo.slug === "sensor-enclosure") {
        assert.ok(checkSummary.facts.some((f) => f.includes("Part clearance: 0.3 mm")));
      }
      if (demo.slug === "drawer-organizer") {
        await page.click("#check-tab");
        if (SCREENSHOT_DIR) {
          await page.locator("#demo-workbench").scrollIntoViewIfNeeded();
          await page.screenshot({ path: join(SCREENSHOT_DIR, `${vp.name}-checks-summary.png`), fullPage: false });
        }
        await page.click("#demo-check-details > summary");
        assert.equal(await page.evaluate(() => document.getElementById("demo-check-details").open), true,
          `${vp.name}: clicking Show technical details must expand raw check output`);
        await page.click("#demo-check-details > summary");
        await page.click("#customize-tab");
      }

      // wait for viewer iframe URL, WebGL startup, and human-readable top-left model dropdown
      await page.waitForFunction(
        (slug) => {
          const frame = document.getElementById("demo-view");
          try {
            const doc = frame.contentDocument;
            if (!doc || doc.readyState !== "complete") return false;
            return frame.contentWindow.location.pathname.endsWith(`/demos/${slug}/viewer.html`) &&
              !!doc.getElementById("controls") &&
              !!doc.getElementById("fcad-model-select");
          } catch {
            return false;
          }
        },
        demo.slug,
      );

      const pickerCheck = await page.evaluate(() => {
        const frame = document.getElementById("demo-view");
        const doc = frame.contentDocument;
        const win = frame.contentWindow;
        const select = doc.getElementById("fcad-model-select");
        const rawTitle = doc.getElementById("title");
        const titleCard = doc.querySelector(".hud.top-left .title-card");
        const topRight = doc.querySelector(".hud.top-right");
        const modeBar = doc.getElementById("modeBar");
        const rectOf = (el) => {
          if (!el) return null;
          const r = el.getBoundingClientRect();
          return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height };
        };
        const overlaps = (a, b) => {
          if (!a || !b || a.width <= 0 || b.width <= 0) return false;
          return a.left < b.right - 1 && a.right > b.left + 1 && a.top < b.bottom - 1 && a.bottom > b.top + 1;
        };
        const tRect = rectOf(titleCard);
        const rRect = rectOf(topRight);
        const mRect = modeBar && win.getComputedStyle(modeBar).display !== "none" ? rectOf(modeBar) : null;
        return {
          rawTitleHidden: win.getComputedStyle(rawTitle).display === "none",
          selectedValue: select.value,
          selectedText: select.options[select.selectedIndex]?.textContent.trim() || "",
          groups: Array.from(select.querySelectorAll("optgroup"), (group) => Array.from(group.children, (o) => o.value)),
          optionValues: [...select.options].map((o) => o.value),
          optionLabels: [...select.options].map((o) => o.textContent.trim()),
          fontSize: parseFloat(win.getComputedStyle(select).fontSize),
          titleOverlapsRight: overlaps(tRect, rRect),
          titleOverlapsMode: overlaps(tRect, mRect),
          modeOverlapsRight: overlaps(mRect, rRect),
        };
      });
      assert.equal(pickerCheck.rawTitleHidden, true, `${vp.name} (${demo.slug}): raw slug #title must be hidden`);
      assert.equal(pickerCheck.selectedValue, demo.slug, `${vp.name} (${demo.slug}): dropdown value mismatch`);
      assert.equal(pickerCheck.selectedText, EXPECTED_TITLES[demo.slug], `${vp.name} (${demo.slug}): dropdown label must be human-readable`);
      assert.deepEqual(pickerCheck.groups, [FEATURED_SLUGS, MORE_SLUGS]);
      assert.deepEqual(pickerCheck.optionValues, DEMOS.map((d) => d.slug), `${vp.name}: dropdown must include all 10 models`);
      assert.ok(pickerCheck.optionLabels.every((lbl, idx) => lbl === EXPECTED_TITLES[pickerCheck.optionValues[idx]]),
        `${vp.name}: dropdown labels must all be human-readable`);
      if (vp.isMobile) {
        assert.ok(pickerCheck.fontSize >= 16, `${vp.name} (${demo.slug}): mobile dropdown font-size must be >= 16px, got ${pickerCheck.fontSize}`);
      }
      assert.equal(pickerCheck.titleOverlapsRight, false, `${vp.name} (${demo.slug}): title-card overlaps top-right HUD`);
      assert.equal(pickerCheck.titleOverlapsMode, false, `${vp.name} (${demo.slug}): title-card overlaps modeBar`);
      assert.equal(pickerCheck.modeOverlapsRight, false, `${vp.name} (${demo.slug}): modeBar overlaps top-right HUD`);
      assertPublicPlaygroundCopy(pickerCheck.optionLabels.join(" "), `${vp.name} viewer dropdown`);

      // on touch viewports verify tap-to-rotate shield behavior
      if (vp.hasTouch) {
        const shield = page.locator(".stage .shield");
        await shield.waitFor({ state: "visible" });
        await shield.click();
        await shield.waitFor({ state: "hidden" });
      }

      const viewer = page.frameLocator("#demo-view");
      const fallbackShown = await viewer.locator("#fallback").evaluate((el) => el.classList.contains("show"));
      assert.equal(fallbackShown, false, `${demo.slug} WebGL fallback unexpectedly shown`);

      // verify motion playback controls on moving demos
      assert.equal(await viewer.locator("#controls").isVisible(), false, `${demo.slug} has no controls open at first`);
      await showTools(viewer);
      assert.equal(await viewer.locator("#btnMotion").isVisible(), demo.moving, `${demo.slug} #btnMotion visibility mismatch`);
      assert.equal(await viewer.locator("#btnLegend").isVisible(), demo.multiPart, `${demo.slug} #btnLegend visibility mismatch`);
      if (demo.moving) {
        assert.equal(await viewer.locator("#playVal").textContent(), "Assembled");
        const restPlayValue = await viewer.locator("#playRange").inputValue();
        const scrubTarget = restPlayValue === "500" ? "750" : "500";
        await viewer.locator("#btnMotion").click();
        assert.equal(await viewer.locator("#playGroup").isVisible(), true, `${demo.slug} Play must open its controls`);
        assert.equal(await viewer.locator("#btnPlay").textContent(), "Pause");
        await page.waitForTimeout(250);
        const playingVal = await viewer.locator("#playVal").textContent();
        assert.notEqual(playingVal, "Assembled", `${demo.slug} playback should advance`);

        // scrub playRange away from its assembled position and verify update
        await viewer.locator("#playRange").evaluate((el, target) => {
          el.value = target;
          el.dispatchEvent(new Event("input", { bubbles: true }));
        }, scrubTarget);
        assert.equal(await viewer.locator("#btnPlay").textContent(), "Play");
        const scrubbedVal = await viewer.locator("#playVal").textContent();
        assert.notEqual(scrubbedVal, "Assembled", `${demo.slug} scrub should update playVal`);

        // reset playback cleanly back to Assembled / restPlayValue
        await viewer.locator("#btnRewind").click();
        assert.equal(await viewer.locator("#playVal").textContent(), "Assembled");
        assert.equal(await viewer.locator("#playRange").inputValue(), restPlayValue);
      }

      // verify explode + explicit Reassemble button on multi-part demos
      await showTools(viewer);
      assert.equal(await viewer.locator("#btnExplode").isVisible(), demo.multiPart, `${demo.slug} #btnExplode visibility mismatch`);
      if (demo.multiPart) {
        await viewer.locator("#btnExplode").click();
        assert.equal(await viewer.locator("#explodeGroup").isVisible(), true, `${demo.slug} Explode must open its slider`);
        assert.equal(await viewer.locator("#explodeVal").textContent(), "60%");
        assert.equal(await viewer.locator("#btnAssemble").textContent(), "Reassemble");
        await viewer.locator("#btnAssemble").click();
        assert.equal(await viewer.locator("#explodeVal").textContent(), "0%");
        assert.equal(await viewer.locator("#btnAssemble").isDisabled(), true);

        await viewer.locator("#explodeRange").evaluate((el) => {
          el.value = "65";
          el.dispatchEvent(new Event("input", { bubbles: true }));
        });
        assert.equal(await viewer.locator("#explodeVal").textContent(), "65%");
        assert.equal(await viewer.locator("#btnAssemble").isDisabled(), false);

        // trigger via keyboard focus and confirm focus shifts to #explodeRange instead of body
        await viewer.locator("#btnAssemble").focus();
        await page.keyboard.press("Enter");
        assert.equal(await viewer.locator("#explodeVal").textContent(), "0%");
        assert.equal(await viewer.locator("#explodeRange").inputValue(), "0");
        assert.equal(await viewer.locator("#btnAssemble").isDisabled(), true);
        const activeId = await page.evaluate(() => document.getElementById("demo-view").contentDocument.activeElement?.id);
        assert.equal(activeId, "explodeRange", `${demo.slug} focus should move to explodeRange when Reassemble disables`);

        // wait for debounced hash write and confirm explode is cleared from hash
        await page.waitForTimeout(260);
        const hash = await page.evaluate(() => document.getElementById("demo-view").contentWindow.location.hash);
        assert.ok(!hash.includes("explode="), `${demo.slug} hash still contains explode=: ${hash}`);

        // combined motion + explode -> Reassemble + postMessage checks on moving demos
        if (demo.moving) {
          const restPlayValue = await viewer.locator("#playRange").inputValue();
          const scrubA = restPlayValue === "600" ? "800" : "600";
          const scrubB = restPlayValue === "400" ? "200" : "400";
          // scrub track + explode to 65% -> click Reassemble -> BOTH reset to assembled
          await viewer.locator("#playRange").evaluate((el, target) => {
            el.value = target;
            el.dispatchEvent(new Event("input", { bubbles: true }));
          }, scrubA);
          await viewer.locator("#explodeRange").evaluate((el) => {
            el.value = "65";
            el.dispatchEvent(new Event("input", { bubbles: true }));
          });
          assert.equal(await viewer.locator("#btnAssemble").isDisabled(), false);
          await viewer.locator("#btnAssemble").click();
          assert.equal(await viewer.locator("#explodeVal").textContent(), "0%");
          assert.equal(await viewer.locator("#explodeRange").inputValue(), "0");
          assert.equal(await viewer.locator("#playVal").textContent(), "Assembled");
          assert.equal(await viewer.locator("#playRange").inputValue(), restPlayValue);
          assert.equal(await viewer.locator("#btnAssemble").isDisabled(), true);

          // same-origin postMessage explode clamping & full assemble reset
          const waitViewerExplode = (want) =>
            page.waitForFunction(
              (expected) => document.getElementById("demo-view").contentDocument?.getElementById("explodeVal")?.textContent === expected,
              want,
            );
          await page.evaluate(() => {
            const win = document.getElementById("demo-view").contentWindow;
            win.postMessage({ type: "fcad:viewer", action: "explode", percent: 250 }, window.location.origin);
          });
          await waitViewerExplode("100%");
          assert.equal(await viewer.locator("#explodeVal").textContent(), "100%");
          await page.evaluate(() => {
            const win = document.getElementById("demo-view").contentWindow;
            win.postMessage({ type: "fcad:viewer", action: "explode", percent: 0.2 }, window.location.origin);
          });
          await waitViewerExplode("0%");
          assert.equal(await viewer.locator("#explodeVal").textContent(), "0%");
          assert.equal(await viewer.locator("#explodeRange").inputValue(), "0");
          assert.equal(await viewer.locator("#btnAssemble").isDisabled(), true);

          await page.evaluate(() => {
            const win = document.getElementById("demo-view").contentWindow;
            win.postMessage({ type: "fcad:viewer", action: "explode", percent: 0.6 }, window.location.origin);
          });
          await waitViewerExplode("1%");
          assert.equal(await viewer.locator("#explodeVal").textContent(), "1%");
          assert.equal(await viewer.locator("#explodeRange").inputValue(), "1");
          assert.equal(await viewer.locator("#btnAssemble").isDisabled(), false);

          await page.evaluate(() => {
            const win = document.getElementById("demo-view").contentWindow;
            win.postMessage({ type: "fcad:viewer", action: "explode", percent: -25 }, window.location.origin);
          });
          await waitViewerExplode("0%");
          assert.equal(await viewer.locator("#explodeVal").textContent(), "0%");

          // postMessage assemble resets BOTH active track and explode
          await viewer.locator("#playRange").evaluate((el, target) => {
            el.value = target;
            el.dispatchEvent(new Event("input", { bubbles: true }));
          }, scrubB);
          await page.evaluate(() => {
            const win = document.getElementById("demo-view").contentWindow;
            win.postMessage({ type: "fcad:viewer", action: "explode", percent: 50 }, window.location.origin);
          });
          await waitViewerExplode("50%");
          assert.equal(await viewer.locator("#explodeVal").textContent(), "50%");
          assert.notEqual(await viewer.locator("#playVal").textContent(), "Assembled");
          await page.evaluate(() => {
            const win = document.getElementById("demo-view").contentWindow;
            win.postMessage({ type: "fcad:viewer", action: "assemble" }, window.location.origin);
          });
          await waitViewerExplode("0%");
          assert.equal(await viewer.locator("#explodeVal").textContent(), "0%");
          assert.equal(await viewer.locator("#playVal").textContent(), "Assembled");
          assert.equal(await viewer.locator("#playRange").inputValue(), restPlayValue);
          assert.equal(await viewer.locator("#btnAssemble").isDisabled(), true);
        }
      }

      // check rendered public copy on this demo tab (including CAD note, assembly guide & print guide)
      await assertCleanPublicCopy(page, `${vp.name}: demo ${demo.slug}`);

      // check zero horizontal overflow on current viewport
      const overflow = await page.evaluate(() => ({
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
      }));
      assert.ok(
        overflow.scrollWidth <= overflow.innerWidth,
        `${vp.name} (${demo.slug}) horizontal overflow: ${overflow.scrollWidth} > ${overflow.innerWidth}`,
      );

      if (SCREENSHOT_DIR && (FEATURED_SLUGS.includes(demo.slug) || demo.slug === "phone-stand")) {
        await viewer.locator("#controls").evaluate((controls) => { controls.scrollLeft = 0; });
        const capture = async (selector, name) => {
          await page.locator(selector).evaluate((el) => el.scrollIntoView({ block: "start" }));
          await page.screenshot({ path: join(SCREENSHOT_DIR, `${vp.name}-${name}.png`), animations: "disabled" });
        };
        if (demo.slug === "drawer-organizer") await capture(".demo-picker", "lineup");
        await capture(vp.isMobile ? ".bench" : "#demo-about", demo.slug);
        if (demo.slug === "battery-tray") {
          await page.emulateMedia({ colorScheme: "dark" });
          await capture(".bench", "battery-dark");
          await page.emulateMedia({ colorScheme: "light" });
        }
        if (demo.slug === "phone-stand") await capture("#phone-stand-guide", "phone-stand-guide");
      }
    }

    // verify top-left viewer dropdown switches all 10 models IN PLACE without scrolling back up and syncs page UI
    await page.locator(".bench").scrollIntoViewIfNeeded();
    const scrollBeforeDropdown = await page.evaluate(() => window.scrollY);
    for (const { slug: targetSlug } of DEMOS) {
      await page.waitForFunction(() => !!document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select"));
      await page.evaluate((slug) => {
        const select = document.getElementById("demo-view").contentDocument.getElementById("fcad-model-select");
        select.value = slug;
        select.dispatchEvent(new Event("change", { bubbles: true }));
      }, targetSlug);
      await page.waitForFunction(
        (slug) => {
          const frame = document.getElementById("demo-view");
          const tab = document.getElementById(`d-${slug}`);
          const cmd = document.getElementById("demo-command")?.textContent || "";
          const doc = frame.contentDocument;
          const picker = doc?.getElementById("fcad-model-select");
          return tab?.getAttribute("aria-selected") === "true" &&
            cmd.includes(`${slug}.fcad`) &&
            frame.contentWindow.location.pathname.endsWith(`/demos/${slug}/viewer.html`) &&
            picker?.value === slug;
        },
        targetSlug,
      );
      const inPlace = await page.evaluate((slug) => ({
        scrollY: window.scrollY,
        activeSlug: window.FERUSCAD_SHOWCASE.getActiveSlug(),
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        guideHidden: document.getElementById("phone-stand-guide").hidden,
        params: Array.from(document.querySelectorAll("#demo-params .param-field"), (field) => field.dataset.param),
        expectedParams: window.FERUSCAD_SHOWCASE.getParameters(slug).map((p) => p.name),
        editor: document.getElementById("demo-editor").value,
        checks: document.getElementById("demo-check").textContent,
        filament: document.getElementById("demo-filament").textContent,
        expectedFilament: window.FERUSCAD_SHOWCASE.parts[slug].guide.filament,
      }), targetSlug);
      assert.equal(inPlace.activeSlug, targetSlug);
      assert.equal(inPlace.href3mf, `demos/${targetSlug}/${targetSlug}.3mf`);
      assert.equal(inPlace.guideHidden, targetSlug !== "phone-stand");
      assert.deepEqual(inPlace.params, inPlace.expectedParams);
      assert.equal(inPlace.editor, readFileSync(join(SITE_DIR, "demos", targetSlug, "model.fcad"), "utf8"));
      assert.equal(inPlace.checks.trim(), readFileSync(join(SITE_DIR, "demos", targetSlug, "check.txt"), "utf8").replace(/^ok, checked in .*$/gm, "ok").trim());
      assert.equal(inPlace.filament, inPlace.expectedFilament);
      await page.evaluate(() => {
        const editor = document.getElementById("demo-editor");
        editor.value += "\n";
        editor.dispatchEvent(new Event("input", { bubbles: true }));
      });
      assert.equal(await page.textContent("#playground-status"), "Run to apply edits");
      await assertCleanPublicCopy(page, `${vp.name} ${targetSlug} edited`);
      await page.evaluate(() => document.getElementById("playground-reset").click());
      assert.equal(await page.inputValue("#demo-editor"), inPlace.editor);
      assert.ok(
        Math.abs(inPlace.scrollY - scrollBeforeDropdown) < 120,
        `${vp.name}: viewer dropdown switch to ${targetSlug} jumped scroll (${scrollBeforeDropdown} -> ${inPlace.scrollY})`,
      );
    }

    // verify phone-stand dynamic M6 bolt length calculation across all 4 width brackets (without spawning WASM on blur/input before debounce!)
    await page.click("#d-phone-stand");
    await page.waitForFunction(() => document.getElementById("d-phone-stand")?.getAttribute("aria-selected") === "true");
    for (const [width, expectedBolt] of [["68", "M6 × 80 mm"], ["76", "M6 × 90 mm"], ["84", "M6 × 100 mm"], ["90", "M6 × 110 mm"], ["76", "M6 × 90 mm"]]) {
      await page.locator('#demo-params input[data-param="width"]').evaluate((el, val) => {
        el.value = val;
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }, width);
      const bolts = await page.evaluate(() => [...document.querySelectorAll("[data-ps-bolt]")].map((el) => el.textContent.trim()));
      assert.ok(bolts.every((t) => t === expectedBolt), `${vp.name}: width=${width}mm expected ${expectedBolt}, got ${JSON.stringify(bolts)}`);
    }
    assert.deepEqual(wasmRequests, [], `${vp.name}: returning phone-stand width to 76mm before debounce must not fetch WASM`);

    const readWorkbenchUiText = async () =>
      page.evaluate(() => {
        const clone = document.getElementById("demo-workbench").cloneNode(true);
        for (const sel of ["#demo-editor", "#demo-source", "#demo-check", "#demo-command", "#playground-gutter"]) {
          clone.querySelector(sel)?.remove();
        }
        return clone.textContent.replace(/\s+/g, " ").trim();
      });

    // switching between Customize / Code / Checks tabs must keep zero horizontal overflow and zero WASM
    for (const tabId of ["code-tab", "check-tab", "customize-tab"]) {
      await page.click(`#${tabId}`);
      const tabState = await page.evaluate((id) => ({
        selected: document.getElementById(id)?.getAttribute("aria-selected"),
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
      }), tabId);
      assert.equal(tabState.selected, "true", `${vp.name}: #${tabId} should select`);
      assert.ok(tabState.scrollWidth <= tabState.innerWidth, `${vp.name}: #${tabId} overflow`);
      assertPublicPlaygroundCopy(await readWorkbenchUiText(), `${vp.name} tab #${tabId}`);
    }

    // switching through all 10 demos and workspace tabs must not fetch WASM or instantiate the worker
    assert.deepEqual(wasmRequests, [], `${vp.name}: tab switching must not fetch WASM`);
    assert.deepEqual(workerRequests, [], `${vp.name}: tab switching must not spawn model worker`);
    assert.equal(await page.evaluate(() => window.modelWorkerCount), 0);

    // planetary-gearbox input drag updates readout live, disables stale default downloads & hides CAD menu immediately without spawning WASM
    await page.click("#d-planetary-gearbox");
    await page.waitForFunction(() => document.querySelector("#d-planetary-gearbox")?.getAttribute("aria-selected") === "true");
    const hasGearboxCadManifest = existsSync(join(SITE_DIR, "demos", "planetary-gearbox", "downloads", "downloads.json"));
    if (hasGearboxCadManifest) {
      await page.waitForFunction(
        () => !document.getElementById("demo-cad-menu").hidden && document.querySelectorAll("#demo-cad-list a").length >= 6,
      );
    }
    await page.locator('#demo-params input[data-param="thickness"]').evaluate((el) => {
      el.value = "10";
      el.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const gearboxPending = await page.evaluate(() => {
      const link3mf = document.getElementById("demo-3mf");
      const linkFcad = document.getElementById("demo-get");
      const ev = new MouseEvent("click", { bubbles: true, cancelable: true });
      link3mf.dispatchEvent(ev);
      return {
        readout: document.querySelector('#demo-params .param-field[data-param="thickness"] .param-value').textContent,
        statusState: document.getElementById("playground-status").dataset.state,
        statusText: document.getElementById("playground-status").textContent.trim(),
        statusBarVisible: document.getElementById("playground-status-bar").dataset.visible,
        progressActive: document.getElementById("playground-progress").dataset.active,
        ariaBusy: document.getElementById("demo-workbench").getAttribute("aria-busy"),
        disabled3mf: link3mf.getAttribute("aria-disabled"),
        disabledFcad: linkFcad.getAttribute("aria-disabled"),
        clickBlocked: ev.defaultPrevented,
        cadHidden: document.getElementById("demo-cad-menu").hidden,
        cadListCount: document.querySelectorAll("#demo-cad-list a").length,
      };
    });
    assert.equal(gearboxPending.readout, "10 mm", `${vp.name}: planetary-gearbox readout should update live on input`);
    assert.equal(gearboxPending.statusState, "idle", `${vp.name}: planetary-gearbox status must stay hidden while dragging`);
    assert.equal(gearboxPending.statusText, "", `${vp.name}: planetary-gearbox must not show Release to update while dragging`);
    assert.equal(gearboxPending.statusBarVisible, "false", `${vp.name}: status bar must stay hidden while dragging without real work`);
    assert.equal(gearboxPending.progressActive, "false", `${vp.name}: progress bar must stay inactive while dragging without real work`);
    assertPublicPlaygroundCopy(await readWorkbenchUiText(), `${vp.name} planetary-gearbox dragging`);
    assert.equal(gearboxPending.ariaBusy, "false");
    assert.equal(gearboxPending.disabled3mf, "true", `${vp.name}: default .3mf must be disabled while slider diverges`);
    assert.equal(gearboxPending.disabledFcad, "true", `${vp.name}: default .fcad must be disabled while slider diverges`);
    assert.equal(gearboxPending.clickBlocked, true, `${vp.name}: clicking disabled download must be prevented`);
    assert.equal(gearboxPending.cadHidden, true, `${vp.name}: default #demo-cad-menu must hide while slider diverges`);
    assert.equal(gearboxPending.cadListCount, 0);
    assert.deepEqual(wasmRequests, [], `${vp.name}: planetary-gearbox input must not spawn WASM before release`);

    // dragging planetary-gearbox back to default (8mm) restores downloads & CAD menu cleanly without clicking Reset
    await page.locator('#demo-params input[data-param="thickness"]').evaluate((el) => {
      el.value = "8";
      el.dispatchEvent(new Event("input", { bubbles: true }));
    });
    if (hasGearboxCadManifest) {
      await page.waitForFunction(
        () => !document.getElementById("demo-cad-menu").hidden && document.querySelectorAll("#demo-cad-list a").length >= 6,
      );
    }
    const gearboxRestored = await page.evaluate(() => ({
      statusState: document.getElementById("playground-status").dataset.state,
      resetDisabled: document.getElementById("playground-reset").disabled,
      disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
      disabledFcad: document.getElementById("demo-get").getAttribute("aria-disabled"),
      cadHidden: document.getElementById("demo-cad-menu").hidden,
    }));
    assert.equal(gearboxRestored.statusState, "idle");
    assert.equal(gearboxRestored.resetDisabled, true);
    assert.equal(gearboxRestored.disabled3mf, null, `${vp.name}: returning to default must re-enable .3mf`);
    assert.equal(gearboxRestored.disabledFcad, null, `${vp.name}: returning to default must re-enable .fcad`);
    if (hasGearboxCadManifest) {
      assert.equal(gearboxRestored.cadHidden, false, `${vp.name}: returning to default must restore #demo-cad-menu`);
    }
    assert.deepEqual(wasmRequests, [], `${vp.name}: returning planetary-gearbox to default must not spawn WASM`);

    // typing in Code marks dirty, disables stale downloads, hides CAD menu, and editing back restores defaults with zero WASM
    await page.click("#code-tab");
    const gearboxOrigCode = await page.locator("#demo-editor").inputValue();
    await page.locator("#demo-editor").evaluate((el, orig) => {
      el.value = `// dirty edit\n${orig}`;
      el.dispatchEvent(new Event("input", { bubbles: true }));
    }, gearboxOrigCode);
    const dirtyCheck = await page.evaluate(() => ({
      statusState: document.getElementById("playground-status").dataset.state,
      statusText: document.getElementById("playground-status").textContent,
      resetDisabled: document.getElementById("playground-reset").disabled,
      disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
      disabledFcad: document.getElementById("demo-get").getAttribute("aria-disabled"),
      cadHidden: document.getElementById("demo-cad-menu").hidden,
      highlightHasComment: (document.getElementById("demo-source")?.textContent || "").includes("// dirty edit"),
    }));
    assert.equal(dirtyCheck.statusState, "dirty");
    assert.match(dirtyCheck.statusText, /Run to apply edits/i);
    assertPublicPlaygroundCopy(await readWorkbenchUiText(), `${vp.name} dirty state`);
    assert.equal(dirtyCheck.resetDisabled, false);
    assert.equal(dirtyCheck.disabled3mf, "true", "dirty code edits must immediately disable .3mf");
    assert.equal(dirtyCheck.disabledFcad, "true", "dirty code edits must immediately disable .fcad");
    assert.equal(dirtyCheck.cadHidden, true, "dirty code edits must immediately hide #demo-cad-menu");
    assert.equal(dirtyCheck.highlightHasComment, true, "syntax highlight layer must stay synchronized with editor");

    // undoing dirty code back to exact original restores downloads & CAD menu with zero WASM
    await page.locator("#demo-editor").evaluate((el, orig) => {
      el.value = orig;
      el.dispatchEvent(new Event("input", { bubbles: true }));
    }, gearboxOrigCode);
    if (hasGearboxCadManifest) {
      await page.waitForFunction(
        () => !document.getElementById("demo-cad-menu").hidden && document.querySelectorAll("#demo-cad-list a").length >= 6,
      );
    }
    assert.equal(await page.locator("#playground-status").getAttribute("data-state"), "idle");
    assert.equal(await page.locator("#playground-reset").isDisabled(), true);
    assert.equal(await page.getAttribute("#demo-3mf", "aria-disabled"), null);
    assert.deepEqual(wasmRequests, [], `${vp.name}: editing and undoing code without Run must not fetch WASM`);
    await page.click("#customize-tab");

    // live WASM slider rebuild tests (requires staged feruscad_model.wasm.gz)
    if (existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"))) {
      const readBlobBytes = async (href) => {
        const arr = await page.evaluate(async (url) => {
          const res = await fetch(url);
          return [...new Uint8Array(await res.arrayBuffer())];
        }, href);
        return Buffer.from(arr);
      };
      const readBlobText = async (href) =>
        page.evaluate(async (url) => (await fetch(url)).text(), href);

      // 1) drawer-organizer live rebuild: width=200mm, cols=4
      await page.click("#d-drawer-organizer");
      await page.waitForFunction(
        () => document.querySelector("#d-drawer-organizer")?.getAttribute("aria-selected") === "true" &&
          (document.getElementById("demo-source")?.textContent || "").includes("input width: Length = 140mm"),
      );
      const hasTrayCadManifest = existsSync(join(SITE_DIR, "demos", "drawer-organizer", "downloads", "downloads.json"));
      if (hasTrayCadManifest) {
        await page.waitForFunction(
          () => !document.getElementById("demo-cad-menu").hidden && document.querySelectorAll("#demo-cad-list a").length >= 6,
        );
      }
      const staticTray3mf = readFileSync(join(SITE_DIR, "demos", "drawer-organizer", "drawer-organizer.3mf"));

      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "200";
        el.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await page.locator('#demo-params input[data-param="cols"]').evaluate((el) => {
        el.value = "4";
        el.dispatchEvent(new Event("input", { bubbles: true }));
      });

      // while debouncing before real work starts, status bar stays hidden and downloads disable immediately
      const trayPending = await page.evaluate(() => ({
        statusState: document.getElementById("playground-status").dataset.state,
        statusText: document.getElementById("playground-status").textContent.trim(),
        statusBarVisible: document.getElementById("playground-status-bar").dataset.visible,
        progressActive: document.getElementById("playground-progress").dataset.active,
        ariaBusy: document.getElementById("demo-workbench").getAttribute("aria-busy"),
        disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
        disabledFcad: document.getElementById("demo-get").getAttribute("aria-disabled"),
        cadHidden: document.getElementById("demo-cad-menu").hidden,
        cadListCount: document.querySelectorAll("#demo-cad-list a").length,
      }));
      assert.equal(trayPending.statusState, "idle");
      assert.equal(trayPending.statusText, "");
      assert.equal(trayPending.statusBarVisible, "false");
      assert.equal(trayPending.progressActive, "false");
      assertPublicPlaygroundCopy(await readWorkbenchUiText(), `${vp.name} debouncing drag state`);
      assert.equal(trayPending.ariaBusy, "false");
      assert.equal(trayPending.disabled3mf, "true", "downloads must disable immediately while custom rebuild is pending");
      assert.equal(trayPending.disabledFcad, "true");
      assert.equal(trayPending.cadHidden, true, "#demo-cad-menu must hide immediately while custom rebuild is pending");
      assert.equal(trayPending.cadListCount, 0);

      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );

      assert.equal(wasmRequests.length, 1, `${vp.name}: WASM should be fetched lazily exactly once`);
      assert.equal(workerRequests.length, 1, `${vp.name}: worker should be spawned lazily exactly once`);
      assert.equal(await page.locator("#playground-status").textContent(), "");
      assert.equal(await page.locator("#playground-status-bar").getAttribute("data-visible"), "false");
      assert.equal(await page.locator("#playground-progress").getAttribute("data-active"), "false");
      assertPublicPlaygroundCopy(await readWorkbenchUiText(), `${vp.name} ready state`);
      assert.equal(await page.locator("#playground-reset").isDisabled(), false);

      const trayAfter = await page.evaluate(() => ({
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
        disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
        disabledFcad: document.getElementById("demo-get").getAttribute("aria-disabled"),
        statusText: document.getElementById("playground-status").textContent,
        ariaBusy: document.getElementById("demo-workbench").getAttribute("aria-busy"),
        exportCmd: document.getElementById("demo-export").textContent,
        source: document.getElementById("demo-source").textContent,
        editorVal: document.getElementById("demo-editor").value,
        check: document.getElementById("demo-check").textContent,
        cadHidden: document.getElementById("demo-cad-menu").hidden,
        cadOpen: document.getElementById("demo-cad-menu").open,
        cadListCount: document.querySelectorAll("#demo-cad-list a").length,
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
      }));
      assert.ok(trayAfter.href3mf.startsWith("blob:"), `${vp.name}: drawer-organizer .3mf must be a blob URL`);
      assert.ok(trayAfter.hrefFcad.startsWith("blob:"), `${vp.name}: drawer-organizer .fcad must be a blob URL`);
      assert.equal(trayAfter.disabled3mf, null, "rebuilt .3mf download must be re-enabled");
      assert.equal(trayAfter.disabledFcad, null, "rebuilt .fcad download must be re-enabled");
      assert.equal(trayAfter.ariaBusy, "false");
      assert.equal(trayAfter.exportCmd, "feruscad export drawer-organizer.fcad width=200mm cols=4");
      assert.ok(trayAfter.source.includes("input width: Length = 200mm"), "patched source must reflect width=200mm");
      assert.ok(trayAfter.source.includes("input cols: Int = 4"), "patched source must reflect cols=4");
      assert.equal(trayAfter.editorVal, trayAfter.source, "slider rebuild must sync Code editor textarea");
      assert.ok(trayAfter.check.includes("ok"), "live check output must include ok");
      assert.ok(trayAfter.scrollWidth <= trayAfter.innerWidth, `${vp.name}: drawer-organizer overflow after rebuild`);
      assert.equal(trayAfter.cadHidden, true, "custom slider overrides must hide default-size #demo-cad-menu");
      assert.equal(trayAfter.cadOpen, false, "custom slider overrides must close #demo-cad-menu");
      assert.equal(trayAfter.cadListCount, 0, "custom slider overrides must clear #demo-cad-list");

      const trayBlob3mf = await readBlobBytes(trayAfter.href3mf);
      assert.ok(trayBlob3mf.length > 500, "rebuilt drawer-organizer .3mf too small");
      assert.deepEqual(
        [trayBlob3mf[0], trayBlob3mf[1], trayBlob3mf[2], trayBlob3mf[3]],
        [0x50, 0x4b, 0x03, 0x04],
        "rebuilt drawer-organizer .3mf must start with ZIP magic",
      );
      assert.ok(!trayBlob3mf.equals(staticTray3mf), "rebuilt drawer-organizer .3mf bytes must differ from static .3mf");

      const trayBlobFcad = await readBlobText(trayAfter.hrefFcad);
      assert.ok(trayBlobFcad.includes("input width: Length = 200mm"), "downloaded .fcad must contain width=200mm");
      assert.ok(trayBlobFcad.includes("input cols: Int = 4"), "downloaded .fcad must contain cols=4");

      await page.waitForFunction(() => {
        const frame = document.getElementById("demo-view");
        try {
          const doc = frame.contentDocument;
          return doc?.readyState === "complete" &&
            doc.getElementById("overallDims").textContent.startsWith("200 × ") &&
            !doc.getElementById("fallback")?.classList.contains("show");
        } catch {
          return false;
        }
      });

      if (SCREENSHOT_DIR) {
        await page.locator("#demo-workbench").scrollIntoViewIfNeeded();
        await page.screenshot({ path: join(SCREENSHOT_DIR, `${vp.name}-drawer-organizer-customize.png`), fullPage: false });
      }

      // Regression (P2 #2): dragging away from applied 200mm and returning back to 200mm must restore ready state & downloads (never stuck rebuilding)
      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "180";
        el.dispatchEvent(new Event("input", { bubbles: true }));
      });
      const awayState = await page.evaluate(() => ({
        statusState: document.getElementById("playground-status").dataset.state,
        statusBarVisible: document.getElementById("playground-status-bar").dataset.visible,
        ariaBusy: document.getElementById("demo-workbench").getAttribute("aria-busy"),
        disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
      }));
      assert.equal(awayState.statusState, "idle");
      assert.equal(awayState.statusBarVisible, "false");
      assert.equal(awayState.ariaBusy, "false");
      assert.equal(awayState.disabled3mf, "true");

      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "200";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await page.waitForTimeout(260);
      const returnedToApplied = await page.evaluate(() => ({
        statusState: document.getElementById("playground-status").dataset.state,
        statusText: document.getElementById("playground-status").textContent,
        ariaBusy: document.getElementById("demo-workbench").getAttribute("aria-busy"),
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
        disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
        disabledFcad: document.getElementById("demo-get").getAttribute("aria-disabled"),
        cadHidden: document.getElementById("demo-cad-menu").hidden,
      }));
      assert.equal(returnedToApplied.statusState, "ready", "returning to already-applied value must restore ready state");
      assert.equal(returnedToApplied.statusText, trayAfter.statusText);
      assert.equal(returnedToApplied.ariaBusy, "false", "returning to already-applied value must clear aria-busy");
      assert.equal(returnedToApplied.href3mf, trayAfter.href3mf);
      assert.equal(returnedToApplied.hrefFcad, trayAfter.hrefFcad);
      assert.equal(returnedToApplied.disabled3mf, null, "returning to already-applied value must re-enable .3mf");
      assert.equal(returnedToApplied.disabledFcad, null, "returning to already-applied value must re-enable .fcad");
      assert.equal(returnedToApplied.cadHidden, true, "#demo-cad-menu must remain hidden while custom applied state is active");

      // Reset to example restores static downloads, viewer, source, export command, and CAD menu (when present)
      await page.click("#playground-reset");
      await page.waitForFunction(() => {
        const frame = document.getElementById("demo-view");
        try {
          return frame.contentWindow.location.pathname.endsWith("/demos/drawer-organizer/viewer.html") &&
            frame.contentDocument?.getElementById("overallDims")?.textContent === "140 × 100 × 40 mm";
        } catch {
          return false;
        }
      });
      if (hasTrayCadManifest) {
        await page.waitForFunction(
          () => !document.getElementById("demo-cad-menu").hidden && document.querySelectorAll("#demo-cad-list a").length >= 6,
        );
      }
      const trayReset = await page.evaluate(() => ({
        resetDisabled: document.getElementById("playground-reset").disabled,
        statusState: document.getElementById("playground-status").dataset.state,
        widthVal: document.querySelector('#demo-params input[data-param="width"]').value,
        colsVal: document.querySelector('#demo-params input[data-param="cols"]').value,
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
        exportCmd: document.getElementById("demo-export").textContent,
        source: document.getElementById("demo-source").textContent,
        editorVal: document.getElementById("demo-editor").value,
        cadHidden: document.getElementById("demo-cad-menu").hidden,
        cadListCount: document.querySelectorAll("#demo-cad-list a").length,
      }));
      assert.equal(trayReset.resetDisabled, true);
      assert.equal(trayReset.statusState, "idle");
      assert.equal(trayReset.widthVal, "140");
      assert.equal(trayReset.colsVal, "3");
      assert.equal(trayReset.href3mf, "demos/drawer-organizer/drawer-organizer.3mf");
      assert.equal(trayReset.hrefFcad, "demos/drawer-organizer/model.fcad");
      assert.equal(trayReset.exportCmd, "feruscad export drawer-organizer.fcad");
      assert.ok(trayReset.source.includes("input width: Length = 140mm"));
      assert.equal(trayReset.editorVal, trayReset.source);
      if (hasTrayCadManifest) {
        assert.equal(trayReset.cadHidden, false, "Reset must restore #demo-cad-menu when downloads.json exists");
        assert.ok(trayReset.cadListCount >= 6, "Reset must restore #demo-cad-list entries");
      }

      // 2) Live .fcad Playground (Code tab): edit input default/range + custom geometry -> Ctrl+Enter -> slider sync -> slider preserves custom code -> syntax error with jump-to-line -> 0-slider model -> Reset to example
      await page.click("#code-tab");
      const origTrayFcad = await page.locator("#demo-editor").inputValue();
      const customTrayFcad = `// custom playground tray\n${origTrayFcad
        .replace("input width: Length = 140mm in 80mm..=220mm", "input width: Length = 175mm in 90mm..=240mm")
        .replace("radius: 4mm, at", "radius: 6mm, at")}`;
      await page.locator("#demo-editor").evaluate((el, next) => {
        el.value = next;
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }, customTrayFcad);
      assert.equal(await page.locator("#playground-status").getAttribute("data-state"), "dirty");
      assert.equal(await page.getAttribute("#demo-3mf", "aria-disabled"), "true");
      assert.equal(await page.getAttribute("#demo-get", "aria-disabled"), "true");

      // run via Ctrl+Enter inside the editor
      await page.locator("#demo-editor").focus();
      await page.keyboard.press("Control+Enter");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );

      const codeBuilt = await page.evaluate(() => ({
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
        disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
        cadHidden: document.getElementById("demo-cad-menu").hidden,
        check: document.getElementById("demo-check").textContent,
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
      }));
      assert.ok(codeBuilt.href3mf.startsWith("blob:"));
      assert.ok(codeBuilt.hrefFcad.startsWith("blob:"));
      assert.equal(codeBuilt.disabled3mf, null);
      assert.equal(codeBuilt.cadHidden, true);
      assert.ok(codeBuilt.check.includes("ok"));
      assert.ok(codeBuilt.scrollWidth <= codeBuilt.innerWidth, `${vp.name}: Code tab overflow after Run`);

      const customCode3mf = await readBlobBytes(codeBuilt.href3mf);
      assert.deepEqual([customCode3mf[0], customCode3mf[1], customCode3mf[2], customCode3mf[3]], [0x50, 0x4b, 0x03, 0x04]);
      assert.ok(!customCode3mf.equals(staticTray3mf), "Code Run .3mf must differ from static default .3mf");
      const customCodeFcadDl = await readBlobText(codeBuilt.hrefFcad);
      assert.ok(customCodeFcadDl.includes("// custom playground tray"));
      assert.ok(customCodeFcadDl.includes("input width: Length = 175mm in 90mm..=240mm"));
      assert.ok(customCodeFcadDl.includes("radius: 6mm, at"));

      if (SCREENSHOT_DIR) {
        await page.locator("#demo-workbench").scrollIntoViewIfNeeded();
        await page.screenshot({ path: join(SCREENSHOT_DIR, `${vp.name}-playground-code-ready.png`), fullPage: false });
      }

      // bidirectional Code -> Customize sync: width slider must reflect new default (175) and range (90..240)
      await page.click("#customize-tab");
      const syncedWidth = await page.evaluate(() => {
        const el = document.querySelector('#demo-params input[data-param="width"]');
        return { min: Number(el.min), max: Number(el.max), value: Number(el.value) };
      });
      assert.deepEqual(syncedWidth, { min: 90, max: 240, value: 175 }, "Customize slider must sync with Code input declaration");

      // adjusting a slider in Customize must preserve custom non-slider edits in Code
      await page.locator('#demo-params input[data-param="cols"]').evaluate((el) => {
        el.value = "4";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );
      const afterSliderOnCustomCode = await page.evaluate(() => ({
        editorVal: document.getElementById("demo-editor").value,
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
      }));
      assert.ok(afterSliderOnCustomCode.editorVal.includes("// custom playground tray"), "slider edit must preserve custom comment in Code");
      assert.ok(afterSliderOnCustomCode.editorVal.includes("radius: 6mm, at"), "slider edit must preserve custom geometry edits in Code");
      assert.ok(afterSliderOnCustomCode.editorVal.includes("input cols: Int = 4"), "slider edit must patch cols=4");
      assert.ok(afterSliderOnCustomCode.editorVal.includes("input width: Length = 175mm in 90mm..=240mm"), "slider edit must keep edited width input");
      const dlAfterSlider = await readBlobText(afterSliderOnCustomCode.hrefFcad);
      assert.ok(dlAfterSlider.includes("// custom playground tray") && dlAfterSlider.includes("input cols: Int = 4"));

      // syntax error keeps user edits intact, shows actionable line error + jump-to-line, reflects in Checks, disables downloads
      await page.click("#code-tab");
      const brokenFcad = afterSliderOnCustomCode.editorVal.replace(
        "input width: Length = 175mm in 90mm..=240mm",
        "input width: Length = ???",
      );
      await page.locator("#demo-editor").evaluate((el, bad) => {
        el.value = bad;
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }, brokenFcad);
      await page.click("#playground-run");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "error",
        null,
        { timeout: 30000 },
      );
      const syntaxErr = await page.evaluate(() => ({
        editorVal: document.getElementById("demo-editor").value,
        bannerHidden: document.getElementById("playground-error").hidden,
        bannerText: document.getElementById("playground-error-text").textContent,
        jumpHidden: document.getElementById("playground-error-jump").hidden,
        jumpText: document.getElementById("playground-error-jump").textContent,
        lineHighlightHidden: document.getElementById("playground-error-line").hidden,
        gutterErrorCount: document.querySelectorAll("#playground-gutter span.is-error").length,
        checkText: document.getElementById("demo-check").textContent,
        disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
        disabledFcad: document.getElementById("demo-get").getAttribute("aria-disabled"),
        cadHidden: document.getElementById("demo-cad-menu").hidden,
      }));
      assert.equal(syntaxErr.editorVal, brokenFcad, "syntax error must keep user edits intact in editor");
      assert.equal(syntaxErr.bannerHidden, false, "syntax error must show actionable error banner");
      assert.ok(syntaxErr.bannerText.length > 5);
      assert.equal(syntaxErr.jumpHidden, false, "syntax error must expose jump-to-line button");
      assert.match(syntaxErr.jumpText, /Line \d+/);
      assert.equal(syntaxErr.lineHighlightHidden, false, "error line highlight must be visible");
      assert.equal(syntaxErr.gutterErrorCount, 1, "offending line number must be highlighted in gutter");
      assert.match(syntaxErr.checkText, /error|refused/i, "Checks tab must reflect compiler error");
      assert.equal(syntaxErr.disabled3mf, "true", "downloads must stay disabled after syntax error");
      assert.equal(syntaxErr.disabledFcad, "true");
      assert.equal(syntaxErr.cadHidden, true);
      assertPublicPlaygroundCopy(await readWorkbenchUiText(), `${vp.name} syntax error state`);

      if (SCREENSHOT_DIR) {
        await page.locator("#demo-workbench").scrollIntoViewIfNeeded();
        await page.screenshot({ path: join(SCREENSHOT_DIR, `${vp.name}-playground-code-error.png`), fullPage: false });
      }

      // clicking jump-to-line from Checks tab switches back to Code tab and focuses editor
      await page.click("#check-tab");
      assert.equal(await page.getAttribute("#check-tab", "aria-selected"), "true");
      await page.click("#playground-error-jump");
      assert.equal(await page.getAttribute("#code-tab", "aria-selected"), "true");
      assert.equal(await page.evaluate(() => document.activeElement?.id), "demo-editor");

      // zero-slider custom .fcad program handles empty Customize state gracefully
      const noInputFcad = 'fn build() -> Result<Design> {\n    let cube = rounded_rectangle(width: 30mm, height: 30mm, radius: 4mm)?.extrude(20mm)?\n    design(parts: [part("cube", cube)?])\n}\n';
      await page.locator("#demo-editor").evaluate((el, src) => {
        el.value = src;
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }, noInputFcad);
      await page.click("#playground-run");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );
      await page.click("#customize-tab");
      assert.equal(await page.locator("#demo-params .params-empty").isVisible(), true, "zero-input model must show clean empty state in Customize");
      assertPublicPlaygroundCopy(await readWorkbenchUiText(), `${vp.name} zero-input empty state`);

      // Regression (P2 #2): decimal default (width = 140.5mm) must keep exact decimal readout & step across repeated Runs without snapping to 141mm
      await page.click("#code-tab");
      const decimalTrayFcad = origTrayFcad.replace(
        "input width: Length = 140mm in 80mm..=220mm",
        "input width: Length = 140.5mm in 80mm..=220mm",
      );
      await page.locator("#demo-editor").evaluate((el, src) => {
        el.value = src;
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }, decimalTrayFcad);
      await page.click("#playground-run");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );
      await page.click("#customize-tab");
      const decimalRun1 = await page.evaluate(() => {
        const input = document.querySelector('#demo-params input[data-param="width"]');
        const out = document.querySelector('#demo-params .param-field[data-param="width"] .param-value');
        return {
          value: input.value,
          step: input.step,
          readout: out.textContent.trim(),
          editorVal: document.getElementById("demo-editor").value,
          hrefFcad: document.getElementById("demo-get").getAttribute("href"),
          exportCmd: document.getElementById("demo-export").textContent,
        };
      });
      assert.equal(decimalRun1.value, "140.5", "decimal default width must not snap to integer on Run 1");
      assert.equal(decimalRun1.step, "0.5", "decimal default width should pick aligned 0.5 step");
      assert.equal(decimalRun1.readout, "140.5 mm");
      assert.ok(decimalRun1.editorVal.includes("input width: Length = 140.5mm"));
      assert.equal(decimalRun1.exportCmd, "feruscad export drawer-organizer.fcad");
      assert.ok((await readBlobText(decimalRun1.hrefFcad)).includes("input width: Length = 140.5mm"));

      // Second Run without touching sliders must NOT drift 140.5mm -> 141mm
      await page.click("#playground-run");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );
      const decimalRun2 = await page.evaluate(() => {
        const input = document.querySelector('#demo-params input[data-param="width"]');
        const out = document.querySelector('#demo-params .param-field[data-param="width"] .param-value');
        return {
          value: input.value,
          readout: out.textContent.trim(),
          editorVal: document.getElementById("demo-editor").value,
          hrefFcad: document.getElementById("demo-get").getAttribute("href"),
          exportCmd: document.getElementById("demo-export").textContent,
        };
      });
      assert.equal(decimalRun2.value, "140.5", "second Run without slider edit must keep 140.5mm");
      assert.equal(decimalRun2.readout, "140.5 mm");
      assert.ok(decimalRun2.editorVal.includes("input width: Length = 140.5mm"));
      assert.equal(decimalRun2.exportCmd, "feruscad export drawer-organizer.fcad");
      assert.ok((await readBlobText(decimalRun2.hrefFcad)).includes("input width: Length = 140.5mm"));

      // Regression (P2 #3): Escape must exit #demo-editor focus while a build is pending and Run stays enabled/stable
      await page.click("#code-tab");
      await page.evaluate(() => { window.__delayNextRebuildMs = 450; });
      await page.locator("#demo-editor").focus();
      await page.keyboard.press("Control+Enter");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "rebuilding" &&
          document.getElementById("playground-run")?.disabled === false,
      );
      assert.equal(await page.evaluate(() => document.activeElement?.id), "demo-editor");
      await page.keyboard.press("Escape");
      const escapedDuringBuild = await page.evaluate(() => document.activeElement?.id || "");
      assert.notEqual(escapedDuringBuild, "demo-editor", "Escape must exit editor focus while a build is pending");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );

      // Reset to example restores original code, original sliders, static viewer, downloads, and CAD menu
      await page.click("#playground-reset");
      await page.waitForFunction(() => {
        const frame = document.getElementById("demo-view");
        try {
          return frame.contentWindow.location.pathname.endsWith("/demos/drawer-organizer/viewer.html") &&
            frame.contentDocument?.getElementById("overallDims")?.textContent === "140 × 100 × 40 mm";
        } catch {
          return false;
        }
      });

      // Also verify Escape exits editor focus when Reset is disabled during a clean example rebuild
      await page.click("#code-tab");
      await page.evaluate(() => { window.__delayNextRebuildMs = 450; });
      await page.locator("#demo-editor").focus();
      await page.keyboard.press("Control+Enter");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "rebuilding" &&
          document.getElementById("playground-run")?.disabled === false &&
          document.getElementById("playground-reset")?.disabled === true,
      );
      await page.keyboard.press("Escape");
      const escapedCleanBuild = await page.evaluate(() => document.activeElement?.id || "");
      assert.notEqual(escapedCleanBuild, "demo-editor", "Escape must exit editor focus even when both Run and Reset are disabled");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );

      // Reset cleanly after the Escape build check before continuing
      await page.click("#customize-tab");
      await page.click("#playground-reset");
      await page.waitForFunction(() => {
        const frame = document.getElementById("demo-view");
        try {
          return frame.contentWindow.location.pathname.endsWith("/demos/drawer-organizer/viewer.html") &&
            frame.contentDocument?.getElementById("overallDims")?.textContent === "140 × 100 × 40 mm";
        } catch {
          return false;
        }
      });
      if (hasTrayCadManifest) {
        await page.waitForFunction(
          () => !document.getElementById("demo-cad-menu").hidden && document.querySelectorAll("#demo-cad-list a").length >= 6,
        );
      }
      const afterFullReset = await page.evaluate(() => ({
        editorVal: document.getElementById("demo-editor").value,
        widthMin: Number(document.querySelector('#demo-params input[data-param="width"]').min),
        widthMax: Number(document.querySelector('#demo-params input[data-param="width"]').max),
        widthVal: Number(document.querySelector('#demo-params input[data-param="width"]').value),
        sliderCount: document.querySelectorAll("#demo-params input.param-range").length,
        bannerHidden: document.getElementById("playground-error").hidden,
        statusState: document.getElementById("playground-status").dataset.state,
        resetDisabled: document.getElementById("playground-reset").disabled,
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
      }));
      assert.equal(afterFullReset.editorVal, origTrayFcad);
      assert.equal(afterFullReset.widthMin, 80);
      assert.equal(afterFullReset.widthMax, 220);
      assert.equal(afterFullReset.widthVal, 140);
      assert.equal(afterFullReset.sliderCount, 6);
      assert.equal(afterFullReset.bannerHidden, true);
      assert.equal(afterFullReset.statusState, "idle");
      assert.equal(afterFullReset.resetDisabled, true);
      assert.equal(afterFullReset.href3mf, "demos/drawer-organizer/drawer-organizer.3mf");
      assert.equal(afterFullReset.disabled3mf, null);

      const checkCustomModel = async (slug, args, dimensions) => {
        await page.waitForFunction((slug) => {
          const frame = document.getElementById("demo-view");
          return document.getElementById("playground-status").dataset.state === "ready" &&
            frame.contentWindow.fcadViewer.swaps > 0 &&
            frame.contentDocument?.getElementById("fcad-model-select")?.value === slug;
        }, slug);
        assert.equal(await page.textContent("#playground-status"), "");
        assert.equal(await page.getAttribute("#playground-status-bar", "data-visible"), "false");
        assert.equal(await page.getAttribute("#playground-progress", "data-active"), "false");
        assert.equal(await page.textContent("#demo-export"), `feruscad export ${slug}.fcad ${args}`);
        assert.match(await page.getAttribute("#demo-open", "href"), /^blob:/);
        assert.equal(await page.isVisible("#demo-cad-menu"), false);
        for (const selector of ["#demo-3mf", "#demo-get"]) {
          assert.equal(await page.getAttribute(selector, "aria-disabled"), null);
          assert.match(await page.getAttribute(selector, "href"), /^blob:/);
        }
        const fcad = await readBlobText(await page.getAttribute("#demo-get", "href"));
        assert.equal(fcad, await page.inputValue("#demo-editor"));
        assert.deepEqual(await page.locator(".check-part-dims").allTextContents(), dimensions);
        assert.equal(await page.getAttribute("#demo-check-details", "open"), null);
        assertPublicPlaygroundCopy(await readWorkbenchUiText(), `${vp.name} ${slug} rebuilt checks`);
        await assertCleanPublicCopy(page, `${vp.name} ${slug} rebuilt`);
        return fcad;
      };

      await page.click("#d-cable-organizer");
      await page.locator('input[name="count"]').press("ArrowRight");
      assert.match(await checkCustomModel("cable-organizer", "count=6", ["71 × 22 × 10.43 mm"]), /input count: Int = 6 /);

      await page.click("#d-plant-pot");
      await page.locator('input[name="diameter"]').evaluate((input) => {
        input.value = "110";
        input.dispatchEvent(new Event("change", { bubbles: true }));
      });
      const pot = await checkCustomModel("plant-pot", "diameter=110mm", ["130 × 130 × 16 mm", "110 × 110 × 85 mm"]);
      assert.match(pot, /input diameter: Length = 110mm /);
      assert.deepEqual(await page.locator(".check-part-name").allTextContents(), ["tray", "pot"]);
      assert.match(await page.textContent("#demo-check-summary"), /2 separate solid parts/);

      await page.click("#d-battery-tray");
      const batterySource = await page.inputValue("#demo-editor");
      const batteryButton = (name) => page.getByRole("group", { name: "Battery size" }).getByRole("button", { name, exact: true });
      const selectedBattery = () => page.locator('.param-choices [aria-pressed="true"]').getAttribute("value");
      const assertBatteryDefault = async () => {
        if (existsSync(join(SITE_DIR, "demos/battery-tray/downloads/downloads.json"))) {
          await page.waitForSelector("#demo-cad-menu");
          assert.ok(await page.locator("#demo-cad-list a").count() >= 6);
        }
        assert.equal(await selectedBattery(), "AA");
        assert.equal(await page.textContent("#demo-export"), "feruscad export battery-tray.fcad");
        assert.equal(await page.inputValue("#demo-editor"), batterySource);
        assert.equal(await page.getAttribute("#demo-3mf", "href"), "demos/battery-tray/battery-tray.3mf");
        assert.equal(await page.getAttribute("#demo-get", "href"), "demos/battery-tray/model.fcad");
        assert.equal(await page.getAttribute("#demo-open", "href"), "demos/battery-tray/viewer.html");
        await page.waitForFunction(() => {
          const frame = document.getElementById("demo-view");
          return frame.contentWindow.location.pathname.endsWith("/battery-tray/viewer.html") &&
            frame.contentDocument?.getElementById("overallDims")?.textContent === "72.4 × 37.4 × 32.4 mm" &&
            frame.contentDocument.getElementById("fcad-model-select")?.value === "battery-tray";
        });
        assert.equal(await page.textContent(".check-part-dims"), "72.4 × 37.4 × 32.4 mm");
        assert.equal(await page.isVisible("#playground-status-bar"), false);
        assert.equal(await page.isDisabled("#playground-reset"), true);
      };
      await assertBatteryDefault();
      await page.evaluate(() => { window.__delayNextRebuildMs = 450; });
      await batteryButton("18650").click();
      // immediately after click (<320 ms delay), transient status stays quiet while downloads lock immediately
      assert.equal(await page.textContent("#playground-status"), "");
      assert.equal(await page.getAttribute("#playground-status-bar", "data-visible"), "false");
      assert.equal(await page.getAttribute("#playground-progress", "data-active"), "false");
      assert.equal(await page.getAttribute("#demo-3mf", "href"), null);
      assert.equal(await page.getAttribute("#demo-get", "href"), null);
      assert.equal(await page.getAttribute("#demo-3mf", "aria-disabled"), "true");
      assert.equal(await page.getAttribute("#demo-get", "aria-disabled"), "true");
      assert.equal(await page.isVisible("#demo-cad-menu"), false);
      // once sustained wait crosses the progress delay, the single quiet delayed indicator appears
      await page.waitForFunction(
        () => document.getElementById("playground-progress")?.dataset.active === "true" &&
          document.getElementById("playground-status")?.textContent === "Updating…",
      );
      assert.equal(await page.isDisabled("#playground-run"), false);
      await assertCleanPublicCopy(page, `${vp.name} battery pending`);
      const lithium = await checkCustomModel("battery-tray", "battery=Li18650", ["88.8 × 45.6 × 38.4 mm"]);
      assert.match(lithium, /input battery: Battery = \.Li18650\b/);
      const batteryBytes = await readBlobBytes(await page.getAttribute("#demo-3mf", "href"));
      assert.equal(batteryBytes.readUInt32LE(0), 0x04034b50);
      assert.ok(!batteryBytes.equals(readFileSync(join(SITE_DIR, "demos/battery-tray/battery-tray.3mf"))));
      await batteryButton("AA").click();
      await assertBatteryDefault();

      await batteryButton("AAA").click();
      await checkCustomModel("battery-tray", "battery=AAA", ["56.4 × 29.4 × 28.4 mm"]);
      await page.locator('input[name="cols"]').press("ArrowRight");
      await checkCustomModel("battery-tray", "battery=AAA cols=5", ["69.9 × 29.4 × 28.4 mm"]);
      await batteryButton("AA").click();
      await checkCustomModel("battery-tray", "cols=5", ["89.9 × 37.4 × 32.4 mm"]);
      await page.locator('input[name="cols"]').press("ArrowLeft");
      await assertBatteryDefault();
      await batteryButton("C").click();
      await checkCustomModel("battery-tray", "battery=C", ["119.6 × 61 × 32.4 mm"]);
      await page.click("#playground-reset");
      await assertBatteryDefault();

      await page.click("#code-tab");
      await page.fill("#demo-editor", batterySource.replace("= .AA\n", "= Li18650;\n"));
      await page.click("#playground-run");
      await checkCustomModel("battery-tray", "battery=Li18650", ["88.8 × 45.6 × 38.4 mm"]);
      await page.click("#customize-tab");
      assert.equal(await selectedBattery(), "Li18650");
      await batteryButton("AA").click();
      await assertBatteryDefault();

      // a quick return to AA must cancel the pending choice without publishing stale files
      await page.evaluate(() => { window.__delayNextRebuildMs = 300; });
      await batteryButton("C").click();
      await batteryButton("AA").click();
      await assertBatteryDefault();

      // renamed enums in custom programs must come from inspection
      await page.click("#code-tab");
      await page.fill("#demo-editor", batterySource.replaceAll("Li18650", "LongCell").replace("= .AA\n", "= .LongCell\n"));
      await page.click("#playground-run");
      await page.waitForFunction(() => document.getElementById("playground-status").dataset.state === "ready");
      await page.click("#customize-tab");
      assert.equal(await selectedBattery(), "LongCell");
      await batteryButton("AAA").click();
      const edited = await checkCustomModel("battery-tray", "battery=AAA", ["56.4 × 29.4 × 28.4 mm"]);
      assert.match(edited, /enum Battery \{ AAA, AA, C, LongCell \}/);
      await page.click("#playground-reset");
      await assertBatteryDefault();

      // 3) phone-stand live rebuild: width=90mm + postMessage check on rebuilt viewer + return-to-default via slider
      await page.click("#d-phone-stand");
      await page.waitForFunction(
        () => document.querySelector("#d-phone-stand")?.getAttribute("aria-selected") === "true" &&
          (document.getElementById("demo-source")?.textContent || "").includes("input width: Length = 76mm"),
      );
      const staticStand3mf = readFileSync(join(SITE_DIR, "demos", "phone-stand", "phone-stand.3mf"));

      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "90";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );

      assert.equal(wasmRequests.length, 1, `${vp.name}: WASM must remain cached across demos`);
      const standAfter = await page.evaluate(() => ({
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
        exportCmd: document.getElementById("demo-export").textContent,
        source: document.getElementById("demo-source").textContent,
        check: document.getElementById("demo-check").textContent,
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
      }));
      assert.ok(standAfter.href3mf.startsWith("blob:"));
      assert.ok(standAfter.hrefFcad.startsWith("blob:"));
      assert.equal(standAfter.exportCmd, "feruscad export phone-stand.fcad width=90mm");
      assert.ok(standAfter.source.includes("input width: Length = 90mm"));
      assert.ok(standAfter.check.includes("ok"));
      assert.ok(standAfter.scrollWidth <= standAfter.innerWidth, `${vp.name}: phone-stand overflow after rebuild`);
      const standBolt90 = await page.evaluate(() => [...document.querySelectorAll("[data-ps-bolt]")].map((el) => el.textContent.trim()));
      assert.ok(standBolt90.every((t) => t === "M6 × 110 mm"), `${vp.name}: width=90mm rebuild must show M6 × 110 mm`);

      const standBlob3mf = await readBlobBytes(standAfter.href3mf);
      assert.ok(standBlob3mf.length > 500);
      assert.deepEqual([standBlob3mf[0], standBlob3mf[1], standBlob3mf[2], standBlob3mf[3]], [0x50, 0x4b, 0x03, 0x04]);
      assert.ok(!standBlob3mf.equals(staticStand3mf), "rebuilt phone-stand .3mf bytes must differ from static .3mf");

      const standBlobFcad = await readBlobText(standAfter.hrefFcad);
      assert.ok(standBlobFcad.includes("input width: Length = 90mm"));

      // confirm the rebuilt model shows its new width, below the human-readable top-left model dropdown
      await page.waitForFunction(() => {
        const frame = document.getElementById("demo-view");
        try {
          const doc = frame.contentDocument;
          return doc?.readyState === "complete" &&
            doc.getElementById("overallDims").textContent.startsWith("90 × ") &&
            doc.getElementById("fcad-model-select")?.value === "phone-stand" &&
            !!doc.getElementById("explodeVal") &&
            !doc.getElementById("fallback")?.classList.contains("show");
        } catch {
          return false;
        }
      });

      // confirm same-origin postMessage still controls the rebuilt multi-part viewer
      await page.evaluate(() => {
        document.getElementById("demo-view").contentWindow.postMessage(
          { type: "fcad:viewer", action: "explode", percent: 50 },
          window.location.origin,
        );
      });
      await page.waitForFunction(
        () => document.getElementById("demo-view").contentDocument?.getElementById("explodeVal")?.textContent === "50%",
      );
      await page.evaluate(() => {
        document.getElementById("demo-view").contentWindow.postMessage(
          { type: "fcad:viewer", action: "assemble" },
          window.location.origin,
        );
      });
      await page.waitForFunction(
        () => document.getElementById("demo-view").contentDocument?.getElementById("explodeVal")?.textContent === "0%",
      );

      if (SCREENSHOT_DIR) {
        await page.locator("#demo-workbench").scrollIntoViewIfNeeded();
        await page.screenshot({ path: join(SCREENSHOT_DIR, `${vp.name}-phone-stand-rebuilt.png`), fullPage: false });
      }

      // returning slider to default restores static files & M6 × 90 mm automatically
      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "76";
        el.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await page.waitForFunction(() => document.getElementById("demo-3mf")?.getAttribute("href") === "demos/phone-stand/phone-stand.3mf");
      assert.equal(await page.locator("#playground-reset").isDisabled(), true);
      assert.equal(await page.locator("#playground-status").getAttribute("data-state"), "idle");
      const standBolt76 = await page.evaluate(() => [...document.querySelectorAll("[data-ps-bolt]")].map((el) => el.textContent.trim()));
      assert.ok(standBolt76.every((t) => t === "M6 × 90 mm"), `${vp.name}: returning width to 76mm must restore M6 × 90 mm`);

      // edit phone-stand width in Code tab (84mm -> M6 × 100 mm) and confirm live bolt length updates from Code Run, then Reset
      await page.click("#code-tab");
      const stand76Code = await page.locator("#demo-editor").inputValue();
      await page.locator("#demo-editor").evaluate((el, src) => {
        el.value = src.replace("input width: Length = 76mm", "input width: Length = 84mm");
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }, stand76Code);
      await page.click("#playground-run");
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );
      const standBolt84 = await page.evaluate(() => [...document.querySelectorAll("[data-ps-bolt]")].map((el) => el.textContent.trim()));
      assert.ok(standBolt84.every((t) => t === "M6 × 100 mm"), `${vp.name}: Code width=84mm Run must update bolt to M6 × 100 mm`);
      await page.click("#playground-reset");
      await page.waitForFunction(() => document.getElementById("demo-3mf")?.getAttribute("href") === "demos/phone-stand/phone-stand.3mf");
      await page.click("#customize-tab");

      // Regression (P2 #1): older in-flight rebuild (88mm) must NOT mark newer debouncing value (92mm) ready with stale 88mm downloads
      await page.evaluate(() => {
        window.__readySnapshots = [];
        const statusEl = document.getElementById("playground-status");
        const observer = new MutationObserver(() => {
          if (statusEl.dataset.state === "ready") {
            window.__readySnapshots.push({
              sliderVal: document.querySelector('#demo-params input[data-param="width"]').value,
              exportCmd: document.getElementById("demo-export").textContent,
              disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
            });
          }
        });
        observer.observe(statusEl, { attributes: true, attributeFilter: ["data-state"], childList: true });
        window.__readyObserver = observer;
      });
      // kick off real 88mm rebuild, then immediately drag to 92mm (debouncing 80ms while 88mm runs)
      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "88";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
        el.value = "92";
        el.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "ready",
        null,
        { timeout: 30000 },
      );
      const raceResult = await page.evaluate(() => {
        window.__readyObserver?.disconnect();
        const snaps = window.__readySnapshots || [];
        delete window.__readyObserver;
        delete window.__readySnapshots;
        return {
          snaps,
          exportCmd: document.getElementById("demo-export").textContent,
          source: document.getElementById("demo-source").textContent,
          hrefFcad: document.getElementById("demo-get").getAttribute("href"),
          disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
        };
      });
      assert.equal(raceResult.exportCmd, "feruscad export phone-stand.fcad width=92mm", "final rebuild must match 92mm");
      assert.ok(raceResult.source.includes("input width: Length = 92mm"), "final source must match 92mm");
      assert.equal(raceResult.disabled3mf, null);
      assert.ok(
        raceResult.snaps.every((s) => s.exportCmd.includes("width=92mm")),
        `stale 88mm rebuild leaked ready state while slider was at 92mm: ${JSON.stringify(raceResult.snaps)}`,
      );
      const fcad92 = await readBlobText(raceResult.hrefFcad);
      assert.ok(fcad92.includes("input width: Length = 92mm"), "downloaded .fcad must reflect 92mm, not stale 88mm");

      // Regression: apply custom (92mm) -> refused rebuild (89mm overwrites check output) -> return to 92mm restores status, downloads, AND 92mm check output
      const beforeRefusal = await page.evaluate(() => ({
        statusText: document.getElementById("playground-status").textContent,
        checkText: document.getElementById("demo-check").textContent,
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
      }));
      assert.ok(beforeRefusal.checkText.includes("ok"), "applied 92mm check output must include ok");

      await page.evaluate(() => {
        window.__injectRefusalOnce = true;
      });
      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "89";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "error",
      );
      const refusedState = await page.evaluate(() => ({
        statusText: document.getElementById("playground-status").textContent,
        bannerText: document.getElementById("playground-error-text").textContent,
        checkText: document.getElementById("demo-check").textContent,
        checkBadge: document.querySelector("#demo-check-summary .check-badge")?.textContent.trim() || "",
        checkIssues: [...document.querySelectorAll("#demo-check-summary .check-issues li")].map((li) => li.textContent.trim()),
        disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
        disabledFcad: document.getElementById("demo-get").getAttribute("aria-disabled"),
      }));
      assert.match(refusedState.statusText, /Update failed/i);
      assert.equal(refusedState.bannerText, "simulated refusal at width=89mm");
      assertPublicPlaygroundCopy(await readWorkbenchUiText(), `${vp.name} refusal error state`);
      assert.ok(refusedState.checkText.includes("refused: simulated refusal at width=89mm"));
      assert.match(refusedState.checkBadge, /1 problem found/i, "refused build must surface problem badge in Checks summary");
      assert.ok(refusedState.checkIssues.some((m) => m.includes("simulated refusal at width=89mm")),
        "refused build must show actionable problem first in Checks summary");
      assert.equal(refusedState.disabled3mf, "true", "downloads must stay disabled after refused rebuild");
      assert.equal(refusedState.disabledFcad, "true");
      await assertCleanPublicCopy(page, `${vp.name}: phone-stand refused state`);

      // internal worker/WASM errors must be rewritten to plain user copy before rendering
      await page.evaluate(() => {
        window.__injectInternalErrorOnce = true;
      });
      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "87";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await page.waitForFunction(
        () => document.getElementById("playground-status")?.dataset.state === "error" &&
          document.getElementById("playground-error-text")?.textContent.includes("Could not update the model"),
      );
      await assertCleanPublicCopy(page, `${vp.name}: phone-stand scrubbed internal error`);

      // return slider to applied 92mm and confirm status, downloads, source, export command, AND 92mm check output all restore cleanly
      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "92";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      const afterReturnFromRefusal = await page.evaluate(() => ({
        statusState: document.getElementById("playground-status").dataset.state,
        statusText: document.getElementById("playground-status").textContent,
        ariaBusy: document.getElementById("demo-workbench").getAttribute("aria-busy"),
        checkText: document.getElementById("demo-check").textContent,
        sourceText: document.getElementById("demo-source").textContent,
        exportCmd: document.getElementById("demo-export").textContent,
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
        disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
        disabledFcad: document.getElementById("demo-get").getAttribute("aria-disabled"),
      }));
      assert.equal(afterReturnFromRefusal.statusState, "ready");
      assert.equal(afterReturnFromRefusal.statusText, beforeRefusal.statusText);
      assert.equal(afterReturnFromRefusal.ariaBusy, "false");
      assert.equal(
        afterReturnFromRefusal.checkText,
        beforeRefusal.checkText,
        "returning to applied 92mm after refusal must restore 92mm check output",
      );
      assert.ok(!afterReturnFromRefusal.checkText.includes("simulated refusal"));
      assert.ok(afterReturnFromRefusal.sourceText.includes("input width: Length = 92mm"));
      assert.equal(afterReturnFromRefusal.exportCmd, "feruscad export phone-stand.fcad width=92mm");
      assert.equal(afterReturnFromRefusal.href3mf, beforeRefusal.href3mf);
      assert.equal(afterReturnFromRefusal.hrefFcad, beforeRefusal.hrefFcad);
      assert.equal(afterReturnFromRefusal.disabled3mf, null);
      assert.equal(afterReturnFromRefusal.disabledFcad, null);

      // 4) stale-switch safety: start a rebuild on phone-stand and immediately switch to wall-bracket
      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        el.value = "88";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await page.click("#d-wall-bracket");
      await page.waitForFunction(
        () => document.querySelector("#d-wall-bracket")?.getAttribute("aria-selected") === "true" &&
          (document.getElementById("demo-source")?.textContent || "").includes("input width: Length = 44mm"),
      );
      await page.waitForTimeout(500);
      const staleCheck = await page.evaluate(() => ({
        slug: window.FERUSCAD_SHOWCASE.getActiveSlug(),
        href3mf: document.getElementById("demo-3mf").getAttribute("href"),
        hrefFcad: document.getElementById("demo-get").getAttribute("href"),
        exportCmd: document.getElementById("demo-export").textContent,
        statusState: document.getElementById("playground-status").dataset.state,
        resetDisabled: document.getElementById("playground-reset").disabled,
      }));
      assert.equal(staleCheck.slug, "wall-bracket");
      assert.equal(staleCheck.href3mf, "demos/wall-bracket/wall-bracket.3mf", "stale rebuild must not overwrite wall-bracket .3mf");
      assert.equal(staleCheck.hrefFcad, "demos/wall-bracket/model.fcad", "stale rebuild must not overwrite wall-bracket .fcad");
      assert.equal(staleCheck.exportCmd, "feruscad export wall-bracket.fcad");
      assert.equal(staleCheck.statusState, "idle");
      assert.equal(staleCheck.resetDisabled, true);
    }

    // verify Stage 2 FERUSCAD_SHOWCASE hook token/slug guarding, ABA protection, atomic validation, and happy-path updates
    const firstToken = await page.evaluate(() => window.FERUSCAD_SHOWCASE.getSelectionToken());
    const firstSlug = await page.evaluate(() => window.FERUSCAD_SHOWCASE.getActiveSlug());
    const otherSlug = firstSlug === "wall-bracket" ? "spur-gears" : "wall-bracket";
    await page.locator(`[data-demo="${otherSlug}"]`).click();
    await page.locator(`[data-demo="${firstSlug}"]`).click();

    const hookChecks = await page.evaluate((staleToken) => {
      const api = window.FERUSCAD_SHOWCASE;
      const active = api.getActiveSlug();
      const token = api.getSelectionToken();
      const origCmd = document.getElementById("demo-export").textContent;
      const orig3mf = document.getElementById("demo-3mf").getAttribute("href");
      const origFcad = document.getElementById("demo-get").getAttribute("href");
      const origSrc = document.getElementById("demo-source").textContent;
      const origChk = document.getElementById("demo-check").textContent;

      const wrongSlugIgnored =
        api.setExportCommand("wrong-slug", "bad", token) === false &&
        api.setSourceText("wrong-slug", "bad", token) === false &&
        api.setCheckText("wrong-slug", "bad", token) === false &&
        api.setViewerHtml("wrong-slug", "<html></html>", token) === false &&
        api.setDownloadsPending("wrong-slug", true, token) === false &&
        api.restoreDefaults("wrong-slug", token) === false &&
        api.setDownloads("wrong-slug", { threemfUrl: "blob:x", fcadUrl: "blob:y" }, token) === false;
      const staleTokenIgnored =
        token !== staleToken &&
        api.setExportCommand(active, "stale-cmd", staleToken) === false &&
        api.setSourceText(active, "stale-src", staleToken) === false &&
        api.setCheckText(active, "stale-chk", staleToken) === false &&
        api.setViewerHtml(active, "<html></html>", staleToken) === false &&
        api.setDownloadsPending(active, true, staleToken) === false &&
        api.restoreDefaults(active, staleToken) === false &&
        api.setDownloads(active, { threemfUrl: "blob:x", fcadUrl: "blob:y" }, staleToken) === false &&
        api.setExportCommand(active, "missing-token") === false &&
        document.getElementById("demo-export").textContent === origCmd;
      let partialRejected = false;
      try {
        api.setDownloads(active, { threemfUrl: "blob:only-one" }, token);
      } catch (err) {
        partialRejected = err instanceof TypeError;
      }

      // happy-path overrides + blob URL lifecycle (keep unchanged URL, revoke replaced URL, restore defaults)
      const revoked = [];
      const realRevoke = URL.revokeObjectURL.bind(URL);
      URL.revokeObjectURL = (url) => {
        revoked.push(url);
        realRevoke(url);
      };
      try {
        const blob3mfA = URL.createObjectURL(new Blob(["a"]));
        const blobFcadA = URL.createObjectURL(new Blob(["b"]));
        const blob3mfB = URL.createObjectURL(new Blob(["c"]));

        const dlSetA = api.setDownloads(active, { threemfUrl: blob3mfA, fcadUrl: blobFcadA }, token);
        const href3mfA = document.getElementById("demo-3mf").getAttribute("href");
        const hrefFcadA = document.getElementById("demo-get").getAttribute("href");

        // replacing only 3mf revokes old 3mf blob but preserves unchanged fcad blob
        const dlSetB = api.setDownloads(active, { threemfUrl: blob3mfB, fcadUrl: blobFcadA }, token);
        const keptUnchanged = revoked.includes(blob3mfA) && !revoked.includes(blobFcadA);

        // clearing downloads revokes remaining blobs and restores static paths
        const dlCleared = api.setDownloads(active, null, token);
        const clearedRevoked = revoked.includes(blob3mfB) && revoked.includes(blobFcadA);
        const restoredHrefs =
          document.getElementById("demo-3mf").getAttribute("href") === orig3mf &&
          document.getElementById("demo-get").getAttribute("href") === origFcad;

        const cmdOk = api.setExportCommand(active, "feruscad export custom.fcad teeth=54", token) &&
          document.getElementById("demo-export").textContent === "feruscad export custom.fcad teeth=54";
        const srcOk = api.setSourceText(active, "// custom\ninput teeth: Int = 54 in 24..=60\n", token) &&
          document.getElementById("demo-source").textContent.includes("teeth: Int = 54");
        const chkOk = api.setCheckText(active, "holds custom: 0\nok, checked in 1 ms\n", token) &&
          document.getElementById("demo-check").textContent.includes("holds custom: 0");

        // restore original text
        api.setExportCommand(active, origCmd, token);
        api.setSourceText(active, origSrc, token);
        api.setCheckText(active, origChk, token);

        return {
          wrongSlugIgnored,
          staleTokenIgnored,
          partialRejected,
          happyPath:
            dlSetA && dlSetB && dlCleared &&
            href3mfA === blob3mfA && hrefFcadA === blobFcadA &&
            keptUnchanged && clearedRevoked && restoredHrefs &&
            cmdOk && srcOk && chkOk,
        };
      } finally {
        URL.revokeObjectURL = realRevoke;
      }
    }, firstToken);
    assert.equal(hookChecks.wrongSlugIgnored, true, "stale slug hook calls must be ignored");
    assert.equal(hookChecks.staleTokenIgnored, true, "ABA stale selectionToken hook calls must be ignored");
    assert.equal(hookChecks.partialRejected, true, "partial setDownloads overrides must throw TypeError");
    assert.equal(hookChecks.happyPath, true, "happy-path Stage 2 hooks and blob URL cleanup must succeed");

    // verify cadToken invalidates an in-flight loadCadDownloads() fetch when custom overrides arrive, and Reset restores it
    const activeForCad = await page.evaluate(() => window.FERUSCAD_SHOWCASE.getActiveSlug());
    if (existsSync(join(SITE_DIR, "demos", activeForCad, "downloads", "downloads.json"))) {
      const cadRaceOk = await page.evaluate(async () => {
        const api = window.FERUSCAD_SHOWCASE;
        const slug = api.getActiveSlug();
        const token = api.getSelectionToken();
        const menu = document.getElementById("demo-cad-menu");
        const list = document.getElementById("demo-cad-list");

        // trigger a fresh loadCadDownloads() fetch, then immediately apply custom overrides before it resolves
        api.setDownloads(slug, null, token);
        const b1 = URL.createObjectURL(new Blob(["3mf"]));
        const b2 = URL.createObjectURL(new Blob(["fcad"]));
        api.setDownloads(slug, { threemfUrl: b1, fcadUrl: b2 }, token);

        await new Promise((resolve) => setTimeout(resolve, 250));
        const hiddenDuringOverride = menu.hidden && !menu.open && list.children.length === 0;

        // restore defaults and wait for loadCadDownloads() to repopulate
        api.setDownloads(slug, null, token);
        const deadline = Date.now() + 3000;
        while (Date.now() < deadline && (menu.hidden || list.children.length === 0)) {
          await new Promise((resolve) => setTimeout(resolve, 30));
        }
        const restoredAfterReset = !menu.hidden && list.children.length >= 6;
        return { hiddenDuringOverride, restoredAfterReset };
      });
      assert.equal(cadRaceOk.hiddenDuringOverride, true, "in-flight loadCadDownloads must not repopulate #demo-cad-menu while custom overrides are active");
      assert.equal(cadRaceOk.restoredAfterReset, true, "clearing custom overrides must restore #demo-cad-menu");
    }

    assert.deepEqual(errors, [], `${vp.name} browser/network errors: ${errors.join("; ")}`);
    await context.close();
    console.log(`PASS ${vp.name} (${vp.width}x${vp.height}): all ${DEMOS.length} demos verified`);
  }

  // Short iPhone viewport checks (390x664 Safari bars + 375x667 iPhone SE): sticky 3D preview while adjusting LAST slider, no scroll traps, clean unstick, top-left dropdown in place, phone-stand assembly
  for (const vp of SHORT_IPHONE_VIEWPORTS) {
    const errors = [];
    const context = await browser.newContext({
      viewport: { width: vp.width, height: vp.height },
      hasTouch: vp.hasTouch,
      isMobile: vp.isMobile,
    });
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
    page.on("response", (res) => {
      if (res.status() < 400) return;
      if (res.status() === 404) {
        try {
          if (isOptionalAbsentCadManifest(new URL(res.url()).pathname)) return;
        } catch {}
      }
      errors.push(`HTTP ${res.status()} ${res.url()}`);
    });

    await page.goto(`${origin}/`, { waitUntil: "networkidle" });

    for (const check of [
      { slug: "drawer-organizer", lastParam: "wall", nextVal: "3.4", nextDisplay: "3.4 mm" },
      { slug: "cable-organizer", lastParam: "base", nextVal: "5", nextDisplay: "5 mm" },
      { slug: "battery-tray", lastParam: "wall", nextVal: "3", nextDisplay: "3 mm" },
      { slug: "plant-pot", lastParam: "wall", nextVal: "3.4", nextDisplay: "3.4 mm" },
      { slug: "phone-stand", lastParam: "lip", nextVal: "16", nextDisplay: "16 mm" },
    ]) {
      await page.click(`#d-${check.slug}`);
      await page.waitForFunction(
        (slug) => {
          const frame = document.getElementById("demo-view");
          const doc = frame?.contentDocument;
          return document.getElementById(`d-${slug}`)?.getAttribute("aria-selected") === "true" &&
            frame.contentWindow.location.pathname.endsWith(`/demos/${slug}/viewer.html`) &&
            doc?.readyState === "complete" &&
            doc?.getElementById("fcad-model-select")?.value === slug;
        },
        check.slug,
      );

      // scroll so the LAST slider sits comfortably at the bottom of the short iPhone viewport while sticky viewer stays pinned at top
      const stickyState = await page.evaluate((param) => {
        const panel = document.getElementById("customize-panel");
        const field = document.querySelector(`#demo-params .param-field[data-param="${param}"]`);
        const stage = document.querySelector(".bench > .stage");
        if (field.nextElementSibling) throw new Error(`${param} must be the last control`);
        const fieldDocTop = field.getBoundingClientRect().top + window.scrollY;
        const fieldHeight = field.getBoundingClientRect().height;
        const targetScroll = Math.max(0, fieldDocTop + fieldHeight - window.innerHeight + 16);
        window.scrollTo({ top: targetScroll, behavior: "instant" });

        const stageRect = stage.getBoundingClientRect();
        const fieldRect = field.getBoundingClientRect();
        const stageStyle = getComputedStyle(stage);
        const panelStyle = getComputedStyle(panel);
        const shield = stage.querySelector(".shield");
        const shieldRect = shield ? shield.getBoundingClientRect() : null;
        return {
          position: stageStyle.position,
          panelOverflowY: panelStyle.overflowY,
          scrollWidth: document.documentElement.scrollWidth,
          innerWidth: window.innerWidth,
          innerHeight: window.innerHeight,
          stageTop: stageRect.top,
          stageBottom: stageRect.bottom,
          stageHeight: stageRect.height,
          fieldTop: fieldRect.top,
          fieldBottom: fieldRect.bottom,
          shieldTopOffset: shieldRect ? shieldRect.top - stageRect.top : null,
        };
      }, check.lastParam);

      assert.equal(stickyState.position, "sticky", `${vp.name} (${check.slug}): .stage must be position:sticky`);
      assert.equal(stickyState.panelOverflowY, "visible", `${vp.name} (${check.slug}): Customize panel must not be a nested scroll trap`);
      assert.ok(stickyState.scrollWidth <= stickyState.innerWidth, `${vp.name} (${check.slug}): horizontal overflow`);
      assert.ok(stickyState.stageTop >= -1 && stickyState.stageTop <= 4,
        `${vp.name} (${check.slug}): sticky stage should pin at top, got top=${stickyState.stageTop}`);
      assert.ok(stickyState.stageHeight >= 240 && stickyState.stageHeight <= 301,
        `${vp.name} (${check.slug}): compact sticky stage height expected 240..301px, got ${stickyState.stageHeight}`);
      assert.ok(stickyState.fieldTop >= stickyState.stageBottom - 1 && stickyState.fieldBottom <= stickyState.innerHeight + 1,
        `${vp.name} (${check.slug}): last slider (${stickyState.fieldTop}..${stickyState.fieldBottom}) must be visible below sticky viewer (bottom=${stickyState.stageBottom}) in ${stickyState.innerHeight}px viewport`);
      assert.ok(stickyState.shieldTopOffset !== null && stickyState.shieldTopOffset >= 40,
        `${vp.name} (${check.slug}): touch shield must start below top-left model dropdown (offset=${stickyState.shieldTopOffset})`);

      // adjust the LAST slider right there while sticky viewer is visible
      const hasWasm = existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"));
      const origLastVal = await page.locator(`#demo-params input[data-param="${check.lastParam}"]`).inputValue();
      await page.locator(`#demo-params input[data-param="${check.lastParam}"]`).evaluate((el, { val, run }) => {
        el.value = val;
        el.dispatchEvent(new Event("input", { bubbles: true }));
        if (run) el.dispatchEvent(new Event("change", { bubbles: true }));
      }, { val: check.nextVal, run: hasWasm });
      if (hasWasm) {
        await page.waitForFunction(
          () => document.getElementById("playground-status")?.dataset.state === "ready",
          null,
          { timeout: 30000 },
        );
      }
      const afterChange = await page.evaluate(() => {
        const stage = document.querySelector(".bench > .stage").getBoundingClientRect();
        const last = document.querySelector(".params-grid .param-field:last-child").getBoundingClientRect();
        return stage.top >= -1 && stage.top <= 4 && last.top >= stage.bottom && last.bottom <= innerHeight &&
          document.documentElement.scrollWidth <= innerWidth;
      });
      assert.ok(afterChange, `${vp.name} ${check.slug}: viewer and last control must stay visible after input`);
      const readout = await page.locator(`#demo-params .param-field[data-param="${check.lastParam}"] .param-value`).textContent();
      assert.equal(readout.trim(), check.nextDisplay, `${vp.name} (${check.slug}): last slider readout mismatch`);

      if (SCREENSHOT_DIR) {
        await page.screenshot({ path: join(SCREENSHOT_DIR, `${vp.name}-${check.slug}-sticky-last-slider.png`), fullPage: false });
      }

      if (!hasWasm) {
        // return to default immediately before fast debounce fires so clean checkout makes zero WASM requests
        await page.locator(`#demo-params input[data-param="${check.lastParam}"]`).evaluate((el, val) => {
          el.value = val;
          el.dispatchEvent(new Event("input", { bubbles: true }));
        }, origLastVal);
      }

      // confirm sticky viewer unsticks cleanly when scrolling past .bench to the cards below
      const unstuck = await page.evaluate(() => {
        const install = document.getElementById("install");
        install.scrollIntoView({ behavior: "instant", block: "start" });
        const stageRect = document.querySelector(".bench > .stage").getBoundingClientRect();
        return { stageBottom: stageRect.bottom };
      });
      assert.ok(unstuck.stageBottom <= 2, `${vp.name} (${check.slug}): sticky stage must unstick when scrolled past .bench (bottom=${unstuck.stageBottom})`);

      if (check.slug === "phone-stand" && SCREENSHOT_DIR && vp.name === "iphone-safari") {
        await page.evaluate(() => {
          document.getElementById("phone-stand-guide").scrollIntoView({ behavior: "instant", block: "start" });
        });
        await page.screenshot({ path: join(SCREENSHOT_DIR, `${vp.name}-phone-stand-assembly.png`), fullPage: false });
      }

      // confirm top-left viewer dropdown switches models IN PLACE while scrolled at the sticky bench
      await page.evaluate(() => {
        document.querySelector(".bench").scrollIntoView({ behavior: "instant", block: "start" });
      });
      if (hasWasm) {
        await page.click("#playground-reset");
        await page.waitForFunction(
          (slug) => document.getElementById("demo-view").contentWindow.location.pathname.endsWith(`/demos/${slug}/viewer.html`),
          check.slug,
        );
      }
      const switchTarget = check.slug === "drawer-organizer" ? "wall-bracket" : "drawer-organizer";
      const scrollBeforePick = await page.evaluate(() => window.scrollY);
      await page.waitForFunction(() => !!document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select"));
      await page.evaluate((slug) => {
        const select = document.getElementById("demo-view").contentDocument.getElementById("fcad-model-select");
        select.value = slug;
        select.dispatchEvent(new Event("change", { bubbles: true }));
      }, switchTarget);
      await page.waitForFunction(
        (slug) => window.FERUSCAD_SHOWCASE.getActiveSlug() === slug &&
          document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select")?.value === slug,
        switchTarget,
      );
      const scrollAfterPick = await page.evaluate(() => window.scrollY);
      assert.ok(
        Math.abs(scrollAfterPick - scrollBeforePick) < 120,
        `${vp.name}: viewer dropdown switch jumped scroll (${scrollBeforePick} -> ${scrollAfterPick})`,
      );
    }

    // verify mobile slider touch ergonomics on narrow iPhone layouts (drawer-organizer)
    {
      await page.click("#d-drawer-organizer");
      await page.waitForFunction(
        () => document.getElementById("d-drawer-organizer")?.getAttribute("aria-selected") === "true" &&
          document.querySelectorAll("#demo-params input.param-range").length >= 4,
      );
      await page.evaluate(() => {
        const bench = document.querySelector(".bench");
        const benchTop = bench.getBoundingClientRect().top + window.scrollY;
        window.scrollTo({ top: benchTop + 80, behavior: "instant" });
      });

      const geometry = await page.evaluate(() => {
        const stage = document.querySelector(".bench > .stage").getBoundingClientRect();
        const fields = [...document.querySelectorAll("#demo-params .param-field")];
        const rows = fields.map((field) => {
          const range = field.querySelector("input.param-range");
          const row = field.querySelector(".param-row");
          const bounds = field.querySelector(".param-bounds");
          const cs = getComputedStyle(range);
          const rr = range.getBoundingClientRect();
          const rowRect = row.getBoundingClientRect();
          const boundsRect = bounds.getBoundingClientRect();
          return {
            name: field.dataset.param,
            rangeTop: rr.top,
            rangeBottom: rr.bottom,
            rangeHeight: rr.height,
            rowBottom: rowRect.bottom,
            boundsTop: boundsRect.top,
            thumbPx: parseFloat(cs.getPropertyValue("--thumb")),
            trackPx: parseFloat(cs.getPropertyValue("--track-h")),
            touchAction: cs.touchAction,
          };
        });
        return {
          stageTop: stage.top,
          stageBottom: stage.bottom,
          rows,
        };
      });
      assert.ok(geometry.stageTop >= -1 && geometry.stageTop <= 4, `${vp.name}: sticky preview must stay visible during slider check`);
      for (let i = 0; i < geometry.rows.length; i += 1) {
        const cur = geometry.rows[i];
        assert.ok(cur.rangeHeight >= 44, `${vp.name}: ${cur.name} slider height ${cur.rangeHeight}px < 44px`);
        assert.ok(cur.thumbPx >= 26, `${vp.name}: ${cur.name} mobile thumb ${cur.thumbPx}px too small`);
        assert.ok(cur.trackPx > 0 && cur.trackPx <= 6, `${vp.name}: ${cur.name} track ${cur.trackPx}px must stay slim`);
        assert.equal(cur.touchAction, "pan-y", `${vp.name}: ${cur.name} must allow vertical pan-y scrolling`);
        assert.ok(cur.rangeTop >= cur.rowBottom - 0.5, `${vp.name}: ${cur.name} label row overlaps slider touch area`);
        assert.ok(cur.boundsTop >= cur.rangeBottom - 0.5, `${vp.name}: ${cur.name} bounds overlap slider touch area`);
        if (i > 0) {
          const prev = geometry.rows[i - 1];
          const separation = cur.rangeTop - prev.rangeBottom;
          assert.ok(separation >= 40, `${vp.name}: sliders ${prev.name} and ${cur.name} separated by only ${separation.toFixed(1)}px`);
        }
      }

      const hasWasm = existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"));
      if (!hasWasm) {
        // a clean checkout has no modeler, and its load error would move the sliders between drags
        await page.evaluate(() => {
          window.Worker = class SilentWorker {
            postMessage() {}
            terminate() {}
          };
        });
      }
      const cdp = await context.newCDPSession(page);
      const touchDrag = async (points) => {
        const [first, ...rest] = points;
        await cdp.send("Input.dispatchTouchEvent", {
          type: "touchStart",
          touchPoints: [{ x: Math.round(first.x), y: Math.round(first.y), id: 1 }],
        });
        for (const pt of rest) {
          await cdp.send("Input.dispatchTouchEvent", {
            type: "touchMove",
            touchPoints: [{ x: Math.round(pt.x), y: Math.round(pt.y), id: 1 }],
          });
        }
        const last = points[points.length - 1];
        await cdp.send("Input.dispatchTouchEvent", {
          type: "touchEnd",
          touchPoints: [],
          changedTouches: [{ x: Math.round(last.x), y: Math.round(last.y), id: 1 }],
        });
      };

      const readAllSliderValues = () =>
        page.evaluate(() =>
          Object.fromEntries(
            [...document.querySelectorAll("#demo-params input.param-range")].map((el) => [el.dataset.param, Number(el.value)]),
          ),
        );

      const getRect = (name) =>
        page.locator(`#demo-params input.param-range[data-param="${name}"]`).evaluate((el) => {
          const r = el.getBoundingClientRect();
          return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height };
        });

      const before = await readAllSliderValues();

      // 1) Touch starts 16px ABOVE the slim track center on "depth" (middle slider) and drags right -> only "depth" changes
      const depthRect = await getRect("depth");
      const depthMidY = (depthRect.top + depthRect.bottom) / 2;
      await touchDrag([
        { x: depthRect.left + depthRect.width * 0.25, y: depthMidY - 16 },
        { x: depthRect.left + depthRect.width * 0.55, y: depthMidY - 16 },
        { x: depthRect.left + depthRect.width * 0.72, y: depthMidY - 15 },
      ]);
      const afterAbove = await readAllSliderValues();
      assert.ok(afterAbove.depth > before.depth, `${vp.name}: touch 16px above track must move depth (${before.depth} -> ${afterAbove.depth})`);
      assert.equal(afterAbove.width, before.width, `${vp.name}: touch above depth must not change adjacent width slider`);
      assert.equal(afterAbove.height, before.height, `${vp.name}: touch above depth must not change adjacent height slider`);

      // 2) Touch starts 16px BELOW the slim track center on "depth" and drags left -> only "depth" changes
      await touchDrag([
        { x: depthRect.left + depthRect.width * 0.72, y: depthMidY + 16 },
        { x: depthRect.left + depthRect.width * 0.45, y: depthMidY + 16 },
        { x: depthRect.left + depthRect.width * 0.22, y: depthMidY + 15 },
      ]);
      const afterBelow = await readAllSliderValues();
      assert.ok(afterBelow.depth < afterAbove.depth, `${vp.name}: touch 16px below track must move depth (${afterAbove.depth} -> ${afterBelow.depth})`);
      assert.equal(afterBelow.width, before.width, `${vp.name}: touch below depth must not change adjacent width slider`);
      assert.equal(afterBelow.height, before.height, `${vp.name}: touch below depth must not change adjacent height slider`);

      // 3) Drag near BOTH ends on "width" (min=80, max=220) -> reaches exact ends without moving adjacent sliders
      const widthRect = await getRect("width");
      const widthMidY = (widthRect.top + widthRect.bottom) / 2;
      await touchDrag([
        { x: widthRect.left + widthRect.width * 0.35, y: widthMidY - 12 },
        { x: widthRect.left + 8, y: widthMidY - 12 },
        { x: widthRect.left - 8, y: widthMidY - 12 },
      ]);
      const afterMin = await readAllSliderValues();
      assert.equal(afterMin.width, 80, `${vp.name}: dragging to left end must reach min (80), got ${afterMin.width}`);
      assert.equal(afterMin.depth, afterBelow.depth, `${vp.name}: left-end drag on width must not change adjacent depth slider`);

      await touchDrag([
        { x: widthRect.left + widthRect.width * 0.65, y: widthMidY + 12 },
        { x: widthRect.right - 8, y: widthMidY + 12 },
        { x: widthRect.right + 8, y: widthMidY + 12 },
      ]);
      const afterMax = await readAllSliderValues();
      assert.equal(afterMax.width, 220, `${vp.name}: dragging to right end must reach max (220), got ${afterMax.width}`);
      assert.equal(afterMax.depth, afterBelow.depth, `${vp.name}: right-end drag on width must not change adjacent depth slider`);

      // 4) Vertical swipe starting right on top of a slider must scroll the page WITHOUT changing any slider
      const scrollBefore = await page.evaluate(() => window.scrollY);
      const valuesBeforeScroll = await readAllSliderValues();
      const scrollRect = await getRect("depth");
      const scrollX = scrollRect.left + scrollRect.width * 0.85;
      const scrollY0 = (scrollRect.top + scrollRect.bottom) / 2;
      await touchDrag([
        { x: scrollX, y: scrollY0 },
        { x: scrollX + 1, y: scrollY0 - 24 },
        { x: scrollX + 2, y: scrollY0 - 64 },
        { x: scrollX + 2, y: scrollY0 - 110 },
        { x: scrollX + 1, y: scrollY0 - 150 },
      ]);
      await page.waitForTimeout(120);
      const scrollAfter = await page.evaluate(() => window.scrollY);
      const valuesAfterScroll = await readAllSliderValues();
      assert.ok(
        scrollAfter > scrollBefore + 30,
        `${vp.name}: vertical swipe over slider must scroll page (${scrollBefore} -> ${scrollAfter})`,
      );
      assert.deepEqual(
        valuesAfterScroll,
        valuesBeforeScroll,
        `${vp.name}: vertical scroll over slider must not change any slider value`,
      );

      if (SCREENSHOT_DIR) {
        await page.evaluate(() => {
          const bench = document.querySelector(".bench");
          const benchTop = bench.getBoundingClientRect().top + window.scrollY;
          window.scrollTo({ top: benchTop + 80, behavior: "instant" });
        });
        await page.screenshot({ path: join(SCREENSHOT_DIR, `${vp.name}-mobile-sliders-touch.png`), fullPage: false });
      }

      if (hasWasm) {
        await page.click("#playground-reset");
        await page.waitForFunction(() => document.getElementById("playground-status")?.dataset.state === "idle");
      } else {
        // restore defaults before fast debounce fires on clean checkout
        for (const [param, val] of Object.entries(before)) {
          await page.locator(`#demo-params input.param-range[data-param="${param}"]`).evaluate((el, v) => {
            el.value = String(v);
            el.dispatchEvent(new Event("input", { bubbles: true }));
          }, val);
        }
      }
      await cdp.detach();
    }

    assert.deepEqual(errors, [], `${vp.name} browser/network errors: ${errors.join("; ")}`);
    await context.close();
    console.log(`PASS ${vp.name} (${vp.width}x${vp.height}): sticky preview, last-slider visibility, touch sliders, unstick & dropdown verified`);
  }

  // Regression (P2 #1): delayed model.fcad fetch after a slider change must NOT overwrite newer Code edits or downloads
  {
    const errors = [];
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));

    let releaseModelFetch;
    const modelGate = new Promise((resolveGate) => {
      releaseModelFetch = resolveGate;
    });
    let interceptedCount = 0;
    await page.route("**/demos/drawer-organizer/model.fcad", async (route) => {
      interceptedCount += 1;
      await modelGate;
      await route.continue();
    });

    await page.goto(`${origin}/`, { waitUntil: "domcontentloaded" });
    await page.waitForSelector('#demo-params input[data-param="width"]');

    // trigger a slider rebuild while demos/drawer-organizer/model.fcad is still in flight
    await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
      el.value = "200";
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    });

    // before the delayed fetch resolves, switch to Code and write newer user edits
    const newerCode = '// newer user edit\nfn build() -> Result<Design> {\n    let b = rounded_rectangle(width: 30mm, height: 30mm, radius: 4mm)?.extrude(20mm)?\n    design(parts: [part("b", b)?])\n}\n';
    await page.click("#code-tab");
    await page.locator("#demo-editor").evaluate((el, src) => {
      el.value = src;
      el.dispatchEvent(new Event("input", { bubbles: true }));
    }, newerCode);

    // release the delayed model.fcad fetches and give any stale build plenty of time to misbehave
    releaseModelFetch();
    await page.waitForTimeout(700);

    const lateState = await page.evaluate(() => ({
      editorVal: document.getElementById("demo-editor").value,
      sourceText: document.getElementById("demo-source").textContent,
      statusState: document.getElementById("playground-status").dataset.state,
      disabled3mf: document.getElementById("demo-3mf").getAttribute("aria-disabled"),
      disabledFcad: document.getElementById("demo-get").getAttribute("aria-disabled"),
      href3mf: document.getElementById("demo-3mf").getAttribute("href"),
    }));
    assert.ok(interceptedCount >= 2, `expected both initial and slider model.fcad fetches to be intercepted, got ${interceptedCount}`);
    assert.equal(lateState.editorVal, newerCode, "late source fetch must not overwrite newer Code edits");
    assert.equal(lateState.sourceText, newerCode, "late source fetch must not overwrite syntax highlight");
    assert.equal(lateState.statusState, "dirty", "late source fetch must not launch stale slider rebuild over dirty code");
    assert.equal(lateState.disabled3mf, "true", "downloads must remain disabled for unrun dirty code");
    assert.equal(lateState.disabledFcad, "true");
    assert.equal(lateState.href3mf, null, "dirty edits must leave no stale download link");
    assert.deepEqual(errors, [], `late-source regression errors: ${errors.join("; ")}`);
    await context.close();
    console.log("PASS late-source regression: delayed fetch did not clobber newer Code edits");
  }

  // Regression (R2 P2 #1): delayed slider fetch completing before initial fetch after Reset must NOT leave the editor empty
  {
    const errors = [];
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));

    const pending = [];
    await page.route("**/demos/drawer-organizer/model.fcad", async (route) => {
      await new Promise((resolveGate) => pending.push(resolveGate));
      await route.continue();
    });

    await page.goto(`${origin}/`, { waitUntil: "domcontentloaded" });
    await page.waitForSelector('#demo-params input[data-param="width"]');
    await page.waitForFunction(() => !!document.getElementById("playground-reset"));

    // move slider to trigger second model.fcad fetch, then immediately click Reset
    await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
      el.value = "200";
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    });
    const waitDeadline = Date.now() + 5000;
    while (pending.length < 2 && Date.now() < waitDeadline) {
      await page.waitForTimeout(20);
    }
    assert.ok(pending.length >= 2, `expected >= 2 intercepted model.fcad fetches, got ${pending.length}`);
    await page.click("#playground-reset");

    // release slider fetch (#2) BEFORE initial page fetch (#1)
    pending[1]();
    await page.waitForTimeout(80);
    pending[0]();
    for (let i = 2; i < pending.length; i += 1) pending[i]();

    await page.waitForFunction(
      () => (document.getElementById("demo-editor")?.value || "").includes("input width: Length = 140mm"),
      null,
      { timeout: 5000 },
    );
    const afterReset = await page.evaluate(() => ({
      editorVal: document.getElementById("demo-editor").value,
      sourceText: document.getElementById("demo-source").textContent,
      statusState: document.getElementById("playground-status").dataset.state,
      resetDisabled: document.getElementById("playground-reset").disabled,
    }));
    assert.ok(afterReset.editorVal.includes("input width: Length = 140mm"), "editor must be populated after Reset when slider fetch resolves first");
    assert.ok(afterReset.sourceText.includes("input width: Length = 140mm"), "highlighted source must match after Reset");
    assert.equal(afterReset.statusState, "idle");
    assert.equal(afterReset.resetDisabled, true);
    assert.deepEqual(errors, [], `reset-order regression errors: ${errors.join("; ")}`);
    await context.close();
    console.log("PASS reset-order regression: editor populated even when slider fetch resolves before initial fetch");
  }

  // Regression (R2 P2 #2): pressing Run before initial source fetch completes must NOT silently abort when page fetch resolves first
  if (existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"))) {
    const errors = [];
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));

    const pending = [];
    await page.route("**/demos/drawer-organizer/model.fcad", async (route) => {
      await new Promise((resolveGate) => pending.push(resolveGate));
      await route.continue();
    });

    await page.goto(`${origin}/`, { waitUntil: "domcontentloaded" });
    await page.waitForSelector("#code-tab");
    await page.click("#code-tab");
    await page.click("#playground-run");

    const waitDeadline = Date.now() + 5000;
    while (pending.length < 2 && Date.now() < waitDeadline) {
      await page.waitForTimeout(20);
    }
    assert.ok(pending.length >= 2, `expected >= 2 intercepted model.fcad fetches for early Run, got ${pending.length}`);

    // release initial page fetch (#1) BEFORE Run's fetch (#2)
    pending[0]();
    await page.waitForFunction(
      () => (document.getElementById("demo-editor")?.value || "").includes("input width: Length = 140mm"),
      null,
      { timeout: 5000 },
    );
    pending[1]();
    for (let i = 2; i < pending.length; i += 1) pending[i]();

    await page.waitForFunction(
      () => document.getElementById("playground-status")?.dataset.state === "ready",
      null,
      { timeout: 30000 },
    );
    const runState = await page.evaluate(() => ({
      statusState: document.getElementById("playground-status").dataset.state,
      href3mf: document.getElementById("demo-3mf").getAttribute("href"),
    }));
    assert.equal(runState.statusState, "ready", "early Run must complete build instead of silently stopping");
    assert.ok(runState.href3mf.startsWith("blob:"), "early Run must produce rebuilt .3mf download");
    assert.deepEqual(errors, [], `early-run regression errors: ${errors.join("; ")}`);
    await context.close();
    console.log("PASS early-run regression: Run completed even when initial page fetch resolved first");
  }

  // Regression: .fcad doc-comment spacing and custom user spacing are preserved across Code, sliders, .fcad download, and Reset
  if (existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"))) {
    const errors = [];
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    page.setDefaultTimeout(20000);
    page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));

    const expectedDrawer = readFileSync(join(SITE_DIR, "demos", "drawer-organizer", "model.fcad"), "utf8");
    await page.goto(`${origin}/`, { waitUntil: "networkidle" });
    await page.click("#code-tab");
    await page.waitForFunction(
      () => (document.getElementById("demo-editor")?.value || "").includes("input width: Length = 140mm"),
    );

    const initialCode = await page.evaluate(() => ({
      editor: document.getElementById("demo-editor").value,
      highlight: document.getElementById("demo-source").textContent,
    }));
    assert.equal(initialCode.editor, expectedDrawer, "Code editor must preserve exact example blank-line spacing");
    assert.equal(initialCode.highlight, expectedDrawer, "Highlighted code must preserve exact example blank-line spacing");

    // slider update must patch only the overridden literal and keep all blank lines in editor + downloaded .fcad
    await page.click("#customize-tab");
    await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
      el.value = "160";
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await page.waitForFunction(
      () => document.getElementById("playground-status")?.dataset.state === "ready" &&
        document.getElementById("demo-get")?.getAttribute("href")?.startsWith("blob:"),
      null,
      { timeout: 30000 },
    );
    const expectedSlid = expectedDrawer.replace(
      "input width: Length = 140mm in 80mm..=220mm",
      "input width: Length = 160mm in 80mm..=220mm",
    );
    const afterSlide = await page.evaluate(async () => {
      const fcadHref = document.getElementById("demo-get").getAttribute("href");
      const downloaded = await (await fetch(fcadHref)).text();
      return {
        editor: document.getElementById("demo-editor").value,
        highlight: document.getElementById("demo-source").textContent,
        downloaded,
      };
    });
    assert.equal(afterSlide.editor, expectedSlid, "Slider update must preserve doc-comment blank lines in editor");
    assert.equal(afterSlide.highlight, expectedSlid, "Slider update must preserve doc-comment blank lines in highlight");
    assert.equal(afterSlide.downloaded, expectedSlid, "Slider update must preserve doc-comment blank lines in .fcad download");

    // custom user spacing/comment edits must stay untouched across Run, subsequent slider updates, and download
    const customUserCode = expectedSlid.replace(
      "fn build() -> Result<Design> {",
      "// user custom note\n\n\nfn build() -> Result<Design> {",
    );
    await page.click("#code-tab");
    await page.locator("#demo-editor").evaluate((el, src) => {
      el.value = src;
      el.dispatchEvent(new Event("input", { bubbles: true }));
    }, customUserCode);
    await page.click("#playground-run");
    await page.waitForFunction(
      () => document.getElementById("playground-status")?.dataset.state === "ready" &&
        document.getElementById("demo-get")?.getAttribute("href")?.startsWith("blob:"),
      null,
      { timeout: 30000 },
    );
    const afterCustomRun = await page.evaluate(async () => {
      const fcadHref = document.getElementById("demo-get").getAttribute("href");
      const downloaded = await (await fetch(fcadHref)).text();
      return {
        editor: document.getElementById("demo-editor").value,
        downloaded,
      };
    });
    assert.equal(afterCustomRun.editor, customUserCode, "Run must not reformat user spacing or comments");
    assert.equal(afterCustomRun.downloaded, customUserCode, "Downloaded .fcad must not reformat user spacing or comments");

    // slider update on top of custom code keeps user custom spacing
    await page.click("#customize-tab");
    await page.locator('#demo-params input[data-param="depth"]').evaluate((el) => {
      el.value = "110";
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await page.waitForFunction(
      () => document.getElementById("playground-status")?.dataset.state === "ready" &&
        (document.getElementById("demo-editor")?.value || "").includes("input depth: Length = 110mm"),
      null,
      { timeout: 30000 },
    );
    const expectedCustomSlid = customUserCode.replace(
      "input depth: Length = 100mm in 80mm..=220mm",
      "input depth: Length = 110mm in 80mm..=220mm",
    );
    const afterCustomSlide = await page.evaluate(async () => {
      const fcadHref = document.getElementById("demo-get").getAttribute("href");
      const downloaded = await (await fetch(fcadHref)).text();
      return {
        editor: document.getElementById("demo-editor").value,
        downloaded,
      };
    });
    assert.equal(afterCustomSlide.editor, expectedCustomSlid, "Slider after custom Code edit must keep user spacing");
    assert.equal(afterCustomSlide.downloaded, expectedCustomSlid, "Download after custom Code + slider must keep user spacing");

    // Reset restores exact example source and spacing
    await page.click("#playground-reset");
    await page.waitForFunction(
      () => document.getElementById("playground-status")?.dataset.state === "idle",
      null,
      { timeout: 5000 },
    );
    const afterReset = await page.evaluate(() => ({
      editor: document.getElementById("demo-editor").value,
      highlight: document.getElementById("demo-source").textContent,
    }));
    assert.equal(afterReset.editor, expectedDrawer, "Reset must restore exact example source and spacing");
    assert.equal(afterReset.highlight, expectedDrawer, "Reset must restore exact highlighted source and spacing");
    assert.deepEqual(errors, [], `spacing regression errors: ${errors.join("; ")}`);
    await context.close();
    console.log("PASS spacing regression: example and user spacing preserved across Code, Run, sliders, .fcad download, and Reset");
  }

  // the model shows before its checks end, and nothing unchecked can be downloaded or stay on screen
  if (existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"))) {
    const checkEarlyPreview = async (vp) => {
      const errors = [];
      const wasmRequests = [];
      const context = await browser.newContext({
        viewport: { width: vp.width, height: vp.height },
        hasTouch: vp.hasTouch,
        isMobile: vp.isMobile,
      });
      context.on("request", (req) => {
        if (req.url().includes("feruscad_model.wasm")) wasmRequests.push(req.url());
      });
      const page = await context.newPage();
      page.setDefaultTimeout(30000);
      page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
      // hold the checks of a build that is on screen, or refuse them, so that their order is certain
      await page.addInitScript(noteShownModels);
      await page.addInitScript(() => {
        const RealWorker = window.Worker;
        window.modelWorkers = 0;
        window.modelSteps = [];
        window.heldChecks = [];
        const { createObjectURL } = URL;
        URL.createObjectURL = (blob) => {
          const url = createObjectURL.call(URL, blob);
          if (blob.type.startsWith("text/html")) window.newestViewer = url;
          return url;
        };
        window.releaseChecks = () => {
          window.holdChecks = false;
          window.holdPreviews = false;
          for (const send of window.heldChecks.splice(0)) send();
        };
        window.Worker = class GatedWorker extends RealWorker {
          constructor(...args) {
            super(...args);
            window.modelWorkers += 1;
          }

          postMessage(message) {
            window.modelSteps.push(message.op);
            const send = () => {
              if (message.op === "finish" && window.failChecks) {
                window.failChecks = false;
                this.onmessage({ data: { protocol: message.protocol, id: message.id, op: message.op, error: "worker timed out" } });
                return;
              }
              if (message.op !== "finish" || !window.refuseChecks) return super.postMessage(message);
              window.refuseChecks = false;
              const summary = { check_text: "refused: walls too thin\n", errors: ["walls too thin"] };
              const result = { ok: false, viewerHtml: "", threemfBytes: new Uint8Array(0), patchedSource: "", summary };
              this.onmessage({ data: { protocol: message.protocol, id: message.id, op: message.op, result } });
            };
            const isHeld = (message.op === "finish" && window.holdChecks) || (message.op === "preview" && window.holdPreviews);
            if (isHeld) window.heldChecks.push(send);
            else send();
          }
        };
      });
      await page.goto(`${origin}/`, { waitUntil: "networkidle" });

      const label = (text) => `${vp.name} early preview: ${text}`;
      const slide = (value, { move = true, release = true, name = "width" } = {}) =>
        page.locator(`#demo-params input[data-param="${name}"]`).evaluate((el, { value, move, release }) => {
          el.value = String(value);
          if (move) el.dispatchEvent(new Event("input", { bubbles: true }));
          if (release) el.dispatchEvent(new Event("change", { bubbles: true }));
        }, { value, move, release });
      const hold = () => page.evaluate(() => { window.holdChecks = true; });
      const statusIs = (state) => page.waitForFunction(
        (state) => document.getElementById("playground-status").dataset.state === state, state);
      const viewerOpens = (slug) => page.waitForFunction((slug) => {
        const frame = document.getElementById("demo-view").contentWindow;
        return frame.location.pathname === `/demos/${slug}/viewer.html` && frame.document.readyState === "complete" && Boolean(frame.fcadViewer);
      }, slug);
      const look = async () => {
        // the view must reach the model that Full screen opens, or the preview while that link is off
        await until(page, async () => {
          const open = document.getElementById("demo-open");
          const frame = document.getElementById("demo-view").contentWindow;
          if (frame.document.readyState !== "complete" || !frame.fcadViewer) return false;
          const wanted = await (await fetch(open.hasAttribute("href") ? open.href : window.newestViewer)).text();
          return await frame.shownModel() === frame.modelOf(wanted);
        });
        return page.evaluate(async () => {
          const link = (id) => document.getElementById(id);
          const frame = link("demo-view").contentWindow;
          const viewer = link("demo-open").hasAttribute("href") ? link("demo-open").href : window.newestViewer;
          return {
            status: link("playground-status").textContent,
            barShown: link("playground-status-bar").dataset.visible === "true",
            progressActive: link("playground-progress").dataset.active === "true",
            busy: link("demo-workbench").getAttribute("aria-busy"),
            width: document.querySelector('#demo-params input[data-param="width"]')?.value,
            viewer,
            page: await frame.shownModel(),
            pages: window.viewerPages,
            swaps: frame.fcadViewer.swaps,
            fullScreen: { href: link("demo-open").getAttribute("href"), disabled: link("demo-open").getAttribute("aria-disabled") },
            files: ["demo-3mf", "demo-get"].map((id) => link(id).getAttribute("href")),
            disabled: ["demo-3mf", "demo-get"].map((id) => link(id).getAttribute("aria-disabled")),
            error: link("playground-error").hidden ? null : link("playground-error-text").textContent,
            checks: link("demo-check").textContent,
            exportCmd: link("demo-export").textContent,
            editor: link("demo-editor").value,
            steps: window.modelSteps.splice(0),
            overflow: document.documentElement.scrollWidth > innerWidth,
          };
        });
      };
      const fullScreenOff = { href: null, disabled: "true" };
      const assertFullScreen = (seen, href, when) =>
        assert.deepEqual(seen.fullScreen, { href, disabled: null }, label(`Full screen opens the checked model ${when}`));
      const assertLocked = (seen, when) => {
        assert.deepEqual(seen.disabled, ["true", "true"], label(`downloads stay off ${when}`));
        assert.deepEqual(seen.files, [null, null], label(`no file is linked ${when}`));
      };

      await page.click("#d-phone-stand");
      await viewerOpens("phone-stand");
      const example = await look();

      // a refusal before any change passed goes back to the example
      await page.evaluate(() => { window.refuseChecks = true; });
      await hold();
      await slide(89);
      await statusIs("checking");
      const firstPreview = await look();
      assert.notEqual(firstPreview.page, example.page);
      assertLocked(firstPreview, "before the first checks");
      assert.deepEqual(firstPreview.fullScreen, fullScreenOff, label("an unchecked model has no Full screen"));
      await page.evaluate(() => document.getElementById("demo-open").click());
      await page.waitForTimeout(200);
      assert.equal(context.pages().length, 1, label("an unchecked model must not open in another tab"));
      await page.evaluate(() => window.releaseChecks());
      await statusIs("error");
      const firstRefusal = await look();
      assert.equal(firstRefusal.page, example.page, label("a refusal returns to the example"));
      assert.equal(firstRefusal.error, "walls too thin");
      assert.equal(firstRefusal.width, "89", label("the refused edit stays"));
      assertLocked(firstRefusal, "after a refusal");
      assertFullScreen(firstRefusal, "demos/phone-stand/viewer.html", "after a refusal");

      // the preview shows while its checks are held, and passing checks do not reload it
      await hold();
      await slide(86);
      await statusIs("checking");
      // wait past the progress delay so the sustained check wait surfaces the one quiet indicator
      await page.waitForFunction(
        () => document.getElementById("playground-progress")?.dataset.active === "true" &&
          document.getElementById("playground-status")?.textContent === "Updating…",
      );
      const preview = await look();
      assert.deepEqual(preview.steps, ["preview", "finish"]);
      assert.equal(preview.status, "Updating…");
      assert.equal(preview.barShown, true);
      assert.equal(preview.progressActive, true);
      assert.equal(preview.busy, "true");
      assert.equal(preview.error, null);
      assert.notEqual(preview.page, firstPreview.page);
      assertLocked(preview, "during the checks");
      assert.deepEqual(preview.fullScreen, fullScreenOff);
      assert.equal(preview.overflow, false);
      await assertCleanPublicCopy(page, label("checking"));
      await page.evaluate(() => window.releaseChecks());
      await statusIs("ready");
      const passed = await look();
      assert.deepEqual([passed.viewer, passed.swaps], [preview.viewer, preview.swaps], label("passing checks must keep the open view"));
      assertFullScreen(passed, passed.viewer, "after its checks");
      assert.deepEqual(passed.disabled, [null, null]);
      assert.ok(passed.files.every((href) => href.startsWith("blob:")));
      assert.equal(passed.exportCmd, "feruscad export phone-stand.fcad width=86mm");

      // a newer value takes the unchecked preview away before its own is ready, by a drag or by one step
      for (const [value, newer, how] of [[89, 85, { release: false }], [90, 84, { move: false }]]) {
        await hold();
        await slide(value);
        await statusIs("checking");
        const unchecked = await look();
        assert.notEqual(unchecked.page, passed.page);
        assert.deepEqual(unchecked.fullScreen, fullScreenOff);
        await page.evaluate(() => { window.holdPreviews = true; });
        await slide(newer, how);
        await statusIs("rebuilding");
        const replaced = await look();
        assert.equal(replaced.page, passed.page, label(`the last good view returns while ${newer} mm builds`));
        assertFullScreen(replaced, replaced.viewer, "during a newer build");
        assertLocked(replaced, "during a newer build");
        await page.evaluate(() => window.releaseChecks());
        await statusIs("ready");
        assert.equal((await look()).exportCmd, `feruscad export phone-stand.fcad width=${newer}mm`);
        await slide(86);
        await statusIs("ready");
        assert.equal((await look()).page, passed.page);
      }

      // a newer edit replaces held checks, without another download of the modeler
      const workersBefore = await page.evaluate(() => window.modelWorkers);
      await page.evaluate(() => {
        window.readyExports = [];
        const status = document.getElementById("playground-status");
        new MutationObserver(() => {
          if (status.dataset.state === "ready") window.readyExports.push(document.getElementById("demo-export").textContent);
        }).observe(status, { attributes: true, attributeFilter: ["data-state"] });
      });
      await hold();
      await slide(84);
      await statusIs("checking");
      await page.evaluate(() => { window.holdChecks = false; });
      // one drag within a single task, so that no pause in it can start a build
      await page.locator('#demo-params input[data-param="width"]').evaluate((el) => {
        for (const width of [83, 81, 80, 82]) {
          el.value = String(width);
          el.dispatchEvent(new Event("input", { bubbles: true }));
        }
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await statusIs("ready");
      await page.evaluate(() => window.releaseChecks());
      const newest = await look();
      assert.equal(newest.exportCmd, "feruscad export phone-stand.fcad width=82mm");
      assert.deepEqual(newest.steps, ["preview", "finish", "preview", "finish"], label("skipped edits never build"));
      assert.deepEqual([...new Set(await page.evaluate(() => window.readyExports))], [newest.exportCmd]);
      assert.equal(await page.evaluate(() => window.modelWorkers), workersBefore + 1, label("held checks give way"));
      assert.equal(wasmRequests.length, 1, label("the modeler downloads once"));

      // a refusal goes back to the last model that passed, and keeps the edit
      const refusedBack = async (seen) => {
        assert.equal(seen.page, newest.page, label("the last good view returns"));
        assertLocked(seen, "after a refusal");
        assertFullScreen(seen, seen.viewer, "after a refusal");
        assert.equal(seen.busy, "false");
        assert.equal(seen.overflow, false);
        await assertCleanPublicCopy(page, label("refused"));
      };
      await page.evaluate(() => { window.refuseChecks = true; });
      await slide(88);
      await statusIs("error");
      const refused = await look();
      assert.deepEqual(refused.steps, ["preview", "finish"]);
      assert.equal(refused.error, "walls too thin");
      assert.match(refused.checks, /refused: walls too thin/);
      assert.equal(refused.width, "88");
      await refusedBack(refused);
      await slide(82);
      await statusIs("ready");
      const returned = await look();
      assert.deepEqual(returned.files, newest.files);
      assert.equal(returned.page, newest.page);
      assert.equal(returned.checks, newest.checks);

      // checks that never answer leave no older report behind
      assert.match(returned.checks, /ok/);
      await page.evaluate(() => { window.failChecks = true; });
      await slide(87);
      await statusIs("error");
      const failed = await look();
      const tooLong = "This model took too long to update. Try simpler dimensions or click Reset to example.";
      assert.equal(failed.error, tooLong);
      assert.equal(failed.checks.trim(), `error: ${tooLong}`, label("Checks tells the same error"));
      assert.doesNotMatch(await page.textContent("#demo-check-summary"), /\bmm\b|passed/i);
      await refusedBack(failed);
      await slide(82);
      await statusIs("ready");
      assert.equal((await look()).checks, newest.checks);

      // parts that really lie in each other show, fail their checks and leave the code alone
      const clash = `/// Width
input width: Length = 20mm in 10mm..=30mm

fn build() -> Result<Design> {
    let one = box(width: width, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let two = box(width: 20mm, depth: 20mm, height: 10mm, center: (5mm, 0mm, 5mm))?
    design(parts: [part("one", one)?, part("two", two)?])
}
`;
      await page.click("#code-tab");
      await page.fill("#demo-editor", clash);
      await page.click("#playground-run");
      await statusIs("error");
      const clashed = await look();
      assert.deepEqual(clashed.steps, ["preview", "finish"], label("only the checks refuse a clash"));
      assert.equal(clashed.editor, clash, label("the code stays after a refusal"));
      assert.ok(clashed.error);
      await refusedBack(clashed);

      // typing while a preview is unchecked takes it off the screen
      await hold();
      await page.fill("#demo-editor", clash.replace("(5mm", "(6mm"));
      await page.click("#playground-run");
      await statusIs("checking");
      assert.notEqual((await look()).page, newest.page);
      await page.locator("#demo-editor").pressSequentially(" ");
      const typed = await look();
      assert.equal(typed.status, "Run to apply edits");
      await refusedBack(typed);

      // Reset and another model drop checks that are still held
      await page.click("#customize-tab");
      await page.click("#playground-reset");
      assert.equal((await look()).page, example.page, label("Reset to example shows the example"));
      await hold();
      await slide(90);
      await statusIs("checking");
      await page.click("#playground-reset");
      await page.evaluate(() => window.releaseChecks());
      const resetAgain = await look();
      assert.equal(resetAgain.page, example.page, label("Reset to example drops held checks"));
      assert.equal(resetAgain.pages, example.pages, label("no edit, refusal or reset may load another viewer page"));
      await hold();
      await slide(91);
      await statusIs("checking");
      await page.click("#d-drawer-organizer");
      await page.evaluate(() => window.releaseChecks());
      await viewerOpens("drawer-organizer");
      await page.waitForTimeout(300);
      const switched = await look();
      assert.equal(switched.barShown, false);
      assertFullScreen(switched, "demos/drawer-organizer/viewer.html", "after a switch of models");
      assert.deepEqual(switched.disabled, [null, null]);
      assert.deepEqual(switched.files, ["demos/drawer-organizer/drawer-organizer.3mf", "demos/drawer-organizer/model.fcad"]);
      assert.match(switched.viewer, /\/demos\/drawer-organizer\/viewer\.html$/);

      // a slow model takes its preview away when a drag starts, and waits for the release
      await page.click("#d-planetary-gearbox");
      await viewerOpens("planetary-gearbox");
      const gearbox = await look();
      await hold();
      await slide(9, { name: "thickness" });
      await statusIs("checking");
      assert.notEqual((await look()).page, gearbox.page);
      await slide(10, { name: "thickness", release: false });
      await page.waitForTimeout(200);
      const dragged = await look();
      assert.equal(dragged.page, gearbox.page, label("a drag of a slow model returns to the last good view"));
      assert.deepEqual(dragged.steps, [], label("a slow model must not build during a drag"));
      assert.equal(dragged.barShown, false);
      assertLocked(dragged, "during a drag");

      assert.equal(wasmRequests.length, 1);
      assert.deepEqual(errors, [], `${vp.name} early preview errors: ${errors.join("; ")}`);
      await context.close();
      console.log(`PASS early preview ${vp.name} (${vp.width}x${vp.height}): order, locked files, newer edits, refusals, failures`);
    };
    await Promise.all([VIEWPORTS[0], ...SHORT_IPHONE_VIEWPORTS].map(checkEarlyPreview));
  }

  // The zoom, pan and orbit of the 3D view stay through rebuilds of one model, and a new model or Reset frames the parts again
  const verifyViewerCamera = async (vp) => {
    const hasWasm = existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"));
    const errors = [];
    const context = await browser.newContext({
      viewport: { width: vp.width, height: vp.height },
      hasTouch: vp.hasTouch,
      isMobile: vp.isMobile,
      // the camera is where it goes at once, without the way there
      reducedMotion: "reduce",
    });
    const page = await context.newPage();
    page.setDefaultTimeout(30000);
    page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
    await page.addInitScript(noteShownModels);
    // each viewer page notes the axes of its first drawn frame, which show the orbit that a person sees first
    await page.addInitScript(() => {
      if (window === window.top) return;
      new MutationObserver((_, observer) => {
        const axes = document.getElementById("axesSvg");
        if (!axes?.childElementCount) return;
        window.firstAxes = axes.innerHTML;
        observer.disconnect();
      }).observe(document, { childList: true, subtree: true });
    });
    // refuses the checks of one build on request, after its preview has shown, or holds them until `startChecks`
    await page.addInitScript(() => {
      if (window !== window.top) return;
      const RealWorker = window.Worker;
      window.Worker = class RefusingWorker extends RealWorker {
        postMessage(message) {
          if (message.op === "finish" && window.holdChecks) {
            window.holdChecks = false;
            window.startChecks = () => super.postMessage(message);
            return;
          }
          if (message.op !== "finish" || !window.refuseChecks) return super.postMessage(message);
          window.refuseChecks = false;
          const summary = { check_text: "refused: walls too thin\n", errors: ["walls too thin"] };
          const result = { ok: false, viewerHtml: "", threemfBytes: new Uint8Array(0), patchedSource: "", summary };
          this.onmessage({ data: { protocol: message.protocol, id: message.id, op: message.op, result } });
        }
      };
    });
    await page.goto(`${origin}/`, { waitUntil: "networkidle" });

    const viewer = page.frameLocator("#demo-view");
    const readView = () => page.evaluate(() => {
      const frame = document.getElementById("demo-view");
      const shield = document.querySelector(".stage .shield");
      return {
        ...JSON.parse(frame.contentWindow.fcadViewer.view()),
        axes: frame.contentDocument.getElementById("axesSvg").innerHTML,
        firstAxes: frame.contentWindow.firstAxes,
        shielded: shield ? !shield.hidden : null,
      };
    });
    // runs `change` and waits until the last model that it asked for shows and has drawn: another model in a page of its own, and the same
    // one inside of the present page and its canvas
    const afterChange = async (label, change, { isUnchecked = false, isNewModel = false } = {}) => {
      await page.evaluate(() => {
        const { contentDocument, contentWindow } = document.getElementById("demo-view");
        window.before = { page: contentDocument, canvas: contentDocument.getElementById("canvas"), swaps: contentWindow.fcadViewer.swaps };
      });
      await change();
      await until(page, async ([pending, another]) => {
        const { contentDocument, contentWindow } = document.getElementById("demo-view");
        const link = document.getElementById("demo-open");
        if (contentDocument?.readyState !== "complete" || !contentWindow.fcadViewer) return false;
        if (another ? contentDocument === window.before.page : contentWindow.fcadViewer.swaps === window.before.swaps) return false;
        if (pending) return !link.hasAttribute("href");
        if (!link.hasAttribute("href")) return false;
        return await contentWindow.shownModel() === contentWindow.modelOf(await (await fetch(link.href)).text());
      }, [isUnchecked, isNewModel]);
      assert.equal(await page.evaluate(() => {
        const { contentDocument } = document.getElementById("demo-view");
        return contentDocument === window.before.page && contentDocument.getElementById("canvas") === window.before.canvas;
      }), !isNewModel, `${label}: only another model may load a page`);
      await page.waitForFunction(() => !!document.getElementById("demo-view").contentWindow.firstAxes);
      return readView();
    };
    const showStage = async () => {
      await page.evaluate(() => {
        const bench = document.querySelector(".bench");
        window.scrollTo({ top: bench.getBoundingClientRect().top + window.scrollY, behavior: "instant" });
      });
      await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    };
    const drawn = () => page.evaluate(() => new Promise((done) => {
      const own = document.getElementById("demo-view").contentWindow;
      own.requestAnimationFrame(() => own.requestAnimationFrame(done));
    }));
    const cdp = vp.hasTouch ? await context.newCDPSession(page) : null;
    const touch = (type, points) => cdp.send("Input.dispatchTouchEvent", {
      type,
      touchPoints: points.map(([x, y], id) => ({ x: Math.round(x), y: Math.round(y), id })),
    });
    // orbits, zooms and pans as a person does, and checks that each of them moved the camera
    const moveCamera = async (label) => {
      await showStage();
      const box = await page.locator("#demo-view").boundingBox();
      const x = box.x + box.width / 2, y = box.y + box.height / 2;
      const before = await readView();
      // the camera stops straight above the parts, so a drag near there goes back down
      const tilt = before.camera?.pitch > 1 ? -1 : 1;
      if (vp.hasTouch) {
        const shield = page.locator(".stage .shield");
        if (await shield.isVisible()) await shield.click();
        await touch("touchStart", [[x, y]]);
        await touch("touchMove", [[x + 30, y + 12 * tilt]]);
        await touch("touchMove", [[x + 60, y + 20 * tilt]]);
        await touch("touchEnd", []);
        await touch("touchStart", [[x - 30, y], [x + 30, y]]);
        await touch("touchMove", [[x - 35, y + 10], [x + 45, y + 10]]);
        await touch("touchMove", [[x - 40, y + 15], [x + 60, y + 15]]);
        await touch("touchEnd", []);
      } else {
        await page.mouse.move(x, y);
        await page.mouse.down();
        await page.mouse.move(x + 90, y + 40 * tilt, { steps: 3 });
        await page.mouse.up();
        await page.mouse.wheel(0, -240);
        await page.mouse.down({ button: "right" });
        await page.mouse.move(x + 130, y + 15, { steps: 3 });
        await page.mouse.up({ button: "right" });
      }
      // the wheel reaches the page after the call returns
      await page.waitForFunction(
        (dist) => {
          const camera = JSON.parse(document.getElementById("demo-view").contentWindow.fcadViewer.view()).camera;
          return camera && camera.dist !== dist;
        },
        before.camera?.dist ?? null,
      );
      await drawn();
      const after = await readView();
      assert.ok(after.camera, `${label}: input must move the camera`);
      assert.notEqual(after.axes, before.axes, `${label}: the drag must orbit`);
      assert.ok(after.camera.target.every(Number.isFinite) && after.camera.dist > 0);
      if (before.camera) {
        for (const key of ["yaw", "pitch", "dist", "target"]) {
          assert.notDeepEqual(after.camera[key], before.camera[key], `${label}: ${key} must change`);
        }
      }
      return after;
    };
    // zooms alone, which leaves the angle as it is
    const zoom = async () => {
      await showStage();
      const box = await page.locator("#demo-view").boundingBox();
      const x = Math.round(box.x + box.width / 2), y = Math.round(box.y + box.height / 2);
      if (vp.hasTouch) {
        const shield = page.locator(".stage .shield");
        if (await shield.isVisible()) await shield.click();
        await touch("touchStart", [[x - 30, y], [x + 30, y]]);
        await touch("touchMove", [[x - 45, y], [x + 45, y]]);
        await touch("touchEnd", []);
      } else {
        await page.mouse.click(x, y);
        await page.mouse.wheel(0, -240);
      }
      await page.waitForFunction(() => JSON.parse(document.getElementById("demo-view").contentWindow.fcadViewer.view()).camera);
      await drawn();
    };
    // a sideways scroll and a right click by a still hand, neither of which moves the camera
    const touchWithoutMoving = async (label) => {
      const before = await readView();
      await viewer.locator("#canvas").evaluate((canvas) => {
        const at = { clientX: 90, clientY: 90, button: 2, bubbles: true, cancelable: true };
        canvas.dispatchEvent(new WheelEvent("wheel", { ...at, deltaX: 120, deltaY: 0 }));
        for (const type of ["mousedown", "mousemove", "mouseup"]) canvas.dispatchEvent(new MouseEvent(type, at));
      });
      assert.deepEqual(await readView(), before, `${label}: input that moves nothing must not change the view`);
    };
    const clickPart = (name, button = null) => viewer.locator(".part-row").evaluateAll((rows, [part, text]) => {
      const row = rows.find((own) => own.textContent.includes(part));
      (text ? [...row.querySelectorAll("button")].find((own) => own.textContent === text) : row).click();
    }, [name, button]);
    const assertKept = (label, got, want, { inSight = true } = {}) => {
      assert.deepEqual(got.camera, want.camera, `${label}: zoom, pan and orbit must stay`);
      assert.equal(got.link, want.link, `${label}: the rest of the view must stay`);
      assert.equal(got.firstAxes, want.axes, `${label}: the first frame must already have the kept orbit`);
      assert.equal(got.axes, want.axes, `${label}: the orbit must stay after the first frame`);
      // a viewer that a click scrolled out of sight asks for a tap again, with or without a rebuild
      if (vp.hasTouch && inSight) assert.equal(got.shielded, false, `${label}: a rebuild must not block touch again`);
    };
    const assertFramed = (label, got, axes) => {
      assert.equal(got.camera, null, `${label}: the camera must frame the parts by itself`);
      assert.equal(got.link, "", `${label}: nothing else of the view may stay`);
      assert.equal(got.firstAxes, axes, `${label}: the first frame must have the default orbit`);
      assert.equal(got.axes, axes, `${label}: the default orbit must stay`);
    };
    // calls that a rebuild, an early preview and a rollback make, with `null` for the static page and "html" for `staticHtml`
    const setViewer = (...pages) => page.evaluate(({ pages, html }) => {
      const api = window.FERUSCAD_SHOWCASE;
      for (const own of pages) {
        if (!api.setViewerHtml(api.getActiveSlug(), own === "html" ? html : own, api.getSelectionToken())) {
          throw new Error("setViewerHtml refused the active model");
        }
      }
    }, { pages, html: staticHtml });
    // the share of pixels that clearly differ between two screenshots
    const changedShare = (one, other) => page.evaluate(async (pictures) => {
      const [a, b] = await Promise.all(pictures.map(async (text) => {
        const image = new Image();
        image.src = `data:image/png;base64,${text}`;
        await image.decode();
        const canvas = new OffscreenCanvas(image.width, image.height).getContext("2d");
        canvas.drawImage(image, 0, 0);
        return canvas.getImageData(0, 0, image.width, image.height).data;
      }));
      if (a.length !== b.length) throw new Error("the screenshots have different sizes");
      let changed = 0;
      for (let i = 0; i < a.length; i += 4) {
        if ([0, 1, 2].some((channel) => Math.abs(a[i + channel] - b[i + channel]) > 16)) changed += 1;
      }
      return changed / (a.length / 4);
    }, [one, other].map((own) => own.toString("base64")));
    const slide = (name, value) => page.locator(`#demo-params input[data-param="${name}"]`).evaluate((el, next) => {
      el.value = next;
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    }, value);

    let staticHtml = readFileSync(join(SITE_DIR, "demos", "drawer-organizer", "viewer.html"), "utf8");
    await showStage();
    await page.waitForFunction(() => document.getElementById("demo-view").contentDocument?.getElementById("axesSvg")?.childElementCount > 0);
    const { camera: firstCamera, axes: isoAxes } = await readView();
    assert.equal(firstCamera, null, `${vp.name}: the first page must frame the parts by itself`);

    const framedPicture = await page.locator("#demo-view").screenshot();
    let held = await moveCamera(`${vp.name} drawer-organizer`);
    if (hasWasm) {
      const refused = await afterChange(`${vp.name} refused checks`, async () => {
        await page.evaluate(() => { window.refuseChecks = true; });
        await slide("width", "160");
        await page.waitForFunction(() => document.getElementById("playground-status").dataset.state === "error");
      });
      assertKept(`${vp.name} refused checks`, refused, held);
      assertKept(`${vp.name} slider`, await afterChange(`${vp.name} slider`, () => slide("width", "180")), held);
      await page.waitForFunction(() => document.getElementById("playground-status").dataset.state === "ready");
      held = await moveCamera(`${vp.name} rebuilt page`);
      await page.click("#code-tab");
      await page.locator("#demo-editor").evaluate((el) => {
        el.value = el.value.replace("input width: Length = 180mm", "input width: Length = 170mm");
        el.dispatchEvent(new Event("input", { bubbles: true }));
      });
      const ran = await afterChange(`${vp.name} Run`, () => page.click("#playground-run"));
      assertKept(`${vp.name} Run`, ran, held, { inSight: false });
      await page.waitForFunction(() => document.getElementById("playground-status").dataset.state === "ready");
      const example = await afterChange(`${vp.name} Reset to example`, () => page.click("#playground-reset"));
      assertKept(`${vp.name} Reset to example`, example, held, { inSight: false });
      await page.click("#customize-tab");
      held = await moveCamera(`${vp.name} example again`);
    }

    // the same page with the same view must also look the same, apart from noise at the edges
    await showStage();
    const picture = await page.locator("#demo-view").screenshot();
    assert.ok(await changedShare(framedPicture, picture) > 0.02, `${vp.name}: a moved camera must show in the picture`);
    assertKept(`${vp.name} rebuild`, await afterChange(`${vp.name} rebuild`, () => setViewer("html")), held);
    await drawn();
    assert.ok(await changedShare(picture, await page.locator("#demo-view").screenshot()) < 0.001, `${vp.name}: an equal rebuild must look the same`);

    assertKept(`${vp.name} rapid`, await afterChange(`${vp.name} rapid`, () => setViewer("html", "html", "html")), held);
    const staggered = await afterChange(`${vp.name} staggered`, async () => {
      for (const pause of [5, 20, 45, 90, 0]) {
        await setViewer("html");
        await page.waitForTimeout(pause);
      }
    });
    assertKept(`${vp.name} staggered`, staggered, held);
    await page.waitForTimeout(300);
    assertKept(`${vp.name} after all loads`, await readView(), held);

    const rolledBack = await afterChange(`${vp.name} rollback to the last good page`, () => setViewer("html", "html"));
    assertKept(`${vp.name} rollback to the last good page`, rolledBack, held);
    held = await moveCamera(`${vp.name} between rebuilds`);
    assertKept(`${vp.name} rollback to the static page`,
      await afterChange(`${vp.name} rollback to the static page`, () => setViewer("html", null)), held);
    held = await moveCamera(`${vp.name} static page again`);
    await afterChange(`${vp.name} rebuild before defaults`, () => setViewer("html"));
    const defaults = await afterChange(`${vp.name} restoreDefaults`, () => page.evaluate(() => {
      const api = window.FERUSCAD_SHOWCASE;
      api.restoreDefaults(api.getActiveSlug(), api.getSelectionToken());
    }));
    assertKept(`${vp.name} restoreDefaults`, defaults, held);

    // both ways to reset the view also reset what the next rebuild opens with
    const resets = [
      ["Reset", () => viewer.locator("#btnReset").evaluate((el) => el.click())],
      ["R", () => viewer.locator("body").evaluate((el) => el.dispatchEvent(new KeyboardEvent("keydown", { key: "r", bubbles: true })))],
    ];
    for (const [name, reset] of resets) {
      await moveCamera(`${vp.name} before ${name}`);
      await reset();
      await drawn();
      assert.deepEqual([(await readView()).camera, (await readView()).axes], [null, isoAxes], `${vp.name}: ${name} must frame the parts`);
      assertFramed(`${vp.name} rebuild after ${name}`,
        await afterChange(`${vp.name} rebuild after ${name}`, () => setViewer("html")), isoAxes);
    }

    // each way to another model frames it anew, also when a rebuild follows before its page has loaded
    const pick = (slug) => page.evaluate((next) => {
      const select = document.getElementById("demo-view").contentDocument.getElementById("fcad-model-select");
      select.value = next;
      select.dispatchEvent(new Event("change", { bubbles: true }));
    }, slug);
    const tab = (slug) => page.locator(`#d-${slug}`).evaluate((el) => el.click());
    for (const [slug, choose] of [["battery-tray", tab], ["wall-bracket", tab], ["drawer-organizer", pick]]) {
      held = await moveCamera(`${vp.name} before ${slug}`);
      assertKept(`${vp.name} rebuild before ${slug}`,
        await afterChange(`${vp.name} rebuild before ${slug}`, () => setViewer("html")), held);
      const opened = await afterChange(`${vp.name} ${slug}`, () => choose(slug), { isNewModel: true });
      assertFramed(`${vp.name} ${slug}`, opened, isoAxes);
      if (vp.hasTouch) assert.equal(opened.shielded, true, `${vp.name} ${slug}: a new model must ask for a tap again`);
    }
    await moveCamera(`${vp.name} before a switch with a rebuild`);
    const switched = await afterChange(`${vp.name} switch with a rebuild`, () => page.evaluate((html) => {
      const api = window.FERUSCAD_SHOWCASE;
      api.selectTab("d-battery-tray");
      api.selectTab("d-drawer-organizer");
      api.setViewerHtml("drawer-organizer", html, api.getSelectionToken());
    }, staticHtml), { isNewModel: true });
    assertFramed(`${vp.name} switch with a rebuild`, switched, isoAxes);

    // a camera belongs to what it looks at, so the build plate and the axis that points up stay with it
    staticHtml = readFileSync(join(SITE_DIR, "demos", "plant-pot", "viewer.html"), "utf8");
    await afterChange(`${vp.name} plant-pot`, () => tab("plant-pot"), { isNewModel: true });
    await page.evaluate(() => { document.getElementById("demo-view").contentWindow.location.hash = "#up=y"; });
    await drawn();
    held = await moveCamera(`${vp.name} Y up`);
    assert.equal(held.link, "#up=y");
    assertKept(`${vp.name} Y up`, await afterChange(`${vp.name} Y up`, () => setViewer("html")), held);
    await viewer.locator("#btnPlate").evaluate((el) => el.click());
    held = await moveCamera(`${vp.name} build plate`);
    assert.match(held.link, /^#view=plate-\d+&up=y$/);
    assertKept(`${vp.name} build plate`, await afterChange(`${vp.name} build plate`, () => setViewer("html")), held);
    assert.equal(await viewer.locator("#btnPlate").getAttribute("class"), "active");

    // a model without the chosen plate shows another one, and the choice comes back with the plate
    const onePlate = staticHtml;
    const withData = (change) => staticHtml.replace(/var DATA = (.*);/, (_, text) => {
      const data = JSON.parse(text);
      change(data);
      return `var DATA = ${JSON.stringify(data)};`;
    });
    const twoPlates = withData((data) => {
      data.plates.push({ ...data.plates[0], number: 2 });
      data.parts[1].plate = 2;
    });
    const show = (label, html, isUnchecked = false) => afterChange(`${vp.name} ${label}`, () => page.evaluate(([own, pending]) => {
      const api = window.FERUSCAD_SHOWCASE;
      const slug = api.getActiveSlug(), token = api.getSelectionToken();
      if (!api.setViewerHtml(slug, own, token) || !api.setViewerPending(slug, pending, token)) throw new Error("refused the active model");
    }, [html, isUnchecked]), { isUnchecked });
    const shownPlate = () => viewer.locator("#plateBar").evaluate((bar) =>
      getComputedStyle(bar).display === "none" ? "only plate" : bar.querySelector(".active").textContent);
    const choosePlate2 = async () => {
      await viewer.locator('#plateBar button[data-plate="2"]').evaluate((el) => el.click());
      await moveCamera(`${vp.name} plate 2`);
      const own = await moveCamera(`${vp.name} plate 2 again`);
      assert.equal(own.link, "#view=plate-2&up=y");
      return own;
    };
    await show("two plates", twoPlates);
    held = await choosePlate2();
    assert.equal((await show("preview without the plate", onePlate, true)).axes, isoAxes, `${vp.name}: another plate must be framed anew`);
    assert.equal(await shownPlate(), "only plate");
    assertKept(`${vp.name} refused without the plate`, await show("refused without the plate", twoPlates), held);
    assert.equal(await shownPlate(), "Plate 2");
    await show("preview that somebody turns", onePlate, true);
    await moveCamera(`${vp.name} preview that somebody turns`);
    assertKept(`${vp.name} refused after a turn`, await show("refused after a turn", twoPlates), held);
    await show("checked without the plate", onePlate);
    assertKept(`${vp.name} the plate is back`, await show("the plate is back", twoPlates), held);
    // a preview that has the plate keeps what somebody does while its checks run
    await show("preview with the plate", twoPlates, true);
    held = await moveCamera(`${vp.name} preview with the plate`);
    assertKept(`${vp.name} refused with the plate`, await show("refused with the plate", twoPlates), held);
    // Reset in a refused preview resets the camera, and the plate still comes back
    await show("preview to reset", onePlate, true);
    await viewer.locator("#btnReset").evaluate((el) => el.click());
    const resetPlate = await show("refused after Reset", twoPlates);
    assert.deepEqual([resetPlate.link, resetPlate.camera, resetPlate.firstAxes], ["#view=plate-2&up=y", null, isoAxes]);
    // a model that passed is one that somebody works with, so its own camera counts
    held = await choosePlate2();
    await show("checked without the plate again", onePlate);
    held = await moveCamera(`${vp.name} checked without the plate`);
    assert.equal(held.link, "#view=plate-1&up=y");
    assertKept(`${vp.name} moved on another plate`, await show("moved on another plate", twoPlates), held);
    // input that moves nothing is no choice of another view
    held = await choosePlate2();
    await show("checked without the plate, untouched", onePlate);
    await touchWithoutMoving(`${vp.name} checked without the plate, untouched`);
    assertKept(`${vp.name} the plate after a sideways scroll`, await show("the plate after a sideways scroll", twoPlates), held);
    // a preview without the hidden part is another view, so what somebody does there ends with it
    await show("a part to hide", onePlate);
    await viewer.locator("#btnPlate").evaluate((el) => el.click());
    await clickPart("tray");
    held = await moveCamera(`${vp.name} hidden part`);
    assert.equal(held.link, "#view=plate-1&up=y&hide=tray");
    await show("preview with a new name", withData((data) => { data.parts[0].name = "saucer"; }), true);
    await moveCamera(`${vp.name} preview with a new name`);
    assertKept(`${vp.name} refused with a new name`, await show("refused with a new name", onePlate), held);
    // the same parts in another order are the same view, so what somebody does there stays
    await clickPart("tray", "Ghost");
    await clickPart("pot", "Ghost");
    await show("preview in another order", withData((data) => {
      data.parts.reverse();
      data.tracks = [];
    }), true);
    held = await moveCamera(`${vp.name} preview in another order`);
    assert.equal(held.link, "#view=plate-1&up=y&ghost=pot,tray");
    assertKept(`${vp.name} refused in another order`, await show("refused in another order", onePlate), held);
    await clickPart("tray", "Ghost");
    await clickPart("pot", "Ghost");

    if (hasWasm) {
      await page.click("#code-tab");
      const example = await page.locator("#demo-editor").inputValue();
      const placedOn = (...plates) => {
        const source = example.replace(/part\("(tray|pot)", /g, (own) => `${own}plate: ${plates.shift()}, spot: (0mm, 0mm), `);
        assert.equal(plates.length, 0, "the example must have the tray and the pot");
        return source;
      };
      const type = async (source) => {
        await page.locator("#demo-editor").evaluate((el, text) => {
          el.value = text;
          el.dispatchEvent(new Event("input", { bubbles: true }));
        }, source);
        await page.click("#playground-run");
      };
      const statusIs = (state) =>
        page.waitForFunction((want) => document.getElementById("playground-status").dataset.state === want, state);
      const run = (label, source, state) => afterChange(`${vp.name} ${label}`, async () => {
        await type(source);
        await statusIs(state);
      });
      // moves the camera of a preview whose parts overlap, before its checks find that out
      const refuseAfterMove = async (label, source) => {
        await afterChange(`${vp.name} ${label}, preview`, async () => {
          await page.evaluate(() => { window.holdChecks = true; });
          await type(source);
        }, { isUnchecked: true });
        const moved = await moveCamera(`${vp.name} ${label}, preview`);
        const refused = await afterChange(`${vp.name} ${label}`, async () => {
          await page.evaluate(() => window.startChecks());
          await statusIs("error");
        });
        return { moved, refused };
      };
      await run("plates in the code", placedOn(1, 2), "ready");
      await viewer.locator("#btnPlate").evaluate((el) => el.click());
      held = await choosePlate2();
      const overlapped = await run("overlap on plate 1", placedOn(1, 1), "error");
      assert.match(await page.locator("#demo-check").textContent(), /tray|pot/);
      assertKept(`${vp.name} overlap on plate 1`, overlapped, held, { inSight: false });
      assert.equal(await shownPlate(), "Plate 2");

      await afterChange(`${vp.name} example with one plate`, () => page.click("#playground-reset"));
      assert.equal(await shownPlate(), "only plate");
      await touchWithoutMoving(`${vp.name} example with one plate`);
      assertKept(`${vp.name} plates in the code again`,
        await run("plates in the code again", placedOn(1, 2), "ready"), held, { inSight: false });

      await afterChange(`${vp.name} example to hide a part of`, () => page.click("#playground-reset"));
      await viewer.locator("#btnReset").evaluate((el) => el.click());
      await clickPart("tray");
      held = await moveCamera(`${vp.name} hidden tray`);
      const renamed = placedOn(1, 1).replace('part("tray"', 'part("saucer"');
      const { refused: afterRename } = await refuseAfterMove("overlap with a new name", renamed);
      assertKept(`${vp.name} overlap with a new name`, afterRename, held, { inSight: false });

      await clickPart("tray", "Ghost");
      await clickPart("pot", "Ghost");
      const reversed = placedOn(1, 1).replace("parts: [tray, pot]", "parts: [pot, tray]");
      const { moved, refused: afterReorder } = await refuseAfterMove("overlap in another order", reversed);
      assert.match(moved.link, /ghost=pot,tray$/);
      assertKept(`${vp.name} overlap in another order`, afterReorder, moved, { inSight: false });
      await page.click("#customize-tab");
    }

    // the old model stays in use until the new one takes its place, and what somebody does there counts
    await afterChange(`${vp.name} organizer`, () => tab("drawer-organizer"), { isNewModel: true });
    staticHtml = readFileSync(join(SITE_DIR, "demos", "drawer-organizer", "viewer.html"), "utf8");
    const slowly = async (label, act) => {
      await afterChange(`${vp.name} ${label}, rebuilt`, () => setViewer("html"));
      await moveCamera(`${vp.name} ${label}, before`);
      let release;
      const isReleased = new Promise((done) => { release = done; });
      const slow = async (route) => { await isReleased; await route.continue(); };
      await page.route("**/demos/drawer-organizer/viewer.html", slow);
      let acted;
      const opened = await afterChange(`${vp.name} ${label}`, async () => {
        const asked = page.waitForRequest("**/demos/drawer-organizer/viewer.html");
        await page.evaluate(() => {
          const api = window.FERUSCAD_SHOWCASE;
          api.restoreDefaults(api.getActiveSlug(), api.getSelectionToken());
        });
        await asked;
        acted = await act();
        release();
      });
      await page.unroute("**/demos/drawer-organizer/viewer.html", slow);
      return { opened, acted };
    };
    for (const [name, reset] of resets) {
      assertFramed(`${vp.name} ${name} while the example loads`, (await slowly(`${name} while the example loads`, reset)).opened, isoAxes);
    }
    const turned = await slowly("a turn while the example loads", () => moveCamera(`${vp.name} a turn while the example loads`));
    assertKept(`${vp.name} a turn while the example loads`, turned.opened, turned.acted);
    assertFramed(`${vp.name} a new model right after a rebuild`, await afterChange(`${vp.name} a new model right after a rebuild`, () => page.evaluate((html) => {
      const api = window.FERUSCAD_SHOWCASE;
      api.setViewerHtml("drawer-organizer", html, api.getSelectionToken());
      api.selectTab("d-battery-tray");
    }, staticHtml), { isNewModel: true }), isoAxes);

    // a named angle stays in the link through a rebuild, until somebody turns the model away from it
    await afterChange(`${vp.name} organizer again`, () => tab("drawer-organizer"), { isNewModel: true });
    await page.evaluate(() => { document.getElementById("demo-view").contentWindow.location.hash = "#view=front"; });
    await page.waitForFunction((iso) => document.getElementById("demo-view").contentDocument.getElementById("axesSvg").innerHTML !== iso, isoAxes);
    await zoom();
    held = await readView();
    assert.equal(held.link, "#view=front");
    assert.ok(held.camera, `${vp.name}: the zoom must move the camera`);
    assertKept(`${vp.name} named angle`,
      await afterChange(`${vp.name} named angle`, () => hasWasm ? slide("width", "190") : setViewer("html")), held);
    assertKept(`${vp.name} named angle in the example`,
      await afterChange(`${vp.name} named angle in the example`, () => hasWasm ? page.click("#playground-reset") : setViewer(null)),
      held, { inSight: false });
    await viewer.locator("#btnCut").evaluate((el) => el.click());
    await page.waitForFunction(() => document.getElementById("demo-view").contentWindow.location.hash.includes("cut="));
    const link = await page.evaluate(() => document.getElementById("demo-view").contentWindow.location.href);
    assert.match(link, /#view=front&cut=/, `${vp.name}: the link must keep the named angle`);
    const linked = await context.newPage();
    await linked.goto(link);
    await linked.waitForFunction(() => document.getElementById("axesSvg").childElementCount > 0);
    assert.equal(await linked.locator("#axesSvg").evaluate((el) => el.innerHTML), held.axes, `${vp.name}: the link must open at the same angle`);
    await linked.close();
    held = await moveCamera(`${vp.name} away from the named angle`);
    assert.doesNotMatch(held.link, /view=front/, `${vp.name}: a turn must drop the named angle`);

    assert.deepEqual(errors, [], `${vp.name} camera errors: ${errors.join("; ")}`);
    await context.close();
    console.log(`PASS ${vp.name} (${vp.width}x${vp.height}): zoom, pan and orbit stay through rebuilds and rollback, and reset with the view or model`);
  };
  await Promise.all([...VIEWPORTS, SHORT_IPHONE_VIEWPORTS[0]].map(verifyViewerCamera));

  // The size, the orientation cube and the toolbar of the viewer, and the room that each of them leaves for the others
  const verifyViewerControls = async () => {
    const boxesOf = (viewer) => viewer.locator("#app").evaluate((app) => {
      const own = app.ownerDocument;
      const names = {
        picker: ".title-card", modes: "#modeBar", plates: "#plateBar", menu: ".menu", tools: ".top-right", parts: "#legend", size: "#btnDims", controls: "#controls", home: "#btnReset", cube: "#axesSvg",
      };
      const frame = app.getBoundingClientRect();
      const boxes = Object.entries(names).flatMap(([name, selector]) => {
        const node = own.querySelector(selector), box = node.getBoundingClientRect();
        if (!box.width || !box.height) return [];
        return [{ name, left: box.left, top: box.top, right: box.right, bottom: box.bottom, clips: node.id !== "axesSvg" && node.scrollWidth > node.clientWidth + 1 }];
      });
      return { width: frame.width, height: frame.height, boxes };
    });
    const assertApart = async (label, viewer, { mayScroll = [] } = {}) => {
      const { width, height, boxes } = await boxesOf(viewer);
      for (const [at, own] of boxes.entries()) {
        assert.ok(own.left >= 0 && own.top >= 0 && own.right <= width + 0.5 && own.bottom <= height + 0.5,
          `${label}: ${own.name} leaves the ${width}x${height} frame: ${JSON.stringify(own)}`);
        assert.ok(!own.clips || mayScroll.includes(own.name), `${label}: ${own.name} is cut off`);
        for (const other of boxes.slice(at + 1)) {
          assert.ok(own.right <= other.left + 0.5 || other.right <= own.left + 0.5 || own.bottom <= other.top + 0.5 || other.bottom <= own.top + 0.5,
            `${label}: ${own.name} lies over ${other.name}`);
        }
      }
      return boxes.map((own) => own.name);
    };
    const sizes = [
      { name: "desktop", width: 1440, height: 900 },
      { name: "tablet", width: 700, height: 520 },
      { name: "phone", width: 390, height: 664, isMobile: true, hasTouch: true },
      { name: "small phone", width: 375, height: 667, isMobile: true, hasTouch: true },
      { name: "phone on its side", width: 667, height: 331, isMobile: true, hasTouch: true },
      { name: "phone in a page", width: 348, height: 277, isMobile: true, hasTouch: true },
      { name: "small phone in a page", width: 333, height: 278, isMobile: true, hasTouch: true },
    ];
    const checkSize = async ({ name, width, height, isMobile = false, hasTouch = false }) => {
      const errors = [];
      const context = await browser.newContext({ viewport: { width, height }, isMobile, hasTouch });
      const page = await context.newPage();
      const isLow = hasTouch && height <= 480;
      const bars = isLow ? ["picker", "menu"] : ["picker", "modes", "tools"];
      page.setDefaultTimeout(30000);
      page.on("pageerror", (err) => errors.push(err.message));
      const open = async (slug, hash = "") => {
        await page.goto("about:blank");
        await page.goto(`${origin}/demos/${slug}/viewer.html${hash}`);
        await page.waitForFunction(() => document.getElementById("axesSvg").childElementCount > 0);
      };
      const text = (id) => page.locator(`#${id}`).textContent();
      const press = async (id) => {
        const button = page.locator(`#${id}`);
        if (id === "btnReset") await page.locator("#axesSvg").hover();
        if (await button.evaluate((el) => Boolean(el.closest("#tools")))) await showTools(page);
        await button.click();
        assert.equal(await page.locator("#tools.open").count(), 0, `${name}: a pressed tool closes the menu`);
      };

      // one part: only what works with it, in one toolbar
      await open("drawer-organizer");
      const toolNames = async () => {
        await showTools(page);
        const names = await page.locator(".top-right > button:visible").allTextContents();
        await page.keyboard.press("Escape");
        return names;
      };
      assert.deepEqual(await toolNames(), ["Cross-section"], `${name}: tools of a single part`);
      // resetting the view is an action beside the cube, and the cross-section a toggle of its own
      assert.equal(await page.locator("#btnReset").getAttribute("aria-label"), "Reset view");
      assert.equal(await page.locator("#btnReset").getAttribute("title"), "Reset view (R)");
      assert.equal(await page.locator("#btnCut").getAttribute("aria-pressed"), "false");
      assert.equal(await page.locator(".seg #btnReset, .seg #btnCut").count(), 0, `${name}: neither looks like a tab`);
      const beside = await page.evaluate(() => {
        const home = document.getElementById("btnReset").getBoundingClientRect(), cube = document.getElementById("axesSvg").getBoundingClientRect();
        const drawn = [...document.querySelectorAll("#axesSvg path, #axesSvg text, #axesSvg line")].map((el) => el.getBoundingClientRect()).filter((box) => box.width > 0);
        return { left: cube.left - home.right, top: home.top - cube.top, above: cube.top - home.bottom, right: cube.right - home.right, isOverDrawn: drawn.some((box) => box.left < home.right && box.right > home.left && box.top < home.bottom && box.bottom > home.top) };
      });
      const gaps = isLow ? [beside.above, beside.right] : [beside.left, beside.top];
      assert.ok(gaps.every((gap) => Math.abs(gap) < 1) && !beside.isOverDrawn, `${name}: Reset view stands ${isLow ? "above" : "at the upper left of"} the cube: ${JSON.stringify(beside)}`);
      assert.equal(await page.locator("#btnUp").count(), 0);
      assert.equal(await text("overallDims"), "140 × 100 × 40 mm");
      await showTools(page);
      assert.equal(await page.locator("#modeBar").isVisible(), true, `${name}: a single part also has its build plate`);
      if (hasTouch) await assertTouchTargets(`${name}, one part`, page);
      await page.keyboard.press("Escape");
      assert.deepEqual(await assertApart(`${name}, one part`, page), [...bars, "size", "home", "cube"]);
      const orange = await page.locator("#btnAssembled").evaluate((el) => getComputedStyle(el).backgroundColor.match(/\d+/g).map(Number));
      assert.ok(orange[0] > 180 && orange[0] > 1.8 * orange[1] && orange[1] > orange[2], `${name}: the accent is orange, got ${orange}`);
      const heights = await page.locator(isLow ? ".title-card, .menu, #btnDims" : ".title-card, #modeBar, .top-right, #btnDims").evaluateAll((all) => all.map((el) => el.getBoundingClientRect().height));
      assert.equal(new Set(heights).size, 1, `${name}: the bars have different heights ${heights}`);

      // the part fills the room between the bars, and lies in the middle of it
      const covered = async () => {
        const picture = (await page.screenshot({ scale: "css", style: "#toolbar, #bottom, #btnReset, #axesSvg, #legend, .hint { visibility: hidden !important }" })).toString("base64");
        return page.evaluate(async (data) => {
          const image = new Image();
          image.src = `data:image/png;base64,${data}`;
          await image.decode();
          const canvas = new OffscreenCanvas(image.width, image.height).getContext("2d");
          canvas.drawImage(image, 0, 0);
          const { data: pixels } = canvas.getImageData(0, 0, image.width, image.height);
          const box = [Infinity, Infinity, -Infinity, -Infinity];
          for (let y = 0; y < image.height; y += 1) for (let x = 0; x < image.width; x += 1) {
            const at = 4 * (y * image.width + x);
            // the material is bluer or greener than anything else on the light page
            if (Math.max(pixels[at + 1], pixels[at + 2]) - pixels[at] < 24) continue;
            box[0] = Math.min(box[0], x); box[1] = Math.min(box[1], y); box[2] = Math.max(box[2], x); box[3] = Math.max(box[3], y);
          }
          const room = [document.getElementById("toolbar").getBoundingClientRect().bottom, document.getElementById("bottom").getBoundingClientRect().top];
          return { box, room };
        }, picture);
      };
      const { box, room } = await covered();
      assert.ok(box[0] >= 0 && box[2] < width && box[1] >= room[0] - 1, `${name}: the part leaves its room: ${box}, room ${room}`);
      assert.ok(Math.abs(box[0] + box[2] - width) < width * 0.04, `${name}: the part is not in the middle: ${box}`);
      assert.ok(box[3] <= room[1] + 1, `${name}: the part lies below the bar: ${box}, room ${room}`);
      if (height > 330) {
        assert.ok(Math.abs(box[1] + box[3] - room[0] - room[1]) < height * 0.05, `${name}: the part is not halfway between the room: ${box}, room ${room}`);
        const share = Math.max((box[2] - box[0]) / width, (box[3] - box[1]) / (room[1] - room[0]));
        assert.ok(share > 0.6, `${name}: the part fills only ${share.toFixed(2)} of its room`);
      }

      // the numbers beside the part
      assert.equal(await page.locator("#measures").isVisible(), false, `${name}: no lines until somebody asks`);
      await press("btnDims");
      await page.waitForFunction(() => location.hash === "#dims=on");
      assert.equal(await page.getAttribute("#btnDims", "aria-pressed"), "true");
      const written = await page.locator("#measures text").evaluateAll((all) =>
        all.map((el) => ({ told: el.textContent, box: el.getBoundingClientRect().toJSON(), isShown: el.style.display !== "none" })));
      assert.deepEqual(written.map((own) => own.told), ["W 140 mm", "D 100 mm", "H 40 mm"]);
      if (!isLow) assert.ok(written.every((own) => own.isShown), `${name}: all three sizes must show`);
      for (const own of written.filter((each) => each.isShown)) {
        assert.ok(own.box.left >= 0 && own.box.right <= width && own.box.top >= 0 && own.box.bottom <= height, `${name}: ${own.told} is cut off`);
      }
      const onLine = await page.locator("#measures").evaluate((own) => {
        const lines = [...own.querySelectorAll("path:not(.reach)")];
        return [...own.querySelectorAll("text")].filter((text, i) => {
          if (text.style.display === "none") return lines[i].style.display !== "none";
          const box = text.getBoundingClientRect(), length = lines[i].getTotalLength();
          return Array.from({ length: 200 }, (_, step) => lines[i].getPointAtLength(length * step / 199))
            .some((at) => at.x > box.left && at.x < box.right && at.y > box.top + 2 && at.y < box.bottom - 2);
        }).map((text) => text.textContent);
      });
      assert.deepEqual(onLine, [], `${name}: a size must stand beside its line, and no line without its size`);
      await press("btnCut");
      assert.deepEqual(await assertApart(`${name}, cut`, page), [...bars, "size", "controls", "home", "cube"]);
      assert.equal(await page.locator("#btnCut").getAttribute("aria-pressed"), "true");
      if (hasTouch) await assertTouchTargets(`${name}, cut`, page);
      const cutOpen = await covered();
      assert.ok(cutOpen.box[1] >= cutOpen.room[0] - 1 && cutOpen.box[3] <= cutOpen.room[1] + 1, `${name}: the cut part must move out from under the bars: ${JSON.stringify(cutOpen)}`);
      await press("btnCut");
      await press("btnDims");
      await page.locator("#measures").waitFor({ state: "hidden" });

      // the cube leads to each side and back, on a short way that somebody can follow
      const side = async (look) => {
        const box = await page.locator(`#axesSvg [data-look="${look}"] text`).first().boundingBox();
        const at = [box.x + box.width / 2, box.y + box.height / 2];
        if (hasTouch) await page.touchscreen.tap(...at);
        else await page.mouse.click(...at);
      };
      const settled = (hash) => until(page, async (want) => {
        const cube = document.getElementById("axesSvg"), before = cube.innerHTML;
        // longer than the slow end of a turn
        await new Promise((done) => setTimeout(done, 280));
        // a busy computer may draw nothing in that time
        await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
        return location.hash === want && cube.innerHTML === before;
      }, hash);
      const angle = () => page.evaluate(() => document.getElementById("axesSvg").innerHTML);
      const iso = await angle();
      await page.evaluate(() => {
        window.anglesSeen = new Set();
        const cube = document.getElementById("axesSvg");
        new MutationObserver(() => window.anglesSeen.add(cube.innerHTML)).observe(cube, { attributes: true, subtree: true });
      });
      for (const look of ["front", "right", "top"]) {
        await side(look);
        await settled(`#view=${look}`);
        assert.notEqual(await angle(), iso);
        await press("btnReset");
        await settled("");
        assert.equal(await angle(), iso, `${name}: Reset view must return from ${look}`);
      }
      assert.ok(await page.evaluate(() => window.anglesSeen.size) > 6, `${name}: the view must turn and not jump`);
      // straight ahead, arrows beside the cube lead on to the hidden sides
      await side("front");
      await settled("#view=front");
      const around = await page.locator('#axesSvg .turn:visible').evaluateAll((all) => all.map((el) => el.getAttribute("data-look")).sort());
      assert.deepEqual(around, ["bottom", "left", "right", "top"]);
      await page.locator('#axesSvg .turn[data-look="left"] path').click();
      await settled("#view=left");
      await page.locator('#axesSvg .turn[data-look="back"] path').click();
      await settled("#view=back");
      await page.keyboard.press("r");
      await settled("");
      assert.equal(await angle(), iso, `${name}: R must reset the view`);
      await page.locator('#axesSvg [data-look="top"]:visible').first().focus();
      await page.keyboard.press("Enter");
      await settled("#view=top");
      await press("btnReset");
      await settled("");
      // a corner looks from there, and the one in front is the first view
      await page.locator('#axesSvg [data-corner="4"]').evaluate((el) => el.dispatchEvent(new MouseEvent("click", { bubbles: true })));
      await settled("");
      assert.notEqual(await angle(), iso);
      await page.locator('#axesSvg [data-corner="5"]').evaluate((el) => el.dispatchEvent(new MouseEvent("click", { bubbles: true })));
      await settled("");
      assert.equal(await angle(), iso);

      // an assembly has more tools, and the size is that of what shows
      await open("phone-stand");
      assert.deepEqual(await toolNames(), ["Cross-section", "Explode", "Play", "Parts"]);
      const isLegendOpen = await page.locator("#legend").isVisible();
      assert.equal(isLegendOpen, width >= 760, `${name}: the parts list opens by itself only where it has room`);
      await assertApart(`${name}, assembly`, page);
      if (!isLow) {
        if (!isLegendOpen) await press("btnLegend");
        if (hasTouch) await assertTouchTargets(`${name}, parts`, page);
        await settled("");
        const list = await page.locator("#legend").boundingBox();
        const { box: beside } = await covered();
        assert.ok(beside[2] <= list.x + 1 || beside[1] >= list.y + list.height - 1, `${name}: the parts list hides the parts: ${beside}, list ${JSON.stringify(list)}`);
        if (!isLegendOpen) await press("btnLegend");
      } else {
        await press("btnLegend");
        await page.locator("#btnListClose").tap();
        assert.equal(await page.locator("#legend").isVisible(), false, `${name}: the list closes from its own corner`);
      }
      assert.equal(await text("overallDims"), "76 × 118 × 96.4 mm");
      await press("btnPlate");
      assert.equal(await text("overallDims"), "140 × 118 × 18 mm", `${name}: the plate has its own size`);
      assert.deepEqual(await toolNames(), ["Cross-section", "Parts"], `${name}: parts on a plate do not explode or play`);
      await assertApart(`${name}, plate`, page);
      await press("btnAssembled");
      assert.equal(await text("overallDims"), "76 × 118 × 96.4 mm");
      await page.locator(".part-row").nth(1).evaluate((el) => el.click());
      assert.equal(await text("overallDims"), "76 × 118 × 18 mm", `${name}: a hidden part does not count`);
      await page.locator(".part-row").nth(1).evaluate((el) => el.click());
      await press("btnExplode");
      assert.equal(await text("explodeVal"), "60%");
      assert.equal(await text("dimsNote"), "assembled", `${name}: the size is not that of the parts apart`);
      await settled("#explode=60%");
      const apart = await covered();
      assert.ok(apart.box[1] >= apart.room[0] - 1 && apart.box[3] <= apart.room[1] + 1 && apart.box[0] > 0 && apart.box[2] < width - 1,
        `${name}: exploded parts must stay between the bars: ${JSON.stringify(apart)}`);
      await assertApart(`${name}, exploded`, page, { mayScroll: isLow ? ["controls"] : [] });
      await press("btnCut");
      await assertApart(`${name}, exploded and cut`, page, { mayScroll: isLow ? ["controls"] : [] });
      if (hasTouch) await assertTouchTargets(`${name}, exploded and cut`, page);
      await press("btnCut");
      await press("btnExplode");
      if (hasTouch) {
        await press("btnMotion");
        await assertTouchTargets(`${name}, playing`, page);
        await press("btnMotion");
      }
      assert.equal(await text("explodeVal"), "0%");
      assert.equal(await page.locator("#controls").isVisible(), false);

      // an object that hangs on a wall keeps its own upright
      await open("drawer-organizer", "#up=y");
      assert.equal(await text("overallDims"), "140 × 40 × 100 mm");
      assert.deepEqual(errors, [], `${name}: ${errors.join("; ")}`);
      await context.close();
    };
    await Promise.all(sizes.map(checkSize));
    console.log(`PASS viewer controls: size, cube, framing and layout at ${sizes.map((own) => `${own.width}x${own.height}`).join(", ")}`);
  };

  // Nothing around the model may blink or move while somebody edits it: no page loads, no slug shows, no control jumps and no link strobes
  const verifyNoJank = async (vp) => {
    const context = await browser.newContext({
      viewport: { width: vp.width, height: vp.height },
      hasTouch: vp.hasTouch,
      isMobile: vp.isMobile,
    });
    const page = await context.newPage();
    page.setDefaultTimeout(30000);
    const errors = [];
    page.on("pageerror", (err) => errors.push(err.message));
    page.on("console", (msg) => {
      if (/WebGL: |GL_INVALID/.test(msg.text())) errors.push(msg.text());
    });
    await page.addInitScript(noteShownModels);
    // looks at each frame that a viewer page draws, from the first one on
    await context.addInitScript(() => {
      const isViewer = () => /\/viewer\.html$/.test(location.pathname) || location.protocol === "blob:";
      if (!isViewer()) return;
      const notes = window.top.viewerNotes ??= { slugs: [], places: [] };
      const look = () => {
        requestAnimationFrame(look);
        const title = document.getElementById("title");
        const modes = [document.getElementById("modeBar"), document.getElementById("btnTools")].find((own) => own?.checkVisibility());
        if (title?.checkVisibility({ checkVisibilityCSS: true, checkOpacity: true })) notes.slugs.push(title.textContent);
        const left = modes?.getBoundingClientRect().left;
        if (modes && notes.places.at(-1) !== left) notes.places.push(left);
      };
      look();
    });
    const notes = () => page.evaluate(() => window.viewerNotes);
    const label = (text) => `${vp.name} steady viewer: ${text}`;
    const shown = (slug, size) => page.waitForFunction(([own, told]) => {
      const { contentDocument } = document.getElementById("demo-view");
      return contentDocument?.getElementById("fcad-model-select")?.value === own &&
        contentDocument.getElementById("overallDims")?.textContent === told &&
        contentDocument.getElementById("axesSvg")?.childElementCount > 0;
    }, [slug, size]);

    await page.goto(`${origin}/`, { waitUntil: "networkidle" });
    await page.locator(".bench").evaluate((el) => el.scrollIntoView({ block: "start", behavior: "instant" }));
    await shown("drawer-organizer", "140 × 100 × 40 mm");
    await page.click("#d-plant-pot");
    await shown("plant-pot", await page.evaluate(async () => {
      await new Promise((done) => setTimeout(done, 300));
      return document.getElementById("demo-view").contentDocument.getElementById("overallDims").textContent;
    }));
    await page.click("#d-drawer-organizer");
    await shown("drawer-organizer", "140 × 100 × 40 mm");
    const opened = await notes();
    assert.deepEqual(opened.slugs, [], label("no slug may show while a model opens"));
    assert.equal(opened.places.length, 1, label(`Assembled and Build Plate must stay in place, but were at ${opened.places}`));

    // a drag with everything set: each step swaps the model inside of the page that is open
    const viewer = page.frameLocator("#demo-view");
    await viewer.locator("#btnDims").evaluate((el) => el.click());
    await viewer.locator("#btnCut").evaluate((el) => el.click());
    if (vp.hasTouch) await page.locator(".stage .shield").waitFor({ state: "hidden" });
    const frame = await page.locator("#demo-view").boundingBox();
    const [x, y] = [Math.round(frame.x + frame.width / 2), Math.round(frame.y + frame.height / 2)];
    if (vp.hasTouch) {
      const cdp = await context.newCDPSession(page);
      for (const [type, points] of [["touchStart", [{ x, y }]], ["touchMove", [{ x: x + 30, y: y + 12 }]], ["touchMove", [{ x: x + 60, y: y + 20 }]], ["touchEnd", []]]) {
        await cdp.send("Input.dispatchTouchEvent", { type, touchPoints: points });
      }
    } else {
      await page.mouse.move(x, y);
      await page.mouse.down();
      await page.mouse.move(x + 60, y + 20, { steps: 3 });
      await page.mouse.up();
    }
    await page.waitForFunction(() => {
      const { camera, link } = JSON.parse(document.getElementById("demo-view").contentWindow.fcadViewer.view());
      return camera && link.includes("dims=on");
    });
    const before = await page.evaluate(() => {
      const view = document.getElementById("demo-view"), { contentDocument, contentWindow } = view;
      const canvas = contentDocument.getElementById("canvas");
      window.kept = { page: contentDocument, canvas, gl: canvas.getContext("webgl") };
      view.addEventListener("load", () => { window.viewerLoads = (window.viewerLoads || 0) + 1; });
      // the downloads turn off at once, but a rebuild that is over soon must not make them blink
      window.linkNotes = [];
      const links = ["demo-3mf", "demo-get", "demo-open"].map((id) => document.getElementById(id));
      let since = null;
      const look = () => {
        requestAnimationFrame(look);
        const isOff = links.some((link) => link.getAttribute("aria-disabled") === "true");
        if (!isOff) since = null;
        else since ??= performance.now();
        const faint = Math.min(...links.map((link) => Number(getComputedStyle(link).opacity)));
        window.linkNotes.push({ isOff, for: since === null ? 0 : performance.now() - since, faint, linked: links.filter((link) => link.hasAttribute("href")).length });
      };
      look();
      return { view: JSON.parse(contentWindow.fcadViewer.view()), pages: window.viewerPages, swaps: contentWindow.fcadViewer.swaps };
    });
    assert.ok(before.view.camera);
    assert.match(before.view.link, /cut=.*dims=on/);
    const hasWasm = existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"));
    if (hasWasm) {
      const width = page.locator('#demo-params input[data-param="width"]');
      const slide = (value, isLast) => width.evaluate((el, [next, last]) => {
        el.value = next;
        el.dispatchEvent(new Event("input", { bubbles: true }));
        if (last) el.dispatchEvent(new Event("change", { bubbles: true }));
      }, [value, isLast]);
      for (const value of ["145", "150", "155", "160", "165", "170", "175"]) {
        await slide(value, false);
        await page.waitForTimeout(110);
      }
      await slide("180", true);
      await page.waitForFunction(() => document.getElementById("playground-status").dataset.state === "ready");
    } else {
      const html = readFileSync(join(SITE_DIR, "demos", "drawer-organizer", "viewer.html"), "utf8")
        .replaceAll('"assembledBounds":[-70.0,-50.0,0.0,70.0,50.0,40.0]', '"assembledBounds":[-90.0,-50.0,0.0,90.0,50.0,40.0]');
      await page.evaluate((own) => {
        const api = window.FERUSCAD_SHOWCASE;
        api.setViewerHtml("drawer-organizer", own, api.getSelectionToken());
      }, html);
    }
    await shown("drawer-organizer", "180 × 100 × 40 mm");
    const kept = () => page.evaluate(async () => {
      const { contentDocument, contentWindow } = document.getElementById("demo-view");
      // the lines beside the part come with the next picture of it
      await new Promise((done) => contentWindow.requestAnimationFrame(() => contentWindow.requestAnimationFrame(done)));
      const canvas = contentDocument.getElementById("canvas");
      return {
        isSamePage: contentDocument === window.kept.page,
        isSameCanvas: canvas === window.kept.canvas && canvas.getContext("webgl") === window.kept.gl && !window.kept.gl.isContextLost(),
        loads: window.viewerLoads || 0,
        pages: window.viewerPages,
        view: JSON.parse(contentWindow.fcadViewer.view()),
        measured: [...contentDocument.querySelectorAll("#measures text")].map((el) => el.textContent),
      };
    });
    const same = { isSamePage: true, isSameCanvas: true, loads: 0, pages: before.pages, view: before.view };
    assert.deepEqual(await kept(), { ...same, measured: ["W 180 mm", "D 100 mm", "H 40 mm"] }, label("a drag keeps the page, its canvas and the view"));
    assert.ok(await page.evaluate(() => document.getElementById("demo-view").contentWindow.fcadViewer.swaps) > before.swaps);
    assert.match(await page.getAttribute("#demo-open", "href"), /^blob:/, label("Full screen opens the edited model"));
    const links = await page.evaluate(() => window.linkNotes);
    if (hasWasm) assert.ok(links.some((own) => own.isOff), label("the downloads must turn off during a rebuild"));
    assert.deepEqual(links.filter((own) => own.isOff && own.for < 240 && own.faint < 1), [], label("a short rebuild must not dim the downloads"));

    if (hasWasm) await page.click("#playground-reset");
    else await page.evaluate(() => { const api = window.FERUSCAD_SHOWCASE; api.restoreDefaults("drawer-organizer", api.getSelectionToken()); });
    await shown("drawer-organizer", "140 × 100 × 40 mm");
    assert.deepEqual(await kept(), { ...same, measured: ["W 140 mm", "D 100 mm", "H 40 mm"] }, label("Reset to example keeps the page, its canvas and the view"));
    const edited = await notes();
    assert.deepEqual([edited.slugs, edited.places], [[], opened.places], label("no slug and no jump during edits"));

    // a wait that lasts does dim them, and an error does so at once
    const faintness = (state) => page.evaluate(async (own) => {
      const link = document.getElementById("demo-3mf"), status = document.getElementById("playground-status");
      const [href, was] = [link.getAttribute("href"), status.dataset.state];
      if (own) status.dataset.state = own;
      link.dataset.pending = "true";
      link.setAttribute("aria-disabled", "true");
      const at = async (wait) => {
        await new Promise((done) => setTimeout(done, wait));
        return Number(getComputedStyle(link).opacity);
      };
      const seen = [await at(0), await at(600)];
      delete link.dataset.pending;
      link.removeAttribute("aria-disabled");
      link.setAttribute("href", href);
      status.dataset.state = was;
      return seen;
    }, state);
    const [atOnce, later] = await faintness(null);
    assert.ok(atOnce === 1 && later < 0.7, label(`a long rebuild dims the downloads after a while: ${atOnce}, ${later}`));
    assert.ok((await faintness("error"))[0] < 0.7, label("an error dims the downloads at once"));

    // the page of the viewer on its own, also from one model to the next
    await page.goto(`${origin}/demos/plant-pot/viewer.html`);
    await page.waitForFunction(() => document.getElementById("axesSvg").childElementCount > 0);
    const alone = await notes();
    await Promise.all([page.waitForURL("**/demos/battery-tray/viewer.html"), page.locator("#fcad-model-select").selectOption("battery-tray")]);
    await page.waitForFunction(() => document.getElementById("axesSvg").childElementCount > 0);
    const next = await notes();
    assert.deepEqual([alone.slugs, next.slugs], [[], []], label("no slug may show in full screen"));
    assert.deepEqual([alone.places.length, next.places], [1, alone.places], label("the controls stay in place in full screen"));

    assert.deepEqual(errors, [], label(errors.join("; ")));
    await context.close();
    console.log(`PASS steady viewer ${vp.name}: edits stay in one page and canvas, no slug, no jump, no blink`);
  };
  await verifyViewerControls();
  // eight parts on top of each other, so the seventh partial shadow map exercises the full-scene fallback
  const verifyTallStack = async () => {
    const page = await browser.newPage({ viewport: { width: 1000, height: 700 } });
    page.setDefaultTimeout(30000);
    const errors = [];
    page.on("pageerror", (err) => errors.push(err.message));
    page.on("console", (msg) => {
      if (/WebGL: |GL_INVALID/.test(msg.text())) errors.push(msg.text());
    });
    await page.route("**/demos/drawer-organizer/viewer.html", (route) => {
      const html = readFileSync(join(SITE_DIR, "demos", "drawer-organizer", "viewer.html"), "utf8");
      const data = html.match(/\n  var DATA = (.*);\n/)[1], scene = JSON.parse(data);
      const [part] = scene.parts, height = 50;
      scene.parts = Array.from({ length: 8 }, (_, at) => ({
        ...part, name: `tray-${at + 1}`, explode: [0, 0, at * 20],
        assembledMat: part.assembledMat.map((value, i) => (i === 14 ? value + at * height : value)),
        assembledBounds: part.assembledBounds.map((value, i) => (i % 3 === 2 ? value + at * height : value)),
      }));
      scene.assembledBounds = [...part.assembledBounds.slice(0, 5), part.assembledBounds[5] + 7 * height];
      return route.fulfill({ contentType: "text/html; charset=utf-8", body: html.replace(data, () => JSON.stringify(scene)) });
    });
    await page.goto(`${origin}/demos/drawer-organizer/viewer.html`);
    // the cube is the last thing that a frame draws, so it turns only while whole frames go on
    const cube = () => page.locator("#axesSvg").innerHTML();
    const drawnAfter = async (what, act) => {
      const last = await cube();
      await act();
      await until(page, (old) => document.getElementById("axesSvg").innerHTML !== old, last).catch((cause) => {
        throw new Error(`eight stacked parts: no frame after ${what}: ${errors.join("; ")}`, { cause });
      });
    };
    await until(page, () => document.getElementById("axesSvg").childElementCount > 0).catch((cause) => {
      throw new Error(`eight stacked parts: no first frame: ${errors.join("; ")}`, { cause });
    });
    assert.equal(await page.locator("#overallDims").textContent(), "140 × 100 × 390 mm");
    await drawnAfter("a turn", () => page.locator('#axesSvg [data-look="front"]').click());
    await page.locator("#btnExplode").click();
    assert.equal(await page.locator("#explodeVal").textContent(), "60%");
    const homeOpacity = () => page.locator("#btnReset").evaluate((el) => getComputedStyle(el).opacity);
    await page.mouse.move(0, 0);
    assert.equal(await homeOpacity(), "0");
    await page.locator("#axesSvg").hover();
    assert.equal(await homeOpacity(), "1");
    await drawnAfter("Explode", () => page.locator("#btnReset").click());
    await page.locator("#btnCut").click();
    await drawnAfter("a cut", () => page.locator('#axesSvg [data-look="top"]:not(.turn)').click());
    assert.deepEqual(errors, [], `eight stacked parts: ${errors.join("; ")}`);
    await page.close();
    console.log("PASS eight stacked parts: every frame draws, also exploded and cut");
  };

  // a model that no longer says what can be played, while somebody plays it
  const verifyLostTracks = async (how) => {
    const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    page.setDefaultTimeout(30000);
    const errors = [];
    page.on("pageerror", (err) => errors.push(err.message));
    page.on("console", (msg) => {
      if (/WebGL: |GL_INVALID/.test(msg.text())) errors.push(msg.text());
    });
    const label = (what) => `playback gone after ${how}: ${what}`;
    await page.goto(`${origin}/`, { waitUntil: "load" });
    await page.click("#d-phone-stand");
    const viewer = page.frameLocator("#demo-view");
    await until(page, () => document.getElementById("demo-view").contentDocument?.getElementById("overallDims")?.textContent === "76 × 118 × 96.4 mm");
    await viewer.locator("#btnMotion").click();
    if (how === "a scrub") {
      await viewer.locator("#playRange").evaluate((el) => {
        el.value = "300";
        el.dispatchEvent(new Event("input", { bubbles: true }));
      });
    }
    assert.equal(await viewer.locator("#btnPlay").textContent(), how === "a scrub" ? "Play" : "Pause");
    const swaps = await page.evaluate(() => document.getElementById("demo-view").contentWindow.fcadViewer.swaps);
    await page.click("#code-tab");
    await until(page, () => document.getElementById("demo-editor").value.includes("design(parts:"));
    const run = async (source, isDone) => {
      await page.locator("#demo-editor").evaluate((el, text) => {
        el.value = text;
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }, source);
      await page.click("#playground-run");
      await until(page, isDone).catch((cause) => { throw new Error(label(errors.join("; ")), { cause }); });
    };
    const example = await page.locator("#demo-editor").inputValue();
    const start = example.indexOf("    let axis = axis("), end = example.indexOf("    design(parts:");
    assert.ok(start > 0 && end > start, "the example must say what can be played");
    const still = example.slice(0, start) + example.slice(end).replace(/, requirements: \[.*?\]\)/, ")");
    assert.ok(!still.includes("requirements:"));
    await run(still, () => document.getElementById("playground-status").dataset.state === "ready" &&
      document.getElementById("demo-view").contentDocument.getElementById("btnMotion").style.display === "none");
    assert.ok(await page.evaluate(() => document.getElementById("demo-view").contentWindow.fcadViewer.swaps) > swaps, label("the model must change in place"));
    assert.equal(await viewer.locator("#playGroup").isVisible(), false, label("nothing is left to play"));
    assert.equal(await viewer.locator("#overallDims").textContent(), "76 × 118 × 96.4 mm");
    const cube = () => viewer.locator("#axesSvg").innerHTML();
    const last = await cube();
    await viewer.locator('#axesSvg [data-look="front"]').click();
    await until(page, (old) => document.getElementById("demo-view").contentDocument.getElementById("axesSvg").innerHTML !== old, last);
    const link = () => page.evaluate(() => JSON.parse(document.getElementById("demo-view").contentWindow.fcadViewer.view()).link);
    assert.equal(await link(), "#view=front", label("the link must not name a motion"));

    await run(example, () => document.getElementById("demo-view").contentDocument.getElementById("btnMotion").style.display === "");
    await viewer.locator("#btnMotion").click();
    assert.equal(await viewer.locator("#btnPlay").textContent(), "Pause", label("a motion that comes back plays"));
    assert.deepEqual(errors, [], label(errors.join("; ")));
    await page.close();
    console.log(`PASS ${label("the viewer goes on without it")}`);
  };

  await Promise.all([VIEWPORTS[0], SHORT_IPHONE_VIEWPORTS[0]].map(verifyNoJank));
  await verifyTallStack();
  if (existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"))) await Promise.all(["a scrub", "Play"].map(verifyLostTracks));

  // A thumb on the viewer inside of a page, whose first press also has to work, and then on the whole screen
  const verifyThumbs = async (vp) => {
    const context = await browser.newContext({ viewport: { width: vp.width, height: vp.height }, hasTouch: true, isMobile: true });
    const page = await context.newPage();
    page.setDefaultTimeout(30000);
    const errors = [];
    page.on("pageerror", (err) => errors.push(err.message));
    await page.goto(`${origin}/`, { waitUntil: "load" });
    await page.click("#d-phone-stand");
    const viewer = page.frameLocator("#demo-view");
    await until(page, () => document.getElementById("demo-view").contentDocument?.getElementById("overallDims")?.textContent === "76 × 118 × 96.4 mm");
    await page.locator("#demo-view").evaluate((el) => el.scrollIntoView({ block: "center" }));
    const label = (what) => `${vp.name} (${vp.width}x${vp.height}): ${what}`;
    const shield = page.locator(".stage .shield");
    const cube = () => viewer.locator("#axesSvg").evaluate((el) => el.innerHTML);
    const still = await cube();
    // by its place on the screen, as a finger does it, whatever lies over it
    const tapAt = async (selector) => {
      const box = await viewer.locator(selector).boundingBox();
      await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2);
    };
    const linkHas = (text) => until(page, (want) => document.getElementById("demo-view").contentWindow.location.hash.includes(want), text)
      .catch((err) => { throw new Error(label(`the link never had ${text}`), { cause: err }); });

    assert.equal(await shield.isVisible(), true, label("a finger scrolls the page at first"));
    await tapAt("#btnDims");
    await linkHas("dims=on");
    assert.equal(await shield.isVisible(), false, label("a pressed control opens the viewer"));
    await tapAt("#btnDims");
    await shield.evaluate((el) => { el.hidden = false; });
    await tapAt("#btnTools");
    await viewer.locator("#tools.open").waitFor();
    assert.equal(await shield.isVisible(), false, label("the menu must not open below the shield"));
    await assertTouchTargets(label("menu in the page"), viewer);
    await tapAt("#btnCut");
    await linkHas("cut=");
    await assertTouchTargets(label("cut in the page"), viewer);
    await tapAt('#cutAxes [data-axis="0"]');
    await linkHas("x:");
    assert.equal(await cube(), still, label("a press on a control must not turn the model"));
    await tapAt("#btnTools");
    await tapAt("#btnCut");
    await tapAt('#axesSvg [data-look="top"] text');
    await linkHas("view=top");
    await assertCubeTargets(label("cube in the page"), page, viewer);
    for (const id of ["demo-open", "demo-3mf", "demo-get"]) {
      const box = await page.locator(`#${id}`).boundingBox();
      assert.ok(box.height >= 43.9 && box.width >= 43.9, label(`#${id} is only ${box.width}x${box.height}`));
    }

    await page.goto(`${origin}/demos/phone-stand/viewer.html`);
    await page.waitForFunction(() => document.getElementById("axesSvg").childElementCount > 0);
    const whole = () => page.locator("#axesSvg").evaluate((el) => el.innerHTML);
    const first = await whole();
    const names = await assertTouchTargets(label("whole screen"), page);
    for (const id of ["fcad-model-select", "btnAssembled", "btnPlate", "btnReset", "btnCut", "btnExplode", "btnMotion", "btnLegend", "btnDims", "axesSvg"]) {
      assert.ok(names.includes(id), label(`${id} must be in sight on the whole screen`));
    }
    await page.locator("#btnExplode").tap();
    assert.equal(await page.locator("#explodeVal").textContent(), "60%");
    await page.locator("#btnCut").tap();
    await assertTouchTargets(label("cut and exploded on the whole screen"), page);
    assert.equal(await whole(), first, label("a press on a control must not turn the model"));
    await assertCubeTargets(label("cube on the whole screen"), page, page);

    // the tools show the same viewer below their own title
    if (existsSync(join(SITE_DIR, "demos", "feruscad_model.wasm.gz"))) {
      for (const tool of ["drill-guide", "organizer", "hose-adapter", "project-box"]) {
        await page.goto(`${origin}/tools/${tool}/`, { waitUntil: "load" });
        const own = page.frameLocator("#model-view");
        await own.locator("#axesSvg > *").first().waitFor({ state: "attached" });
        await page.locator("#model-view").evaluate((el) => el.scrollIntoView({ block: "center" }));
        await showTools(own);
        await assertTouchTargets(label(tool), own);
      }
      // the box opens exploded, so its slider is in sight below the shield
      const box = page.frameLocator("#model-view"), cover = page.locator(".shield");
      const slider = box.locator("#explodeRange");
      await page.click("#model-tab");
      await page.locator("#model-view").evaluate((el) => el.scrollIntoView({ block: "center" }));
      for (const [share, told] of [[0.25, 25], [1, 100], [0, 0]]) {
        await cover.evaluate((el) => { el.hidden = false; });
        const place = await slider.boundingBox();
        await page.touchscreen.tap(place.x + 12 + share * (place.width - 24), place.y + place.height / 2);
        await cover.waitFor({ state: "hidden" });
        const value = Number(await slider.inputValue());
        assert.ok(Math.abs(value - told) <= 2, label(`the first press on the slider at ${told}% gave ${value}%`));
        assert.equal(await box.locator("#explodeVal").textContent(), `${value}%`);
      }
    }
    assert.deepEqual(errors, [], label(errors.join("; ")));
    await context.close();
    console.log(`PASS ${label("44 px controls and head-on cube faces in the page and on the whole screen, 44 px controls in the tools, and a slider that follows the first press")}`);
  };
  await Promise.all([...SHORT_IPHONE_VIEWPORTS, VIEWPORTS.find((vp) => vp.hasTouch)].map(verifyThumbs));

  const verifyFooterAndAgents = async () => {
    const expectedFooter = ["GitHub", "Tools", "Documentation", "AI agents", "License"];
    const rawLlms = await Promise.all([
      fetch(`${origin}/llms.txt`),
      fetch(`${origin}/llms-full.txt`),
    ]);
    for (const [label, res] of [["/llms.txt", rawLlms[0]], ["/llms-full.txt", rawLlms[1]]]) {
      assert.equal(res.status, 200, `${label} must remain publicly available`);
      const text = await res.text();
      assert.ok(text.includes("FerusCAD") && text.length > 500, `${label} must serve non-empty docs`);
    }

    for (const vp of [...VIEWPORTS, SHORT_IPHONE_VIEWPORTS[0]]) {
      for (const colorScheme of ["light", "dark"]) {
        const context = await browser.newContext({
          viewport: { width: vp.width, height: vp.height },
          colorScheme,
          permissions: ["clipboard-read", "clipboard-write"],
        });
        const page = await context.newPage();
        const errors = [];
        page.on("pageerror", (e) => errors.push(e.message));
        page.on("console", (msg) => {
          if (msg.type() === "error" && !isOptionalAbsentCadConsoleError(msg, origin)) {
            errors.push(msg.text());
          }
        });

        for (const path of ["/", "/convert/", "/agents/"]) {
          await page.goto(`${origin}${path}`, { waitUntil: "domcontentloaded" });
          const footerLinks = await page.locator("footer nav a").evaluateAll((els) =>
            els.map((a) => ({ text: a.textContent.trim(), href: a.getAttribute("href") }))
          );
          assert.deepEqual(
            footerLinks.map((l) => l.text),
            expectedFooter,
            `${vp.name} ${colorScheme} ${path}: footer links mismatch`
          );
          assert.ok(
            !footerLinks.some((l) => /llms(?:-full)?\.txt/i.test(l.text) || /llms(?:-full)?\.txt/i.test(l.href || "")),
            `${vp.name} ${colorScheme} ${path}: raw llms links must not appear in footer`
          );
          assert.equal(footerLinks[1].href, "/tools/", `${path}: Tools footer link must target /tools/`);
          assert.equal(footerLinks[3].href, "/agents/", `${path}: AI agents footer link must target /agents/`);
          const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
          assert.ok(overflow <= 1, `${vp.name} ${colorScheme} ${path}: horizontal overflow ${overflow}px`);
        }

        const agentsBody = await page.locator("main").innerText();
        assertPublicPlaygroundCopy(agentsBody, `${vp.name} ${colorScheme} /agents/`);
        const llmsLinks = await page.locator('main a[href="/llms.txt"], main a[href="/llms-full.txt"]').evaluateAll((els) =>
          [...new Set(els.map((a) => a.getAttribute("href")))].sort()
        );
        assert.deepEqual(llmsLinks, ["/llms-full.txt", "/llms.txt"], `${vp.name} ${colorScheme} /agents/: must link both llms files`);

        const firstCopy = page.locator(".cmd .copy").first();
        await firstCopy.click();
        await page.waitForFunction(() => document.querySelector(".cmd .copy")?.textContent === "Copied");

        assert.deepEqual(errors, [], `${vp.name} ${colorScheme} /agents/ errors: ${errors.join("; ")}`);
        await context.close();
      }
    }
    console.log("PASS footer and /agents/ onboarding page (desktop + mobile, light + dark)");
  };
  const verifySteadyEditUi = async () => {
    const viewports = [
      VIEWPORTS[0],
      VIEWPORTS[1],
      SHORT_IPHONE_VIEWPORTS[0],
    ];
    for (const vp of viewports) {
      const context = await browser.newContext({
        viewport: { width: vp.width, height: vp.height },
        hasTouch: vp.isMobile,
        isMobile: vp.isMobile,
      });
      const page = await context.newPage();
      const errors = [];
      page.on("pageerror", (e) => errors.push(e.message));
      page.on("console", (msg) => {
        if (msg.type() === "error" && !isOptionalAbsentCadConsoleError(msg, origin)) {
          errors.push(msg.text());
        }
      });

      await page.addInitScript(() => {
        const RealWorker = window.Worker;
        window.steadyBuildDelayMs = 0;
        window.steadyHoldBuilds = false;
        window.steadyRelease = [];
        window.steadyWorkerBuilds = 0;
        window.Worker = class SteadyMockWorker {
          constructor(url, options) {
            this.real = new RealWorker(url, options);
            this.onmessage = null;
            this.onerror = null;
            this.real.onmessage = (event) => {
              const msg = event.data;
              const deliver = () => this.onmessage?.(event);
              if (msg?.op === "preview" || msg?.op === "finish") {
                if (window.steadyHoldBuilds) {
                  window.steadyRelease.push(deliver);
                  return;
                }
                const delay = Number(window.steadyBuildDelayMs || 0);
                if (delay > 0) {
                  setTimeout(deliver, delay);
                  return;
                }
              }
              deliver();
            };
            this.real.onerror = (event) => this.onerror?.(event);
          }
          postMessage(message) {
            if (message?.op === "preview") window.steadyWorkerBuilds += 1;
            this.real.postMessage(message);
          }
          terminate() {
            this.real.terminate();
          }
        };
      });

      await page.goto(`${origin}/`, { waitUntil: "networkidle" });
      await page.click("#d-cable-organizer");
      await page.waitForFunction(
        () => document.querySelector("#d-cable-organizer")?.getAttribute("aria-selected") === "true" &&
          Boolean(document.querySelector('#demo-params input[data-param="cable_dia"]')),
      );

      // warm up the worker once so subsequent fast-edit measurements reflect real fast edits
      await page.locator('#demo-params input[data-param="count"]').evaluate((el) => {
        el.value = "6";
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await page.waitForFunction(() => document.getElementById("playground-status")?.dataset.state === "ready", null, { timeout: 30000 });
      await page.click("#playground-reset");
      await page.waitForFunction(() => document.getElementById("playground-status")?.dataset.state === "idle");

      const installProbe = async () => page.evaluate(() => {
        const runBtn = document.getElementById("playground-run");
        const statusBar = document.getElementById("playground-status-bar");
        const statusEl = document.getElementById("playground-status");
        const progressEl = document.getElementById("playground-progress");
        const sliderEl = document.querySelector('#demo-params input[data-param="cable_dia"]');
        const rectOf = (el) => {
          const r = el.getBoundingClientRect();
          return { x: Math.round(r.x * 10) / 10, y: Math.round(r.y * 10) / 10, w: Math.round(r.width * 10) / 10, h: Math.round(r.height * 10) / 10 };
        };
        const probe = {
          baselineRun: { text: runBtn.textContent, disabled: runBtn.disabled, opacity: getComputedStyle(runBtn).opacity, rect: rectOf(runBtn) },
          baselineSliderY: sliderEl ? rectOf(sliderEl).y : null,
          runChanged: false,
          layoutShifted: false,
          progressTransitions: [],
          statusTextsSeen: [],
        };
        const sample = () => {
          const curRect = rectOf(runBtn);
          const curOpacity = getComputedStyle(runBtn).opacity;
          if (
            runBtn.textContent !== probe.baselineRun.text ||
            runBtn.disabled !== false ||
            curOpacity !== probe.baselineRun.opacity ||
            Math.abs(curRect.x - probe.baselineRun.rect.x) > 0.5 ||
            Math.abs(curRect.y - probe.baselineRun.rect.y) > 0.5 ||
            Math.abs(curRect.w - probe.baselineRun.rect.w) > 0.5 ||
            Math.abs(curRect.h - probe.baselineRun.rect.h) > 0.5
          ) {
            probe.runChanged = true;
          }
          const curSlider = document.querySelector('#demo-params input[data-param="cable_dia"]');
          if (curSlider && probe.baselineSliderY != null) {
            if (Math.abs(rectOf(curSlider).y - probe.baselineSliderY) > 0.5) {
              probe.layoutShifted = true;
            }
          }
          const active = progressEl.dataset.active === "true";
          if (probe.progressTransitions.at(-1) !== active) {
            probe.progressTransitions.push(active);
          }
          const visText = statusBar.dataset.visible === "true" ? statusEl.textContent.trim() : "";
          if (visText && probe.statusTextsSeen.at(-1) !== visText) {
            probe.statusTextsSeen.push(visText);
          }
        };
        const obs = new MutationObserver(sample);
        obs.observe(document.getElementById("demo-workbench"), {
          attributes: true,
          subtree: true,
          characterData: true,
          childList: true,
        });
        sample();
        window.__steadyProbe = { probe, obs, sample };
      });

      const readProbe = async () => page.evaluate(() => {
        window.__steadyProbe.sample();
        window.__steadyProbe.obs.disconnect();
        return window.__steadyProbe.probe;
      });

      // 1) Rapid fast slider edits: Run stays stable, zero layout shift, zero "Updating..." or "Updated" flashes
      await installProbe();
      for (const val of ["6", "6.5", "7", "7.5", "8"]) {
        await page.locator('#demo-params input[data-param="cable_dia"]').evaluate((el, v) => {
          el.value = v;
          el.dispatchEvent(new Event("input", { bubbles: true }));
        }, val);
        await page.waitForTimeout(30);
      }
      await page.locator('#demo-params input[data-param="cable_dia"]').evaluate((el) => {
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await page.waitForFunction(() => document.getElementById("playground-status")?.dataset.state === "ready", null, { timeout: 30000 });
      const fastReport = await readProbe();
      assert.equal(fastReport.runChanged, false, `${vp.name}: Run button changed during rapid fast slider edits`);
      assert.equal(fastReport.layoutShifted, false, `${vp.name}: layout shifted during rapid fast slider edits`);
      assert.deepEqual(fastReport.progressTransitions, [false], `${vp.name}: fast edits must not flash progress bar: ${JSON.stringify(fastReport.progressTransitions)}`);
      assert.deepEqual(fastReport.statusTextsSeen, [], `${vp.name}: fast edits must not flash Updating/Updated: ${JSON.stringify(fastReport.statusTextsSeen)}`);
      assert.equal(await page.textContent("#playground-status"), "");
      assert.equal(await page.getAttribute("#playground-status-bar", "data-visible"), "false");

      // 2) Sustained wait across rapid edits: one quiet delayed indicator stays steady across edits, no blink, no shift
      await page.evaluate(() => { window.steadyHoldBuilds = true; window.steadyRelease = []; });
      await installProbe();
      await page.locator('#demo-params input[data-param="cable_dia"]').evaluate((el) => {
        el.value = "8.5";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      // before 320 ms delay, indicator stays suppressed
      await page.waitForTimeout(120);
      assert.equal(await page.getAttribute("#playground-progress", "data-active"), "false", `${vp.name}: progress must stay delayed at 120 ms`);
      assert.equal(await page.getAttribute("#playground-status-bar", "data-visible"), "false");

      // supersede with another rapid edit before 320 ms — the wait chain continues toward one delayed indicator
      await page.locator('#demo-params input[data-param="cable_dia"]').evaluate((el) => {
        el.value = "9";
        el.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await page.waitForFunction(() => document.getElementById("playground-progress")?.dataset.active === "true", null, { timeout: 2000 });
      assert.equal(await page.textContent("#playground-status"), "Updating…");
      assert.equal(await page.getAttribute("#demo-3mf", "aria-disabled"), "true");

      // issue another rapid edit while indicator is active — it must stay calmly ON (no blink off/on)
      await page.locator('#demo-params input[data-param="cable_dia"]').evaluate((el) => {
        el.value = "9.5";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await page.waitForTimeout(120);
      assert.equal(await page.getAttribute("#playground-progress", "data-active"), "true", `${vp.name}: rapid edit must not blink active progress off`);

      // release worker so final edit finishes cleanly
      await page.evaluate(() => {
        window.steadyHoldBuilds = false;
        const pending = window.steadyRelease.splice(0);
        for (const fn of pending) fn();
      });
      await page.waitForFunction(() => document.getElementById("playground-status")?.dataset.state === "ready", null, { timeout: 30000 });
      const sustainedReport = await readProbe();
      assert.equal(sustainedReport.runChanged, false, `${vp.name}: Run button changed during sustained rapid edits`);
      assert.equal(sustainedReport.layoutShifted, false, `${vp.name}: layout shifted during sustained rapid edits`);
      assert.deepEqual(sustainedReport.progressTransitions, [false, true, false], `${vp.name}: expected exactly one quiet progress cycle, got ${JSON.stringify(sustainedReport.progressTransitions)}`);
      assert.deepEqual(sustainedReport.statusTextsSeen, ["Updating…"], `${vp.name}: expected only Updating... during sustained wait, got ${JSON.stringify(sustainedReport.statusTextsSeen)}`);
      assert.equal(await page.getAttribute("#demo-3mf", "aria-disabled"), null);
      assert.match(await page.textContent("#demo-export"), /cable_dia=9\.5mm/);

      // 3) Code Run (sustained + duplicate click ignored + zero layout shift + stable Run)
      await page.click("#code-tab");
      const baseCode = await page.inputValue("#demo-editor");
      await page.evaluate(() => { window.steadyHoldBuilds = true; window.steadyRelease = []; window.steadyWorkerBuilds = 0; });
      await installProbe();
      await page.locator("#demo-editor").evaluate((el, src) => {
        el.value = src.replace("input count: Int = 5", "input count: Int = 6");
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }, baseCode);
      assert.equal(await page.textContent("#playground-status"), "Run to apply edits");
      await page.click("#playground-run");
      await page.click("#playground-run"); // duplicate click for identical in-flight code build is ignored
      await page.waitForFunction(() => document.getElementById("playground-progress")?.dataset.active === "true", null, { timeout: 2000 });
      assert.equal(await page.evaluate(() => window.steadyWorkerBuilds), 1, `${vp.name}: duplicate Run click must not restart identical build`);
      await page.evaluate(() => {
        window.steadyHoldBuilds = false;
        const pending = window.steadyRelease.splice(0);
        for (const fn of pending) fn();
      });
      await page.waitForFunction(() => document.getElementById("playground-status")?.dataset.state === "ready", null, { timeout: 30000 });
      const codeReport = await readProbe();
      assert.equal(codeReport.runChanged, false, `${vp.name}: Run button changed during Code Run`);
      assert.deepEqual(codeReport.progressTransitions, [false, true, false], `${vp.name}: Code Run progress transitions: ${JSON.stringify(codeReport.progressTransitions)}`);
      assert.deepEqual(codeReport.statusTextsSeen, ["Run to apply edits", "Updating…"], `${vp.name}: Code Run status sequence: ${JSON.stringify(codeReport.statusTextsSeen)}`);
      assert.equal(await page.textContent("#playground-status"), "");
      assert.equal(await page.getAttribute("#playground-status-bar", "data-visible"), "false");

      assert.deepEqual(errors, [], `${vp.name} steady edit UI errors: ${errors.join("; ")}`);
      await context.close();
    }
    console.log("PASS steady edit UI: stable Run, delayed progress across rapid edits, zero layout shifts (desktop + mobile)");
  };
  await verifySteadyEditUi();

  const verifyFullScreenModelPicker = async () => {
    const checkStandalonePicker = async (viewerPage, expectedSlug, vpLabel, isMobile) => {
      await viewerPage.waitForFunction(
        (slug) => {
          const select = document.getElementById("fcad-model-select");
          return Boolean(
            select &&
            select.value === slug &&
            document.getElementById("axesSvg")?.childElementCount > 0,
          );
        },
        expectedSlug,
        { timeout: 15000 },
      );
      const info = await viewerPage.evaluate(() => {
        const select = document.getElementById("fcad-model-select");
        const rawTitle = document.getElementById("title");
        const chevron = document.querySelector(".fcad-picker-chevron");
        const titleCard = document.querySelector(".hud.top-left .title-card");
        const topRight = document.querySelector(".hud.top-right");
        const modeBar = document.getElementById("modeBar");
        const rectOf = (el) => {
          if (!el) return null;
          const r = el.getBoundingClientRect();
          return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height };
        };
        const overlaps = (a, b) => {
          if (!a || !b || a.width <= 0 || b.width <= 0) return false;
          return a.left < b.right - 1 && a.right > b.left + 1 && a.top < b.bottom - 1 && a.bottom > b.top + 1;
        };
        const tRect = rectOf(titleCard);
        const rRect = rectOf(topRight);
        const mRect = modeBar && getComputedStyle(modeBar).display !== "none" ? rectOf(modeBar) : null;
        const cRect = rectOf(chevron);
        const cStyle = chevron ? getComputedStyle(chevron) : null;
        return {
          title: document.title,
          rawTitleHidden: getComputedStyle(rawTitle).display === "none",
          selectedValue: select.value,
          selectedText: select.options[select.selectedIndex]?.textContent.trim() || "",
          groups: Array.from(select.querySelectorAll("optgroup"), (g) => Array.from(g.children, (o) => o.value)),
          optionValues: [...select.options].map((o) => o.value),
          optionLabels: [...select.options].map((o) => o.textContent.trim()),
          fontSize: parseFloat(getComputedStyle(select).fontSize),
          chevronVisible: Boolean(cRect && cRect.width >= 10 && cRect.height >= 10 && cStyle && cStyle.display !== "none" && parseFloat(cStyle.opacity) > 0.3),
          titleOverlapsRight: overlaps(tRect, rRect),
          titleOverlapsMode: overlaps(tRect, mRect),
          modeOverlapsRight: overlaps(mRect, rRect),
          cutActive: document.getElementById("btnCut")?.classList.contains("active") || false,
          hash: location.hash,
        };
      });
      assert.equal(info.rawTitleHidden, true, `${vpLabel} (${expectedSlug}): raw slug #title must be hidden`);
      assert.equal(info.selectedValue, expectedSlug, `${vpLabel} (${expectedSlug}): dropdown value mismatch`);
      assert.equal(info.selectedText, EXPECTED_TITLES[expectedSlug], `${vpLabel} (${expectedSlug}): friendly title mismatch`);
      assert.equal(info.title, `${EXPECTED_TITLES[expectedSlug]} · FerusCAD`, `${vpLabel} (${expectedSlug}): page title must be friendly`);
      assert.deepEqual(info.groups, [FEATURED_SLUGS, MORE_SLUGS], `${vpLabel}: standalone groups mismatch`);
      assert.deepEqual(info.optionValues, DEMOS.map((d) => d.slug), `${vpLabel}: standalone picker must list all 10 models`);
      assert.ok(
        info.optionLabels.every((lbl, idx) => lbl === EXPECTED_TITLES[info.optionValues[idx]]),
        `${vpLabel}: standalone labels must all be friendly`,
      );
      assert.equal(info.chevronVisible, true, `${vpLabel} (${expectedSlug}): dropdown arrow must be visible`);
      if (isMobile) {
        assert.ok(info.fontSize >= 16, `${vpLabel} (${expectedSlug}): mobile select font-size must be >= 16px, got ${info.fontSize}`);
      }
      assert.equal(info.titleOverlapsRight, false, `${vpLabel} (${expectedSlug}): title-card overlaps top-right HUD`);
      assert.equal(info.titleOverlapsMode, false, `${vpLabel} (${expectedSlug}): title-card overlaps modeBar`);
      assert.equal(info.modeOverlapsRight, false, `${vpLabel} (${expectedSlug}): modeBar overlaps top-right HUD`);
      return info;
    };

    const fullScreenViewports = [
      { name: "desktop-fullscreen", width: 1440, height: 900, isMobile: false, hasTouch: false },
      { name: "mobile-touch-fullscreen", width: 390, height: 844, isMobile: true, hasTouch: true },
      { name: "mobile-short-fullscreen", width: 390, height: 664, isMobile: true, hasTouch: true },
    ];

    const batteryHtml = readFileSync(join(SITE_DIR, "demos", "battery-tray", "viewer.html"), "utf8");

    for (const vp of fullScreenViewports) {
      const context = await browser.newContext({
        viewport: { width: vp.width, height: vp.height },
        isMobile: vp.isMobile,
        hasTouch: vp.hasTouch,
      });
      const errors = [];
      const watchPage = (p) => {
        p.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
        p.on("console", (msg) => {
          if (msg.type() === "error" && !isOptionalAbsentCadConsoleError(msg, origin)) {
            errors.push(`console.error: ${msg.text()}`);
          }
        });
      };

      // 1) Direct standalone full-screen route + switching with Cross-section active
      const standalone = await context.newPage();
      watchPage(standalone);
      await standalone.goto(`${origin}/demos/battery-tray/viewer.html`, { waitUntil: "networkidle" });
      await checkStandalonePicker(standalone, "battery-tray", `${vp.name} standalone`, vp.isMobile);

      // Turn on Cross-section (tap on touch viewports, click on desktop) and wait for #cut= hash
      if (vp.hasTouch) {
        await standalone.locator("#btnCut").tap();
      } else {
        await standalone.locator("#btnCut").click();
      }
      await standalone.waitForFunction(() => (
        document.getElementById("btnCut")?.classList.contains("active") &&
        location.hash.includes("cut=")
      ), null, { timeout: 5000 });
      await checkStandalonePicker(standalone, "battery-tray", `${vp.name} standalone+cut`, vp.isMobile);
      if (SCREENSHOT_DIR && vp.name === "mobile-touch-fullscreen") {
        mkdirSync(SCREENSHOT_DIR, { recursive: true });
        await standalone.screenshot({ path: join(SCREENSHOT_DIR, "fullscreen-battery-tray-cut-mobile.png") });
      }

      // Switch models while Cross-section is active without leaving full screen
      await Promise.all([
        standalone.waitForURL((u) => u.pathname.endsWith("/demos/cable-organizer/viewer.html"), { timeout: 15000 }),
        standalone.locator("#fcad-model-select").selectOption("cable-organizer"),
      ]);
      const afterCutSwitch = await checkStandalonePicker(standalone, "cable-organizer", `${vp.name} switched-from-cut`, vp.isMobile);
      assert.equal(afterCutSwitch.cutActive, false, `${vp.name}: switching models from cross-section must start clean`);
      assert.equal(afterCutSwitch.hash, "", `${vp.name}: switching models must clear stale #cut hash`);
      if (SCREENSHOT_DIR && vp.name === "mobile-touch-fullscreen") {
        await standalone.screenshot({ path: join(SCREENSHOT_DIR, "fullscreen-cable-organizer-mobile.png") });
      }

      // Switch to a multi-part animated model too
      await Promise.all([
        standalone.waitForURL((u) => u.pathname.endsWith("/demos/planetary-gearbox/viewer.html"), { timeout: 15000 }),
        standalone.locator("#fcad-model-select").selectOption("planetary-gearbox"),
      ]);
      await checkStandalonePicker(standalone, "planetary-gearbox", `${vp.name} switched-gearbox`, vp.isMobile);
      await standalone.close();

      // 2) Main page -> Full screen ↗ -> cross-section -> switch model -> return syncs main page
      const mainPage = await context.newPage();
      watchPage(mainPage);
      await mainPage.goto(`${origin}/`, { waitUntil: "networkidle" });
      await mainPage.click("#d-battery-tray");
      await mainPage.waitForFunction(() => (
        document.getElementById("demo-view")?.contentWindow?.location?.pathname?.endsWith("/demos/battery-tray/viewer.html") &&
        document.getElementById("demo-open")?.getAttribute("href") === "demos/battery-tray/viewer.html"
      ));

      const [fsPage] = await Promise.all([
        context.waitForEvent("page"),
        mainPage.locator("#demo-open").click(),
      ]);
      watchPage(fsPage);
      await fsPage.waitForLoadState("networkidle");
      await checkStandalonePicker(fsPage, "battery-tray", `${vp.name} from-main`, vp.isMobile);

      // Turn on cross-section in full screen and switch to plant-pot
      await fsPage.locator("#btnCut").click();
      await fsPage.waitForFunction(() => document.getElementById("btnCut")?.classList.contains("active") && location.hash.includes("cut="));
      await Promise.all([
        fsPage.waitForURL((u) => u.pathname.endsWith("/demos/plant-pot/viewer.html"), { timeout: 15000 }),
        fsPage.locator("#fcad-model-select").selectOption("plant-pot"),
      ]);
      const plantInfo = await checkStandalonePicker(fsPage, "plant-pot", `${vp.name} fs-to-plant-pot`, vp.isMobile);
      assert.equal(plantInfo.cutActive, false, `${vp.name}: plant-pot after cut switch must reset cross-section`);

      // Close full-screen tab and return to main page -> selection must be synced
      await fsPage.close();
      await mainPage.bringToFront();
      await mainPage.evaluate(() => window.dispatchEvent(new Event("focus")));
      await mainPage.waitForFunction(() => (
        document.getElementById("d-plant-pot")?.getAttribute("aria-selected") === "true" &&
        document.getElementById("demo-view")?.contentWindow?.location?.pathname?.endsWith("/demos/plant-pot/viewer.html") &&
        document.getElementById("demo-view")?.contentDocument?.getElementById("fcad-model-select")?.value === "plant-pot" &&
        document.getElementById("demo-open")?.getAttribute("href") === "demos/plant-pot/viewer.html"
      ), null, { timeout: 15000 });

      // 3) Customized blob: full-screen viewer also gets picker and switches cleanly + syncs main page
      await mainPage.click("#d-battery-tray");
      await mainPage.waitForFunction(() => document.getElementById("demo-view")?.contentWindow?.location?.pathname?.endsWith("/demos/battery-tray/viewer.html"));
      await mainPage.evaluate((html) => {
        const api = window.FERUSCAD_SHOWCASE;
        api.setViewerHtml("battery-tray", html, api.getSelectionToken());
      }, batteryHtml);
      await mainPage.waitForFunction(() => (document.getElementById("demo-open")?.getAttribute("href") || "").startsWith("blob:"));

      const [blobFsPage] = await Promise.all([
        context.waitForEvent("page"),
        mainPage.locator("#demo-open").click(),
      ]);
      watchPage(blobFsPage);
      await blobFsPage.waitForLoadState("load");
      await checkStandalonePicker(blobFsPage, "battery-tray", `${vp.name} blob-fs`, vp.isMobile);
      await blobFsPage.locator("#btnCut").click();
      await blobFsPage.waitForFunction(() => document.getElementById("btnCut")?.classList.contains("active"));
      await Promise.all([
        blobFsPage.waitForURL((u) => u.pathname.endsWith("/demos/wall-bracket/viewer.html"), { timeout: 15000 }),
        blobFsPage.locator("#fcad-model-select").selectOption("wall-bracket"),
      ]);
      await checkStandalonePicker(blobFsPage, "wall-bracket", `${vp.name} blob-fs-switched`, vp.isMobile);
      await blobFsPage.close();
      await mainPage.bringToFront();
      await mainPage.evaluate(() => window.dispatchEvent(new Event("focus")));
      await mainPage.waitForFunction(() => (
        document.getElementById("d-wall-bracket")?.getAttribute("aria-selected") === "true" &&
        document.getElementById("demo-view")?.contentWindow?.location?.pathname?.endsWith("/demos/wall-bracket/viewer.html")
      ), null, { timeout: 15000 });

      // 4) Same-tab navigation to standalone full-screen route -> switch -> Back syncs main page
      await mainPage.goto(`${origin}/demos/battery-tray/viewer.html`, { waitUntil: "networkidle" });
      await checkStandalonePicker(mainPage, "battery-tray", `${vp.name} same-tab`, vp.isMobile);
      await Promise.all([
        mainPage.waitForURL((u) => u.pathname.endsWith("/demos/barrel-hinge/viewer.html"), { timeout: 15000 }),
        mainPage.locator("#fcad-model-select").selectOption("barrel-hinge"),
      ]);
      await checkStandalonePicker(mainPage, "barrel-hinge", `${vp.name} same-tab-switched`, vp.isMobile);
      await mainPage.goBack({ waitUntil: "networkidle" });
      await mainPage.waitForFunction(() => (
        document.getElementById("d-barrel-hinge")?.getAttribute("aria-selected") === "true" &&
        document.getElementById("demo-view")?.contentWindow?.location?.pathname?.endsWith("/demos/barrel-hinge/viewer.html")
      ), null, { timeout: 15000 });

      // 5) A part chosen on the main page survives Back, and the list, viewer, picker and links name the same part
      await mainPage.goto(`${origin}/`, { waitUntil: "networkidle" });
      for (const slug of ["cable-organizer", "spur-gears", "battery-tray"]) {
        await mainPage.click(`#d-${slug}`);
        await mainPage.waitForFunction((own) => (
          document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select")?.value === own
        ), slug);
        await mainPage.goto(`${origin}/demos/${slug}/viewer.html`, { waitUntil: "networkidle" });
        await mainPage.goBack({ waitUntil: "networkidle" });
        await mainPage.locator("#demo-view").scrollIntoViewIfNeeded();
        await mainPage.waitForFunction(() => document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select"));
        await mainPage.waitForLoadState("networkidle");
        assert.deepEqual(await mainPage.evaluate(() => {
          const view = document.getElementById("demo-view");
          return {
            selected: document.querySelector("[data-demo][aria-selected=true]").dataset.demo,
            viewer: view.contentWindow.location.pathname,
            picker: view.contentDocument.getElementById("fcad-model-select").value,
            open: document.getElementById("demo-open").getAttribute("href"),
          };
        }), {
          selected: slug,
          viewer: `/demos/${slug}/viewer.html`,
          picker: slug,
          open: `demos/${slug}/viewer.html`,
        }, `${vp.name}: Back must return to the chosen part everywhere`);
      }

      // 6) Separate homepage visits keep their own remembered model across Back
      await mainPage.goto(`${origin}/`, { waitUntil: "networkidle" });
      await mainPage.click("#d-cable-organizer");
      await mainPage.waitForFunction(() => (
        document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select")?.value === "cable-organizer"
      ));
      await mainPage.goto(`${origin}/convert/`, { waitUntil: "networkidle" });
      await mainPage.locator("header .brand").click();
      await mainPage.waitForURL((u) => u.pathname === "/", { timeout: 15000 });
      await mainPage.waitForLoadState("networkidle");
      await mainPage.click("#d-battery-tray");
      await mainPage.waitForFunction(() => (
        document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select")?.value === "battery-tray"
      ));
      await mainPage.goBack({ waitUntil: "networkidle" });
      await mainPage.goBack({ waitUntil: "networkidle" });
      await mainPage.locator("#demo-view").scrollIntoViewIfNeeded();
      await mainPage.waitForFunction(() => document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select"));
      await mainPage.waitForLoadState("networkidle");
      assert.deepEqual(await mainPage.evaluate(() => {
        const view = document.getElementById("demo-view");
        return {
          selected: document.querySelector("[data-demo][aria-selected=true]").dataset.demo,
          viewer: view.contentWindow.location.pathname,
          picker: view.contentDocument.getElementById("fcad-model-select").value,
          open: document.getElementById("demo-open").getAttribute("href"),
        };
      }), {
        selected: "cable-organizer",
        viewer: "/demos/cable-organizer/viewer.html",
        picker: "cable-organizer",
        open: "demos/cable-organizer/viewer.html",
      }, `${vp.name}: Back to earlier homepage visit must keep its own model`);

      // 7) Clicking a #demo anchor link (View in 3D) keeps the chosen model across Back
      await mainPage.goto(`${origin}/`, { waitUntil: "networkidle" });
      const openLink = mainPage.locator("[data-open='d-spur-gears']").first();
      if (await openLink.isVisible()) {
        await openLink.click();
        await mainPage.waitForFunction(() => (
          document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select")?.value === "spur-gears"
        ));
        await mainPage.goto(`${origin}/convert/`, { waitUntil: "networkidle" });
        await mainPage.goBack({ waitUntil: "networkidle" });
        await mainPage.locator("#demo-view").scrollIntoViewIfNeeded();
        await mainPage.waitForFunction(() => document.getElementById("demo-view").contentDocument?.getElementById("fcad-model-select"));
        await mainPage.waitForLoadState("networkidle");
        assert.deepEqual(await mainPage.evaluate(() => {
          const view = document.getElementById("demo-view");
          return {
            selected: document.querySelector("[data-demo][aria-selected=true]").dataset.demo,
            viewer: view.contentWindow.location.pathname,
            picker: view.contentDocument.getElementById("fcad-model-select").value,
            open: document.getElementById("demo-open").getAttribute("href"),
          };
        }), {
          selected: "spur-gears",
          viewer: "/demos/spur-gears/viewer.html",
          picker: "spur-gears",
          open: "demos/spur-gears/viewer.html",
        }, `${vp.name}: Back after #demo anchor link must keep the chosen model`);
      }

      assert.deepEqual(errors, [], `${vp.name} full-screen picker errors: ${errors.join("; ")}`);
      await context.close();
      console.log(`PASS ${vp.name}: full-screen model picker, cross-section switch, blob switch, and return sync`);
    }
  };
  await verifyFullScreenModelPicker();

  await verifyFooterAndAgents();

  assert.deepEqual(notFound, [], `404 requests: ${notFound.join(", ")}`);
  console.log("ALL SHOWCASE CHECKS PASSED");
} finally {
  await browser.close();
  server.close();
}
