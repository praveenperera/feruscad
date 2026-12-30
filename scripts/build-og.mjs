// Writes the 1200×630 social previews in site/og/ and updates scripts/og-hashes.json.
// Pinned renderer: Playwright chromium_headless_shell-1255 (Chrome for Testing 159.0.8154.6).
//   node scripts/build-og.mjs [--allow-browser-mismatch] [card name ...]
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const { chromium } = createRequire(import.meta.url)("playwright-core");

const SITE = resolve(fileURLToPath(new URL("../site", import.meta.url)));
const OUT = join(SITE, "og");
const HASHES = resolve(fileURLToPath(new URL("./og-hashes.json", import.meta.url)));
const PINNED_PLAYWRIGHT_DIR = "chromium_headless_shell-1255";
const PINNED_BROWSER_VERSION = "159.0.8154.6";
const ORIGIN = "http://og.invalid";
const TYPES = { ".svg": "image/svg+xml", ".webp": "image/webp", ".woff2": "font/woff2" };

const SHORT_TITLE_LINE = 12;
const FULL = [0, 1];
const demo = (name) => ({ src: `/demos/${name}/render.webp`, span: FULL });
const GEARBOX = demo("planetary-gearbox");
const FLANGE = { src: "/tools/convert.webp", span: [0, .5] };
const FLANGE_MESH = { src: "/tools/convert.webp", span: [.5, 1] };
const ORGANIZER = { src: "/tools/organizer.webp", span: FULL };
const DRILL_GUIDE = { src: "/tools/drill-guide/render.webp", span: FULL };
const HOSE_ADAPTER = { src: "/tools/hose-adapter.webp", span: FULL };
const PROJECT_BOX = { src: "/tools/project-box.webp", span: FULL };

/* ---- drawings for the 2D routes */

const PLATE = `
  <rect x="35" y="38" width="260" height="156" rx="24"/>
  <circle cx="72" cy="75" r="13"/><circle cx="258" cy="75" r="13"/>
  <circle cx="72" cy="157" r="13"/><circle cx="258" cy="157" r="13"/>
  <circle cx="165" cy="116" r="34"/><circle cx="165" cy="116" r="56"/>`;
const DXF_OUTLINE = `<svg class="drawing" viewBox="10 0 310 220"><g class="outline">${PLATE}</g></svg>`;
const DXF_DRAWING = `<svg class="drawing" viewBox="10 0 310 220">
  <g class="thin"><path stroke-dasharray="22 7 5 7" d="M12 116H318M165 14V216"/>
    <path d="M35 28V2M295 28V2M35 11H295"/><path class="solid" d="m35 11 17-7v14zM295 11l-17-7v14z"/></g>
  <g class="outline">${PLATE}</g></svg>`;
const SVG_DRAWING = `<svg class="drawing" viewBox="10 0 310 220">
  <path class="fill" fill-rule="evenodd" d="M59 38H271a24 24 0 0 1 24 24V170a24 24 0 0 1-24 24H59a24 24 0 0 1-24-24V62a24 24 0 0 1 24-24ZM85 75a13 13 0 1 0-26 0 13 13 0 1 0 26 0ZM271 75a13 13 0 1 0-26 0 13 13 0 1 0 26 0ZM85 157a13 13 0 1 0-26 0 13 13 0 1 0 26 0ZM271 157a13 13 0 1 0-26 0 13 13 0 1 0 26 0ZM199 116a34 34 0 1 0-68 0 34 34 0 1 0 68 0Z"/>
  <g class="outline">${PLATE}</g>
  <g class="thin"><path d="M111 60H219"/></g>
  <g class="nodes"><circle cx="111" cy="60" r="7"/><circle cx="219" cy="60" r="7"/>
    <rect x="156" y="51" width="18" height="18"/><rect x="156" y="163" width="18" height="18"/>
    <rect x="100" y="107" width="18" height="18"/><rect x="212" y="107" width="18" height="18"/></g></svg>`;

/* ---- cards */

const route = (source, target, line, before, after = before, tones = ["steel", "orange"]) => ({ layout: "route", source, target, line, before, after, tones });

const CARDS = {
  home: {
    layout: "split", title: ["CAD that", "coding agents", "can write"],
    lines: ["Describe a part. Get an editable", "model with fit and print checks."],
    parts: [{ art: GEARBOX, box: [686, 76, 440, 478] }],
  },
  agents: {
    layout: "split", title: ["Parametric CAD", "for AI agents"], lines: [],
    code: ["<b>input</b> width: Length = <i>76mm</i>", "<b>input</b> angle: Angle = <i>60deg</i>"],
    parts: [{ art: demo("phone-stand"), box: [712, 66, 412, 498] }],
  },
  tools: {
    layout: "split", title: ["Free online", "3D printing", "tools"], lines: ["Enter your sizes and", "download a part to print"],
    parts: [
      { art: ORGANIZER, box: [612, 70, 270, 226] }, { art: HOSE_ADAPTER, box: [910, 70, 214, 226] },
      { art: DRILL_GUIDE, box: [612, 338, 270, 226], tone: "recolored" }, { art: PROJECT_BOX, box: [910, 338, 214, 226] },
    ],
  },
  "tool-organizer": {
    layout: "split", title: ["Custom", "drawer", "organizer"], lines: ["A fitted compartment", "for every object"],
    parts: [{ art: ORGANIZER, box: [568, 86, 560, 458] }],
  },
  "tool-drill-guide": {
    layout: "split", title: ["Cabinet pull", "drill guide"], lines: ["Matching holes for every pull"],
    parts: [{ art: DRILL_GUIDE, box: [636, 86, 490, 458], tone: "recolored" }],
  },
  "tool-hose-adapter": {
    layout: "split", title: ["Vacuum hose", "adapter"], lines: ["Enter two diameters,", "print the part"],
    parts: [{ art: HOSE_ADAPTER, box: [690, 70, 420, 490] }],
  },
  "tool-project-box": {
    layout: "split", title: ["Electronics", "project box"], lines: ["Fits your circuit board"],
    parts: [{ art: PROJECT_BOX, box: [640, 76, 480, 478] }],
  },
  convert: {
    layout: "split", title: ["CAD file", "converter"], lines: ["STEP · STL · 3MF · DXF", "Fusion · SOLIDWORKS"], cue: "Runs on your device",
    turn: true,
    parts: [{ art: FLANGE, box: [620, 70, 330, 260], tone: "steel" }, { art: FLANGE_MESH, box: [796, 306, 330, 260] }],
  },
  "convert-step-to-stl": route("STEP", "STL", "Get CAD parts ready to print", FLANGE, FLANGE_MESH),
  "convert-step-to-3mf": route("STEP", "3MF", "Keep names and colors", GEARBOX, GEARBOX, ["", ""]),
  "convert-stl-to-3mf": route("STL", "3MF", "Open at the right size", FLANGE_MESH),
  "convert-fusion-to-stl": route("F3D", "STL", "Fusion 360 designs", FLANGE, FLANGE_MESH),
  "convert-fusion-to-step": route("F3D", "STEP", "Fusion 360 designs", PROJECT_BOX),
  "convert-solidworks-to-stl": route("SLDPRT", "STL", "SOLIDWORKS parts", FLANGE, FLANGE_MESH),
  "convert-solidworks-to-step": route("SLDPRT", "STEP", "SOLIDWORKS parts", demo("wall-bracket"), demo("wall-bracket"), ["steel", "recolored"]),
  "convert-inventor-to-step": route("IPT", "STEP", "Autodesk Inventor parts", FLANGE),
  "convert-freecad-to-step": route("FCStd", "STEP", "FreeCAD documents", demo("cable-organizer")),
  "convert-parasolid-to-step": route("X_T", "STEP", "Parasolid files", demo("battery-tray")),
  "convert-iges-to-step": route("IGES", "STEP", "Older IGES files", HOSE_ADAPTER),
  "convert-dxf-to-svg": route("DXF", "SVG", "Drawings at real size", DXF_DRAWING, SVG_DRAWING),
  "convert-svg-to-dxf": route("SVG", "DXF", "Ready for laser, CNC or CAD", SVG_DRAWING, DXF_OUTLINE),
};

/* ---- page */

const CSS = `
@font-face { font-family: Archivo; src: url(/fonts/archivo-latin.woff2); font-weight: 100 900; font-stretch: 62% 125%; }
@font-face { font-family: Plex; src: url(/fonts/ibm-plex-mono-latin.woff2); }
* { box-sizing: border-box; margin: 0; }
body { position: relative; width: 1200px; height: 630px; overflow: hidden; color: #fff; background: #161920; font: 400 32px/1.35 Archivo; }
.light, .grid { position: absolute; inset: 0; }
.grid { background: repeating-linear-gradient(90deg, #ffffff0b 0 1px, transparent 1px 40px), repeating-linear-gradient(#ffffff0b 0 1px, transparent 1px 40px); background-position: 0 -5px; }
.brand { display: flex; align-items: center; gap: 14px; font-size: 40px; font-weight: 750; letter-spacing: -.045em; font-stretch: 112%; line-height: 1; }
.brand img { width: 56px; height: 56px; }
.part { position: absolute; display: grid; place-items: center; }
.part canvas { filter: drop-shadow(0 26px 22px #0009); }
.recolored canvas { filter: url(#orange) drop-shadow(0 26px 22px #0009); }
.turn { position: absolute; left: 968px; top: 176px; width: 96px; height: 124px; color: #FF7A2F; }
.steel canvas { filter: url(#steel) drop-shadow(0 26px 22px #0009); }
.text { position: absolute; left: 144px; top: 68px; bottom: 68px; display: flex; flex-direction: column; justify-content: space-between; }
h1 { font-size: 72px; font-weight: 720; letter-spacing: -.04em; word-spacing: .06em; line-height: 1.02; }
h1 span { color: #FF7A2F; }
h1.short { font-size: 84px; }
.text p { margin-top: 24px; color: #cbd2db; font-size: 32px; font-weight: 480; }
.cue { display: flex; align-items: center; gap: 12px; color: #fff; font-size: 30px; font-weight: 560; line-height: 1; }
.cue svg { width: 28px; height: 32px; color: #FF7A2F; }
pre { margin-top: 32px; padding: 20px 24px; border: 1px solid #4b5565; border-radius: 12px; background: #0f1217; font: 29px/1.6 Plex; color: #e6eaef; }
pre b { font-weight: 400; color: #FF9A60; } pre i { font-style: normal; color: #9fd0ff; }
.route .brand { position: absolute; top: 48px; left: 0; right: 0; justify-content: center; }
.pair { position: absolute; top: 368px; left: 0; right: 0; height: 88px; display: flex; justify-content: center; align-items: center; gap: 24px; font-size: 94px; font-weight: 800; letter-spacing: -.035em; line-height: 1; }
.pair.long { font-size: 74px; } .pair.medium { font-size: 86px; } .pair svg { width: 62px; height: 52px; color: #FF7A2F; }
.foot { position: absolute; top: 470px; left: 0; right: 0; display: flex; flex-direction: column; align-items: center; gap: 14px; font-size: 46px; font-weight: 560; line-height: 1.2; }
.foot .cue { color: #cbd2db; font-size: 28px; }
.drawing { width: 100%; height: 100%; fill: none; stroke: var(--line); stroke-linejoin: round; }
.drawing .thin { stroke-width: 3; opacity: .8; } .drawing .outline { stroke-width: 6.5; } .drawing .solid { fill: var(--line); stroke: none; }
.drawing .fill { fill: var(--line); stroke: none; opacity: .22; } .drawing .nodes { fill: #1C1F26; stroke-width: 4; }
.steel { --line: #dfe5ec; } .orange { --line: #FF7A2F; }`;

const TONES = `<svg width="0" height="0" style="position:absolute"><filter id="steel" color-interpolation-filters="sRGB">
  <feColorMatrix values=".5 .4 .1 0 0 .5 .4 .1 0 0 .5 .4 .1 0 0 0 0 0 1 0"/>
  <feComponentTransfer><feFuncR type="table" tableValues=".12 .36 .8 1"/><feFuncG type="table" tableValues=".14 .42 .84 1"/><feFuncB type="table" tableValues=".18 .49 .89 1"/></feComponentTransfer>
</filter><filter id="orange" color-interpolation-filters="sRGB">
  <feColorMatrix values=".4 .4 .2 0 0 .4 .4 .2 0 0 .4 .4 .2 0 0 0 0 0 1 0"/>
  <feComponentTransfer><feFuncR type="table" tableValues=".2 .5 .88 1 1"/><feFuncG type="table" tableValues=".08 .19 .35 .47 .5"/><feFuncB type="table" tableValues=".04 .08 .14 .2 .22"/></feComponentTransfer>
</filter></svg>`;
const BRAND = `<div class="brand"><img src="/icon.svg" alt="">FerusCAD</div>`;
const LOCK = `<svg viewBox="0 0 16 18" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="2" y="8" width="12" height="9" rx="2"/><path d="M4 8V5a4 4 0 0 1 8 0v3"/></svg>`;
const ARROW = `<svg viewBox="0 0 72 60" fill="none" stroke="currentColor" stroke-width="13"><path d="M0 30H62M37 5l25 25-25 25"/></svg>`;

const TURN = `<svg class="turn" viewBox="0 0 96 124" fill="none" stroke="currentColor" stroke-width="13"><path d="M0 14H58V110M30 82l28 28 28-28"/></svg>`;

const cueHtml = (text) => `<div class="cue">${LOCK}${text}</div>`;
const partHtml = ({ art, box: [x, y, width, height], tone = "" }) => {
  const style = `style="left:${x}px;top:${y}px;width:${width}px;height:${height}px"`;
  return typeof art === "string"
    ? `<div class="part ${tone}" ${style}>${art}</div>`
    : `<div class="part ${tone}" ${style}><canvas data-src="${art.src}" data-from="${art.span[0]}" data-to="${art.span[1]}"></canvas></div>`;
};

const LAYOUTS = {
  split: ({ title, lines, code, cue, turn, parts }) => `${parts.map(partHtml).join("")}${turn ? TURN : ""}
    <div class="text">${BRAND}<div><h1 class="${title.every((words) => words.length <= SHORT_TITLE_LINE) ? "short" : ""}">${title.join("<br>")}<span>.</span></h1>
    ${lines.length ? `<p>${lines.join("<br>")}</p>` : ""}${code ? `<pre>${code.join("\n")}</pre>` : ""}</div>${cue ? cueHtml(cue) : "<div></div>"}</div>`,
  route: ({ source, target, line, before, after, tones }) => `${BRAND}
    ${partHtml({ art: before, box: [287, 126, 280, 232], tone: tones[0] })}${partHtml({ art: after, box: [633, 126, 280, 232], tone: tones[1] })}
    <div class="pair ${source.length > 5 ? "long" : source.length > 4 ? "medium" : ""}"><span>${source}</span>${ARROW}<span>${target}</span></div>
    <div class="foot">${line}${cueHtml("Runs in your browser")}</div>`,
};

const cardHtml = (card) => `<!doctype html><meta charset="utf-8"><style>${CSS}</style>
  <body class="${card.layout}">${TONES}<canvas class="light" width="1200" height="630" data-x="${card.layout === "split" ? 890 : 600}"></canvas><div class="grid"></div>${LAYOUTS[card.layout](card)}`;

async function paint() {
  const SOLID_ALPHA = 200;
  const light = document.querySelector(".light");
  const studio = light.getContext("2d");
  const undithered = studio.createImageData(light.width, light.height);
  const [bright, dark, reach] = [[58, 67, 81], [22, 25, 32], 720];
  for (let y = 0; y < light.height; y++) for (let x = 0; x < light.width; x++) {
    const falloff = Math.max(0, 1 - Math.hypot(x - light.dataset.x, y - 280) / reach) ** 1.7;
    undithered.data.set([...dark.map((shade, index) => Math.round(shade + (bright[index] - shade) * falloff)), 255], (y * light.width + x) * 4);
  }
  studio.putImageData(undithered, 0, 0);
  for (const canvas of document.querySelectorAll(".part canvas")) {
    const image = new Image();
    image.src = canvas.dataset.src;
    await image.decode();
    const from = Math.round(image.width * canvas.dataset.from);
    const width = Math.round(image.width * canvas.dataset.to) - from;
    const probe = new OffscreenCanvas(width, image.height).getContext("2d");
    probe.drawImage(image, -from, 0);
    const { data } = probe.getImageData(0, 0, width, image.height);
    let [left, top, right, bottom] = [width, image.height, 0, 0];
    for (let y = 0; y < image.height; y++) for (let x = 0; x < width; x++) {
      if (data[(y * width + x) * 4 + 3] < SOLID_ALPHA) continue;
      left = Math.min(left, x); right = Math.max(right, x + 1);
      top = Math.min(top, y); bottom = Math.max(bottom, y + 1);
    }
    const { clientWidth, clientHeight } = canvas.parentElement;
    const scale = Math.min(clientWidth / (right - left), clientHeight / (bottom - top));
    canvas.width = Math.round((right - left) * scale);
    canvas.height = Math.round((bottom - top) * scale);
    const context = canvas.getContext("2d");
    context.imageSmoothingQuality = "high";
    context.drawImage(image, from + left, top, right - left, bottom - top, 0, 0, canvas.width, canvas.height);
  }
  await Promise.all([...document.images].map((image) => image.decode()));
  await document.fonts.ready;
}

function findChromium() {
  if (process.env.CHROMIUM) return process.env.CHROMIUM;
  const caches = [process.env.PLAYWRIGHT_BROWSERS_PATH, join(homedir(), ".cache", "ms-playwright")]
    .filter((dir) => dir && dir !== "0" && existsSync(dir));
  for (const cache of caches) {
    const pinned = join(cache, PINNED_PLAYWRIGHT_DIR, "chrome-headless-shell-linux64/chrome-headless-shell");
    if (existsSync(pinned)) return pinned;
  }
  if (existsSync(chromium.executablePath())) return chromium.executablePath();
  for (const cache of caches) {
    const found = readdirSync(cache).filter((name) => name.startsWith("chromium")).sort().reverse()
      .flatMap((name) => ["chrome-headless-shell-linux64/chrome-headless-shell", "chrome-linux64/chrome"].map((path) => join(cache, name, path)))
      .find(existsSync);
    if (found) return found;
  }
}

const rawArgs = process.argv.slice(2);
const allowMismatch = rawArgs.includes("--allow-browser-mismatch");
const selected = rawArgs.filter((arg) => arg !== "--allow-browser-mismatch");
const names = selected.length > 0 ? selected : Object.keys(CARDS);
for (const name of names) if (!Object.hasOwn(CARDS, name)) throw new Error(`no card named ${name}, use one of ${Object.keys(CARDS).join(", ")}`);

mkdirSync(OUT, { recursive: true });
const browser = await chromium.launch({ executablePath: findChromium(), args: ["--disable-gpu"] });
try {
  const version = browser.version();
  if (!allowMismatch && version !== PINNED_BROWSER_VERSION) {
    throw new Error(`expected Chromium ${PINNED_BROWSER_VERSION} (${PINNED_PLAYWRIGHT_DIR}), got ${version}; pass --allow-browser-mismatch to override`);
  }
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
  await page.route("**/*", (request) => {
    const { pathname } = new URL(request.request().url());
    const card = CARDS[pathname.slice("/card/".length)];
    if (pathname.startsWith("/card/")) return request.fulfill({ contentType: "text/html", body: cardHtml(card) });
    return request.fulfill({ contentType: TYPES[extname(pathname)], body: readFileSync(join(SITE, pathname)) });
  });
  const hashes = existsSync(HASHES) ? JSON.parse(readFileSync(HASHES, "utf8")) : { browser: version, files: {} };
  if (selected.length > 0 && hashes.browser && hashes.browser !== version) {
    throw new Error(`cannot partially regenerate cards with Chromium ${version} while ${HASHES} records ${hashes.browser}; omit card names to regenerate all cards`);
  }
  hashes.browser = version;
  for (const name of names) {
    await page.goto(`${ORIGIN}/card/${name}`);
    await page.evaluate(paint);
    const png = await page.screenshot();
    writeFileSync(join(OUT, `${name}.png`), png);
    hashes.files[`${name}.png`] = createHash("sha256").update(png).digest("hex");
    console.log(`${name}.png ${(png.length / 1024).toFixed(0)} KB`);
  }
  const ordered = Object.fromEntries(Object.keys(CARDS).sort().map((name) => [`${name}.png`, hashes.files[`${name}.png`]]));
  writeFileSync(HASHES, `${JSON.stringify({ browser: hashes.browser, files: ordered }, null, 2)}\n`);
} finally {
  await browser.close();
}
