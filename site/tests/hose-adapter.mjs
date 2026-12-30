// Verify the vacuum hose adapter: sizes, generated .fcad, and the page in a browser
import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { homedir, tmpdir } from "node:os";
import { extname, join, normalize, resolve } from "node:path";
import { promisify } from "node:util";
import { gunzipSync } from "node:zlib";

import { loadModelWasm } from "../demos/model-worker.js";
import { assertAgentPrompt, assertStarter } from "./agent-prompt.mjs";
import { readChecks } from "../tools/hose-adapter/checks.js";
import { PRESETS, TAPERS, fieldText, mm, parseConfig, presetSizes, units } from "../tools/hose-adapter/config.js";
import { fcadSource } from "../tools/hose-adapter/fcad.js";
import { shapeOf } from "../tools/hose-adapter/shape.js";

const SITE_DIR = resolve("site");
const PATH = "/tools/hose-adapter/";
const ENGINE = join(SITE_DIR, "demos", "feruscad_model.wasm.gz");
const SCREENSHOT_DIR = process.env.SCREENSHOT_DIR ? resolve(process.env.SCREENSHOT_DIR) : "";
if (SCREENSHOT_DIR) mkdirSync(SCREENSHOT_DIR, { recursive: true });

const passed = (name) => console.log(`ok ${name}`);

async function runAll(jobs, atOnce, run) {
  const waiting = [...jobs];
  await Promise.all(Array.from({ length: atOnce }, async () => {
    for (let own = waiting.shift(); own !== undefined; own = waiting.shift()) await run(own);
  }));
}

/* ---- sizes */

const end = (fit, measured, own = {}) => ({ fit, taper: 0, measured: String(measured), clearanceId: "sliding", clearance: "0.25", collar: "25", ...own });
const rawOf = ({ a, b, ...own }) => ({ unit: "mm", wall: "2.4", transitionMode: "auto", transition: "", mode: "adapter", hasStops: false, bed: "256", ...own, a, b });
const transition = (length) => ({ transitionMode: "custom", transition: String(length) });
const presetRaw = ({ a, b }) => rawOf({ a: end(a.fit, a.measured), b: end(b.fit, b.measured) });

function shapeFrom(raw) {
  const parsed = parseConfig(raw);
  assert.ok(parsed.ok, JSON.stringify(parsed.problems));
  return shapeOf(parsed.config);
}

{
  const sizes = Object.fromEntries(PRESETS.map((preset) => {
    const { a, b, isSteep, problems } = shapeFrom(presetRaw(preset));
    assert.deepEqual([isSteep, problems], [false, []], preset.id);
    return [preset.id, [a.innerDiameter, a.outerDiameter, b.innerDiameter, b.outerDiameter].map(mm)];
  }));
  assert.deepEqual(sizes, {
    "shop-vac": ["63.75", "68.55", "26.75", "31.55"],
    festool: ["36.25", "41.05", "21.95", "26.75"],
    "small-vac": ["47.85", "52.65", "26.75", "31.55"],
    "dust-port": ["100.25", "105.05", "58.45", "63.25"],
  });
  assert.equal(shapeFrom(presetRaw(PRESETS[0])).isTurned, false);
  assert.equal(shapeFrom(rawOf({ a: end("over", 30), b: end("over", 90) })).isTurned, true, "the wider end stands on the bed");
}
passed("adapter diameters of the presets");

/** The narrowest place between the outside and the inside of the wall on the slope */
function slopeWall({ outside, inside, a, b, wall }) {
  const [p, q] = [a, b].map(({ root }, at) => outside.filter(([radius]) => radius === root).at(at === 0 ? -1 : 0));
  const onInside = inside.find(([radius, z], at) => radius === a.root - wall && inside[at + 1]?.[0] === b.root - wall && z > 0);
  const [dr, dz] = [q[0] - p[0], q[1] - p[1]];
  return Math.abs(dz * (onInside[0] - p[0]) - dr * (onInside[1] - p[1])) / Math.hypot(dr, dz);
}
{
  const steep = shapeFrom(rawOf({ a: end("over", 63.5), b: end("inside", 31.8), ...transition(14) }));
  assert.ok(steep.isSteep && steep.slope > 55 && steep.slope < 56, `${steep.slope}`);
  const atLimit = shapeFrom(rawOf({ a: end("over", 63.5), b: end("inside", 31.8), ...transition(mm(steep.gentlest)) }));
  assert.ok(!atLimit.isSteep && atLimit.slope > 43, "the length on offer is just long enough");
  for (const length of [14, 30, 90]) {
    const shape = shapeFrom(rawOf({ a: end("over", 63.5), b: end("inside", 31.8), ...transition(length) }));
    assert.ok(Math.abs(slopeWall(shape) - 240) < 1e-6, `the wall on a slope of ${length} mm is ${slopeWall(shape)}`);
  }
  const taper = shapeFrom(rawOf({ a: end("over", 63.5, { taper: 1 }), b: end("inside", 31.8, { taper: 2 }) }));
  assert.ok(taper.a.root < taper.a.mouth && taper.b.root > taper.b.mouth, "both collars get tighter toward the slope");
  const ridge = (a, b) => {
    const shape = shapeFrom(rawOf({ a, b, hasStops: true }));
    return [shape.a.hasRidge, shape.b.hasRidge];
  };
  assert.deepEqual(ridge(end("over", 63.5), end("inside", 31.8)), [false, false], "the slope stops both");
  assert.deepEqual(ridge(end("over", 40), end("over", 90)), [true, false]);
  assert.deepEqual(ridge(end("inside", 90), end("inside", 40)), [true, false]);
  assert.deepEqual(ridge(end("over", 40), end("over", 40)), [true, true]);
  assert.deepEqual(ridge(end("over", 40, { taper: 1 }), end("over", 40)), [false, true]);
  assert.deepEqual(ridge(end("inside", 40), end("inside", 40, { taper: 1 })), [true, false]);
}
passed("slope, wall, taper and stop ridges");

{
  const kinds = (raw) => shapeFrom(raw).problems.map((own) => own.kind);
  const long = { collar: "60" };
  const tall = rawOf({ a: end("over", 40, long), b: end("over", 40, long), ...transition(120) });
  assert.deepEqual(kinds(tall), []);
  assert.deepEqual(kinds({ ...tall, bed: "180" }), ["tall"]);
  assert.deepEqual(kinds({ ...tall, hasStops: true }), [], "240 mm and two ridges still fit");
  assert.deepEqual(kinds(rawOf({ a: end("inside", 15), b: end("inside", 15), wall: "5" })), ["bore"]);

  const bad = parseConfig(rawOf({ a: end("over", ""), b: end("inside", "12", { clearanceId: "custom", clearance: "2" }), wall: "0,8" }));
  assert.equal(bad.ok, false);
  assert.deepEqual(bad.problems.map((own) => own.field), ["a-measured", "b-measured", "b-clearance", "wall"]);
  assert.equal(bad.problems[0].message, "End A diameter needs a number in millimeters.");
  assert.equal(bad.problems[1].message, "End B diameter is 12 mm. Use 15 to 150 mm.");
  const inches = parseConfig({ ...rawOf({ a: end("over", "2.5", { collar: "1" }), b: end("inside", "1.252", { collar: "1" }), wall: "0.0945" }), unit: "in" });
  assert.deepEqual([inches.config.a.measured, inches.config.b.measured, inches.config.wall, inches.config.a.collar], [6350, 3180, 240, 2540]);
  for (let length = 0; length <= 15000; length += 1) assert.equal(units(Number(fieldText(length, "in")) * 25.4), length, "inches keep every length");
}
passed("limits, bed and units");

/* ---- the generated program */

const programs = PRESETS.map((preset) => [preset.id, presetRaw(preset)]);
for (const a of ["over", "inside"]) {
  for (const b of ["over", "inside"]) {
    for (const [from, to] of [[63.5, 31.8], [31.8, 63.5], [40, 40]]) {
      for (const [taper, hasStops] of [[0, false], [1.5, true]]) {
        programs.push([`${a}-${from}-${b}-${to}-${taper}${hasStops ? "-stops" : ""}`, rawOf({ a: end(a, from, { taper }), b: end(b, to, { taper }), hasStops })]);
      }
    }
  }
}
programs.push(
  ["two-stops", rawOf({ a: end("over", 40), b: end("over", 40), hasStops: true })],
  ["one-stop", rawOf({ a: end("inside", 40), b: end("inside", 40, { taper: 1 }), hasStops: true })],
  ["taper-a", rawOf({ a: end("over", 57, { taper: 1 }), b: end("inside", 38) })],
  ["taper-shift", rawOf({ a: end("inside", 63, { taper: 2 }), b: end("over", 38, { taper: 1 }) })],
  ["taper-b", rawOf({ a: end("over", 57), b: end("inside", 38, { taper: 5 }) })],
  ["both-tapered", rawOf({ a: end("over", 57, { taper: 1 }), b: end("inside", 38, { taper: 2.5 }) })],
  ["steep", rawOf({ a: end("over", 63.5), b: end("inside", 31.8), ...transition(12) })],
  ["steep-turned", rawOf({ a: end("over", 15), b: end("inside", 150), ...transition(10) })],
  ["tall", rawOf({ a: end("over", 15, { collar: "60" }), b: end("inside", 15, { collar: "60" }), wall: "1.2", ...transition(120) })],
  ["largest", rawOf({ a: end("over", 150, { collar: "60" }), b: end("inside", 20), wall: "5" })],
  ["thinnest", rawOf({ a: end("inside", 15), b: end("inside", 15), wall: "1.2" })],
  ["inches", { ...rawOf({ a: end("over", "2.25", { clearance: "0.012", clearanceId: "custom", collar: "1" }), b: end("inside", "1.5", { collar: "1.25" }), wall: "0.1" }), unit: "in" }],
);

const engine = existsSync(ENGINE) ? await loadModelWasm(gunzipSync(readFileSync(ENGINE))) : null;

function modelOf(threemf) {
  const folder = mkdtempSync(join(tmpdir(), "hose-adapter-"));
  try {
    const file = join(folder, "model.3mf");
    writeFileSync(file, threemf);
    execFileSync("unzip", ["-tq", file]);
    return execFileSync("unzip", ["-p", file, "3D/3dmodel.model"], { encoding: "utf8", maxBuffer: 1 << 28 });
  } finally {
    rmSync(folder, { recursive: true });
  }
}

function assertTapers(step, ends) {
  const angles = Array.from(step.matchAll(/CONICAL_SURFACE\([^)]*,([\d.]+)\)/g), (match) => Number(match[1]) * 180 / Math.PI);
  for (const { taper } of ends) {
    if (!taper) continue;
    const at = angles.findIndex((angle) => Math.abs(angle - taper) < 1e-7);
    assert.ok(at >= 0, `Missing ${taper}° cone in STEP. Found ${angles.join(", ")}`);
    angles.splice(at, 1);
  }
}

function assertCleanBuild(raw, label) {
  const shape = shapeFrom(raw);
  assert.deepEqual(shape.problems, [], label);
  const source = fcadSource(shape);
  const side = Number(mm(shape.bed));
  const preview = engine.preview({ name: "hose-adapter", include_step: true, bed_mm: [side, side, side] }, source);
  assert.ok(preview.ok, `${label}: ${preview.summary.errors}\n${source}`);
  const { ok, summary, threemfBytes, stepBytes } = engine.finish(preview.build);
  assert.ok(ok, `${label}: ${summary.check_text}`);
  assert.deepEqual(summary.warnings, [], `${label}: warnings`);
  assert.doesNotMatch(summary.check_text, /^(?:warns|warning)/m, label);
  const [part] = summary.parts;
  const sides = part.bounds_mm.map((side) => side * 100);
  [shape.width, shape.width, shape.height].forEach((side, at) => assert.ok(Math.abs(sides[at] - side) < 3, `${label}: built ${sides[at]}, not ${side}`));
  assert.ok(Math.abs(part.volume_mm3 / (shape.volume / 1e6) - 1) < 0.003, `${label}: the drawing and the model have the same volume`);
  assert.ok(threemfBytes.length > 1000, label);
  const stepText = new TextDecoder().decode(stepBytes);
  assert.match(stepText, /^ISO-10303-21;/, `${label}: STEP header`);
  assert.match(stepText, /MANIFOLD_SOLID_BREP\(/, `${label}: solid BREP in STEP`);
  assert.match(stepText, !shape.a.taper && !shape.b.taper ? /CYLINDRICAL_SURFACE\(/ : /CONICAL_SURFACE\(/, `${label}: exact STEP surfaces`);
  assert.doesNotMatch(stepText, /B_SPLINE|TRIANGULATED|FACETED/, `${label}: exact analytical STEP surfaces only`);
  assertTapers(stepText, [shape.a, shape.b]);
  const checks = readChecks(summary, shape, "mm");
  assert.deepEqual([checks.problems.length, checks.warnings.length], [0, shape.isSteep ? 1 : 0], label);
  assert.equal(checks.parts[0].size.includes(`ID ${mm(shape.a.innerDiameter)} mm`), true, label);
}
const ringPrograms = [
  ["fit-rings", { ...presetRaw(PRESETS[0]), mode: "rings" }],
  ["mixed-rings", rawOf({ mode: "rings", a: end("over", 57, { taper: 1 }), b: end("inside", 38, { taper: 2.5 }), bed: "180" })],
  ["large-rings", rawOf({ mode: "rings", a: end("inside", 150, { taper: 5 }), b: end("over", 150), bed: "180" })],
  ["thin-rings", rawOf({ mode: "rings", a: end("inside", 15), b: end("over", 15), wall: "1.2" })],
  ["limit-rings", rawOf({ mode: "rings", a: end("inside", 40, { clearanceId: "custom", clearance: "0" }), b: end("over", 45, { clearanceId: "custom", clearance: "1.5" }) })],
];

function assertRingBuild(raw, label) {
  const shape = shapeFrom(raw);
  const source = fcadSource(shape);
  const side = Number(raw.bed);
  const start = performance.now();
  const preview = engine.preview({ name: "hose-adapter", include_step: true, bed_mm: [side, side, side] }, source);
  assert.ok(preview.ok, `${label}: ${preview.summary.errors}`);
  const result = engine.finish(preview.build);
  const elapsed = Math.round(performance.now() - start);
  const { summary, stepBytes, threemfBytes } = result;
  assert.ok(result.ok, `${label}: ${summary.errors}`);
  assert.deepEqual(summary.warnings, []);
  assert.deepEqual(shape.rings.map((ring) => ring.bands), label === "limit-rings" ? [2, 3, 4, 5] : [1, 2, 3, 4, 5, 6]);
  assert.deepEqual(summary.parts.map((part) => part.name), shape.rings.map((ring) => ring.name));
  summary.parts.forEach((part, i) => {
    const ring = shape.rings[i];
    assert.equal(part.bounds_mm[2], 12);
    assert.ok(Math.abs(part.bounds_mm[0] * 100 - ring.width) < 3, part.name);
    assert.ok(Math.abs(part.volume_mm3 / (ring.volume / 1e6) - 1) < 0.003, part.name);
  });
  const step = new TextDecoder().decode(stepBytes);
  assert.match(step, /^ISO-10303-21;/);
  assert.equal(step.match(/MANIFOLD_SOLID_BREP\(/g)?.length, shape.rings.length);
  assert.match(step, /CONICAL_SURFACE\(/);
  assert.doesNotMatch(step, /B_SPLINE|TRIANGULATED|FACETED/);
  assertTapers(step, shape.rings.map(({ key }) => shape[key]));
  const view = JSON.parse(preview.viewerHtml.match(/var DATA = (.*);/)[1]);
  assert.deepEqual(view.bed, [side, side]);
  assert.deepEqual(view.parts.map(({ name }) => name), summary.parts.map(({ name }) => name));
  assert.deepEqual(view.parts.map(({ assembledMat }) => assembledMat[10]), shape.rings.map(({ mouthDown }) => mouthDown ? 1 : -1));
  const xml = modelOf(threemfBytes);
  assert.equal(xml.match(/<item /g)?.length, shape.rings.length);
  const objects = [...xml.matchAll(/<object [^>]*name="([^"]+)"[^>]*>([\s\S]*?)<\/object>/g)];
  assert.deepEqual(objects.map((match) => match[1]), shape.rings.map((ring) => ring.name));
  objects.forEach(([, name, mesh], at) => {
    const ring = shape.rings[at];
    const vertices = [...mesh.matchAll(/<vertex x="([^"]+)" y="([^"]+)" z="([^"]+)"/g)];
    const fitLine = shape[ring.key].fit === "over" ? ring.inside : ring.outside;
    for (const [radius, z] of fitLine) {
      const height = (ring.mouthDown ? z : shape.height - z) / 100;
      assert.ok(vertices.some(([, x, y, level]) => Math.abs(level - height) < 1e-4 && Math.abs(Math.hypot(x, y) - radius / 100) < 1e-4),
        `${name}: missing fit surface at ${height} mm in 3MF`);
    }
  });
  const checks = readChecks(summary, shape, "mm");
  assert.deepEqual([checks.problems, checks.warnings], [[], []]);
  assert.match(checks.facts[0], new RegExp(`plate.*${side} mm bed`));
  if (label === "mixed-rings") {
    assert.deepEqual(shape.rings.map((ring) => mm(ring.diameter)), ["57.15", "57.25", "57.35", "37.85", "37.75", "37.65"]);
    assert.deepEqual(shape.rings.map((ring) => mm(ring.clearance)), ["0.15", "0.25", "0.35", "0.15", "0.25", "0.35"]);
  }
  passed(`${label} · ${elapsed} ms`);
}
if (engine) {
  for (const [label, raw] of ringPrograms) assertRingBuild(raw, label);
  for (const [label, raw] of programs) assertCleanBuild(raw, label);
  passed(`${programs.length} adapters built as drawn, without warnings`);
}

/** Jobs that take a while and do not depend on each other. They all run at the end */
const slowChecks = [];
const check = (name, run) => slowChecks.push({ name, run });

if (process.env.FERUSCAD_BIN) check(`command line: format, tests and range ends of ${programs.length + ringPrograms.length} programs, and STEP files`, async () => {
  const folder = mkdtempSync(join(tmpdir(), "hose-adapter-"));
  const feruscad = async (...args) => (await promisify(execFile)(process.env.FERUSCAD_BIN, args, { cwd: folder, maxBuffer: 1 << 26 })).stdout;
  try {
    await runAll([...programs, ...ringPrograms], CHECKS_AT_ONCE, async ([label, raw]) => {
      const file = join(folder, `${label}.fcad`);
      writeFileSync(file, fcadSource(shapeFrom(raw)));
      await Promise.all([
        feruscad("fmt", "--check", file),
        feruscad("test", file),
        feruscad("check", "--ends", file).then((answer) => assert.doesNotMatch(answer, /^warns|with \d+ warning/m, label)),
      ]);
    });
    for (const label of ["shop-vac", "two-stops", "one-stop"]) {
      const step = join(folder, `${label}.step`);
      await feruscad("export", join(folder, `${label}.fcad`), "--step", step);
      const text = readFileSync(step, "utf8");
      assert.match(text, /MANIFOLD_SOLID_BREP/, label);
      assert.match(text, /CONICAL_SURFACE/, label);
      assert.doesNotMatch(text, /B_SPLINE|TRIANGULATED|FACETED/, `${label}: exact surfaces only`);
      assert.ok((text.match(/ADVANCED_FACE\(/g) ?? []).length <= 24, `${label}: one face for each ring of the wall`);
    }
  } finally {
    rmSync(folder, { recursive: true });
  }
});

/* ---- the page */

const { chromium } = createRequire(import.meta.url)("playwright-core");

function findChromium() {
  if (process.env.CHROMIUM) return process.env.CHROMIUM;
  if (existsSync(chromium.executablePath())) return chromium.executablePath();
  const cache = join(homedir(), ".cache", "ms-playwright");
  const builds = existsSync(cache) ? readdirSync(cache).filter((name) => name.startsWith("chromium")).sort().reverse() : [];
  return builds
    .flatMap((name) => ["chrome-headless-shell-linux64/chrome-headless-shell", "chrome-linux/chrome", "chrome-linux64/chrome"]
      .map((path) => join(cache, name, path)))
    .find(existsSync);
}

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".woff2": "font/woff2",
  ".gz": "application/gzip",
};
const server = createServer((request, response) => {
  const path = normalize(decodeURIComponent(new URL(request.url, "http://localhost").pathname));
  const file = join(SITE_DIR, path.endsWith("/") ? `${path}index.html` : path);
  if (!file.startsWith(SITE_DIR) || !existsSync(file) || !statSync(file).isFile()) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { "Content-Type": MIME[extname(file)] ?? "application/octet-stream" });
  response.end(readFileSync(file));
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const ORIGIN = `http://127.0.0.1:${server.address().port}`;

const browser = await chromium.launch({
  executablePath: findChromium(),
  args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"],
});

const WAIT_MS = 20_000;
const CHECKS_AT_ONCE = Number(process.env.LANES ?? 6);

const VIEWPORTS = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "laptop", width: 1024, height: 768 },
  { name: "phone", width: 390, height: 664, isPhone: true },
  { name: "small-phone", width: 375, height: 667, isPhone: true },
];
const [DESKTOP, , PHONE, SMALL_PHONE] = VIEWPORTS;

async function openPage({ width, height, isPhone = false }, { colorScheme = "light", before } = {}) {
  const context = await browser.newContext({
    viewport: { width, height }, colorScheme, hasTouch: isPhone, isMobile: isPhone, acceptDownloads: true,
  });
  context.setDefaultTimeout(WAIT_MS);
  const page = await context.newPage();
  const errors = [];
  page.on("console", (message) => {
    if (["error", "warning"].includes(message.type()) && !/GL Driver Message|GPU stall/.test(message.text())) errors.push(message.text());
  });
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("response", (response) => {
    if (response.status() >= 400) errors.push(`${response.status()} ${response.url()}`);
  });
  await before?.(page);
  await page.goto(ORIGIN + PATH);
  return { page, errors, close: () => context.close() };
}

const settled = (page, state = "ready") =>
  page.waitForSelector(`#results[data-build="${state}"]`, { state: "attached", timeout: WAIT_MS });
const textOf = (page, id) => page.locator(`#${id}`).textContent();
const diagramTexts = (page) => page.locator("#diagram text").allTextContents();
const choose = (page, name, value) => page.check(`input[name="${name}"][value="${value}"]`, { force: true });

const modelShown = (page) =>
  page.waitForFunction(() => {
    const frame = document.getElementById("model-view");
    return frame.contentWindow.fcadViewer && frame.contentDocument.getElementById("axesSvg")?.childElementCount > 0;
  });

async function cameraOf(page) {
  await modelShown(page);
  return page.evaluate(() => JSON.parse(document.getElementById("model-view").contentWindow.fcadViewer.view()).camera);
}

/** How many different colors the middle of the 3D view has. A blank one has a single color */
async function colorsInModel(page) {
  const shot = (await page.locator("#model-view").screenshot()).toString("base64");
  return page.evaluate(async (data) => {
    const image = new Image();
    image.src = `data:image/png;base64,${data}`;
    await image.decode();
    const canvas = Object.assign(document.createElement("canvas"), { width: image.width, height: image.height });
    const context = canvas.getContext("2d");
    context.drawImage(image, 0, 0);
    const { data: bytes } = context.getImageData(0, Math.round(image.height * 0.25), image.width, Math.round(image.height * 0.5));
    const colors = new Set();
    for (let i = 0; i < bytes.length; i += 4) colors.add((bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2]);
    return colors.size;
  }, shot);
}

/** Labels of the diagram stay inside of it, clear of each other, and clear of the part */
async function assertDiagram(page, label) {
  const { frame, labels, solids } = await page.evaluate(() => {
    const boxOf = (node) => {
      const { left, right, top, bottom } = node.getBoundingClientRect();
      return { left, right, top, bottom, text: node.textContent };
    };
    const svg = document.querySelector("#diagram svg");
    return { frame: boxOf(svg), labels: [...svg.querySelectorAll("text")].map(boxOf), solids: [...svg.querySelectorAll(".wall, .hose-fill")].map(boxOf) };
  });
  assert.ok(labels.length >= 11, `${label}: ${labels.length} labels`);
  const meets = (a, b) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
  for (const [at, own] of labels.entries()) {
    assert.ok(own.left >= frame.left - 0.5 && own.right <= frame.right + 0.5 && own.top >= frame.top - 0.5 && own.bottom <= frame.bottom + 0.5, `${label}: "${own.text}" is cut off`);
    for (const other of [...labels.slice(at + 1), ...solids]) assert.ok(!meets(own, other), `${label}: "${own.text}" meets "${other.text || "the drawing"}"`);
  }
  for (const own of solids) assert.ok(own.left >= frame.left && own.right <= frame.right && own.top >= frame.top && own.bottom <= frame.bottom, `${label}: the drawing is cut off`);
}

async function download(page, id) {
  const [file] = await Promise.all([page.waitForEvent("download"), page.click(`#${id}`)]);
  return { name: file.suggestedFilename(), bytes: readFileSync(await file.path()) };
}

async function assertDownloads(page, isEnabled, label) {
  for (const id of ["get-3mf", "get-step", "get-fcad"]) {
    assert.equal(await page.locator(`#${id}`).getAttribute("aria-disabled"), isEnabled ? null : "true", `${label}: ${id}`);
    assert.equal(Boolean(await page.locator(`#${id}`).getAttribute("href")), isEnabled, `${label}: ${id} link`);
  }
}

/** The files on offer are the ones of the sizes and the code on screen */
async function assertFilesMatch(page, name) {
  await settled(page);
  await assertDownloads(page, true, name);
  const shown = await textOf(page, "code");
  const fcad = await download(page, "get-fcad");
  assert.equal(fcad.name, `${name}.fcad`);
  assert.equal(fcad.bytes.toString("utf8"), shown, `${name}: the file is the code on screen`);
  const threemf = await download(page, "get-3mf");
  assert.equal(threemf.name, `${name}.3mf`);
  assert.equal(threemf.bytes.subarray(0, 2).toString(), "PK");
  const step = await download(page, "get-step");
  assert.equal(step.name, `${name}.step`);
  const stepText = step.bytes.toString("utf8");
  assert.match(stepText, /^ISO-10303-21;/, `${name}: valid STEP header`);
  assert.match(stepText, /MANIFOLD_SOLID_BREP\(/, `${name}: solid BREP in STEP`);
  assert.match(stepText, /(?:CYLINDRICAL_SURFACE|CONICAL_SURFACE)\(/, `${name}: exact analytical surfaces in STEP`);
  assert.doesNotMatch(stepText, /B_SPLINE|TRIANGULATED|FACETED/, `${name}: no approximated STEP surfaces`);
  const side = Number(await page.locator('input[name="bed"]:checked').inputValue());
  const again = engine.finish(engine.preview({ name: "hose-adapter", include_step: true, bed_mm: [side, side, side] }, shown).build);
  assert.deepEqual([again.ok, again.summary.warnings], [true, []], name);
  assert.deepEqual(Buffer.from(again.stepBytes), step.bytes, `${name}: downloaded STEP matches engine output`);
  assert.equal(modelOf(Buffer.from(again.threemfBytes)), modelOf(threemf.bytes), `${name}: the .3mf holds the shape of the .fcad`);
  return shown;
}

const FORBIDDEN_COPY = /\b(?:webassembly|wasm|web\s*worker|worker|codegen|cadmpeg|readback|blob:|srcdoc|IR|MVP|milestone|PR|pull request|engine|protocol|certified|physical testing|guaranteed|checked in [\d.]+ ?ms|says what|size that stays|gives a new one)\b|\(\d+(?:\.\d+)? ?ms\)/i;

function assertPublicCopy(text, label) {
  const found = FORBIDDEN_COPY.exec(text);
  assert.equal(found, null, `${label}: "${found?.[0]}" is no public copy`);
}

/** The views share one place, so only the one of the selected tab shows */
async function assertOneView(page, view, label) {
  const shown = await page.locator(".gen-panel").evaluateAll((all) =>
    all.filter((own) => getComputedStyle(own).visibility === "visible").map((own) => own.id));
  assert.deepEqual(shown, [`${view}-panel`], `${label}: views on screen`);
  assert.equal(await page.locator(".gen-tabs-row [aria-selected=true]").getAttribute("id"), `${view}-tab`, `${label}: selected tab`);
}

const openMore = (page) => page.evaluate(() => { document.getElementById("more").open = true; });

async function assertFrame(page, viewport, label) {
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  assert.equal(wide, 0, `${label}: the page scrolls sideways`);
  assertPublicCopy(await page.evaluate(() => document.body.innerText), label);
  const clipped = await page.locator("#controls :is(dd, label, .gen-note), #presets button").evaluateAll((all) =>
    all.filter((own) => own.scrollWidth > own.clientWidth + 1 && own.clientWidth > 0).map((own) => own.textContent));
  assert.deepEqual(clipped, [], `${label}: text is cut off`);
  const tight = await page.locator("#controls select").evaluateAll((all) => all.filter((own) => {
    const style = getComputedStyle(own);
    const context = document.createElement("canvas").getContext("2d");
    context.font = style.font;
    const arrow = 20;
    return context.measureText(own.selectedOptions[0].text).width > own.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight) - arrow;
  }).map((own) => own.selectedOptions[0].text));
  assert.deepEqual(tight, [], `${label}: a choice is cut off`);
  if (viewport.isPhone) {
    const small = await page.locator("#controls :is(select, input, summary):visible, #presets button, .gen-downloads a").evaluateAll((all) =>
      all.map((own) => (own.closest(".gen-segments label, .gen-check") ?? own).getBoundingClientRect()).filter((box) => box.height < 36 || box.width < 36).length);
    assert.equal(small, 0, `${label}: small touch targets`);
  }
}

for (const viewport of VIEWPORTS) {
  for (const colorScheme of ["light", "dark"]) {
    const label = `${viewport.name} ${colorScheme}`;
    check(`page on ${label}`, async () => {
      const { page, errors, close } = await openPage(viewport, { colorScheme });
      await page.waitForSelector("#diagram svg .wall", { state: "attached", timeout: 5000 });
      assert.equal(await textOf(page, "fit-word"), "Prints without supports");
      assert.equal(await textOf(page, "fit-size"), "Ø68.55 mm × 78 mm tall");
      await assertDiagram(page, label);
      await assertOneView(page, "diagram", label);
      await assertFrame(page, viewport, label);
      await openMore(page);
      await assertFrame(page, viewport, `${label} with all fields`);
      const shoot = async (view) => {
        if (!SCREENSHOT_DIR) return;
        await page.evaluate((isPhone) => (isPhone ? document.getElementById("results").scrollIntoView({ behavior: "instant" }) : scrollTo({ top: 0, behavior: "instant" })), Boolean(viewport.isPhone));
        if (viewport.isPhone) await page.waitForSelector("#dock[hidden]", { state: "attached" });
        await page.waitForTimeout(400);
        await page.screenshot({ path: join(SCREENSHOT_DIR, `${viewport.name}-${colorScheme}-${view}.png`) });
      };
      if (engine) {
        await settled(page);
        await shoot("diagram");
        if (SCREENSHOT_DIR && [PHONE, DESKTOP].includes(viewport)) {
          await page.evaluate(() => scrollTo({ top: 0, behavior: "instant" }));
          if (viewport.isPhone) await page.waitForSelector("#dock:not([hidden])");
          await page.screenshot({ path: join(SCREENSHOT_DIR, `${viewport.name}-${colorScheme}-controls.png`) });
        }
        await page.click("#model-tab");
        await modelShown(page);
        await page.locator("#model-view").scrollIntoViewIfNeeded();
        assert.ok(await colorsInModel(page) > 12, `${label}: the 3D view shows a model`);
        await shoot("3d");
        await page.click("#checks-tab");
        assert.equal(await page.locator(".check-badge").textContent(), "All checks passed");
        const checks = await page.locator("#checks").innerText();
        for (const words of ["ID 63.75 mm · OD 68.55 mm", "OD 31.55 mm · ID 26.75 mm", "Minimum bore: 26.75 mm", "no supports needed (limit 45°)", "Size: Ø68.55 mm × 78 mm tall, fits a 256 mm bed", "Prints with End A on the bed"]) {
          assert.ok(checks.includes(words), `${label}: the checks have "${words}"\n${checks}`);
        }
        await page.click("#check-details summary");
        await assertFrame(page, viewport, `${label} with the log`);
        await shoot("checks");
        await page.click("#code-tab");
        assert.match(await page.locator("#code").innerText(), /fn build\(\) -> Result<Design>/);
        await assertFrame(page, viewport, `${label} with the code`);
        await page.click("#diagram-tab");
      }
      if (engine && [PHONE, DESKTOP].includes(viewport)) {
        await page.selectOption("#a-taper", "1");
        await page.selectOption("#b-taper", "2.5");
        await settled(page);
        await assertDiagram(page, label);
        await shoot("tapers");
        await choose(page, "mode", "rings");
        await settled(page);
        await assertDiagram(page, label);
        await assertFrame(page, viewport, label);
        await shoot("rings");
        await page.click("#model-tab");
        await modelShown(page);
        assert.ok(await colorsInModel(page) > 12, label);
        await shoot("rings-3d");
        await page.click("#checks-tab");
        assert.match(await textOf(page, "checks"), /All checks passed/);
        await shoot("rings-checks");
      }
      if (engine && SCREENSHOT_DIR) {
        await page.click("#code-tab");
        await page.screenshot({ path: join(SCREENSHOT_DIR, `${viewport.name}-${colorScheme}-full.png`), fullPage: true });
      }
      assert.deepEqual(errors, [], label);
      await close();
    });
  }
}

check("fit of each end on its own, units and limits", async () => {
  const { page, errors, close } = await openPage(DESKTOP);
  const sizes = async () => Promise.all(["a-inner", "a-outer", "b-inner", "b-outer"].map((id) => textOf(page, id)));
  assert.deepEqual(await sizes(), ["63.75 mm", "68.55 mm", "26.75 mm", "31.55 mm"]);
  await choose(page, "a-fit", "inside");
  assert.deepEqual(await sizes(), ["58.45 mm", "63.25 mm", "26.75 mm", "31.55 mm"]);
  assert.equal(await textOf(page, "a-measured-label"), "Inside diameter");
  assert.ok((await diagramTexts(page)).includes("Slides inside Ø63.5 mm"));
  await choose(page, "b-fit", "over");
  assert.deepEqual(await sizes(), ["58.45 mm", "63.25 mm", "32.05 mm", "36.85 mm"]);
  const drawn = await diagramTexts(page);
  for (const words of ["OD 63.25 mm", "ID 58.45 mm", "OD 36.85 mm", "ID 32.05 mm", "Slides over Ø31.8 mm"]) assert.ok(drawn.includes(words), `the diagram has "${words}"`);
  assert.equal(await page.locator("#presets [aria-pressed=true]").getAttribute("value"), "custom");

  await page.selectOption("#b-clearance-id", "loose");
  assert.deepEqual((await sizes()).slice(2), ["32.2 mm", "37 mm"]);
  assert.equal(await page.locator("#a-custom-clearance").isVisible(), false);
  await page.selectOption("#a-clearance-id", "custom");
  await page.fill("#a-clearance", "0.6");
  assert.deepEqual((await sizes()).slice(0, 2), ["58.1 mm", "62.9 mm"]);

  await page.click('#presets button[value="shop-vac"]');
  const code = await textOf(page, "code");
  await choose(page, "unit", "in");
  assert.equal(await page.inputValue("#a-measured"), "2.5");
  assert.deepEqual([...new Set(await page.locator("#controls .gen-unit i").allTextContents())], ["in"]);
  assert.deepEqual(await page.locator("#presets small").allTextContents(), ["2-1/2 → 1-1/4", "1.42 → 1.06", "1-7/8 → 1-1/4", "4 → 2-1/2", "your sizes"]);
  assert.equal(await page.locator("#presets [aria-pressed=true]").getAttribute("aria-label"), "Shop-Vac, 2-1/2 in to 1-1/4 in");
  assert.equal(await textOf(page, "a-inner"), "2.51 in");
  assert.ok((await diagramTexts(page)).includes("ID 2.51 in"));
  assert.equal(await textOf(page, "code"), code, "the .fcad stays in mm");
  await page.fill("#b-measured", "1.5");
  assert.match(await textOf(page, "code"), /input b_measured: Length = 38\.1mm/);
  await choose(page, "unit", "mm");
  assert.equal(await page.inputValue("#b-measured"), "38.1");

  await page.click('#presets button[value="festool"]');
  await page.click('#presets button[value="custom"]');
  assert.equal(await page.inputValue("#b-measured"), "38.1", "Custom brings the last edits back");

  await page.fill("#a-measured", "");
  assert.deepEqual(await page.locator("#fit-problems li").allTextContents(), ["End A diameter needs a number in millimeters."]);
  assert.equal(await page.locator("#a-measured").getAttribute("aria-invalid"), "true");
  assert.equal(await textOf(page, "a-inner"), "–");
  await assertDownloads(page, false, "no diameter");
  await page.fill("#a-measured", "160");
  assert.deepEqual(await page.locator("#fit-problems li").allTextContents(), ["End A diameter is 160 mm. Use 15 to 150 mm."]);
  await page.fill("#a-measured", "63.5");
  assert.equal(await page.locator("#a-measured").getAttribute("aria-invalid"), null);
  assert.deepEqual(errors, []);
  await close();
});

check("transition, taper, ridges and bed", async () => {
  const { page, errors, close } = await openPage(DESKTOP);
  assert.equal(await textOf(page, "more-note"), "25 mm collars, 2.4 mm wall");
  assert.equal(await page.locator("#transition").isVisible(), false);
  await openMore(page);
  await page.fill("#transition", "14");
  assert.equal(await textOf(page, "fit-word"), "Needs supports");
  assert.equal(await page.locator("#fit").getAttribute("data-state"), "warn");
  assert.match(await textOf(page, "slope-note"), /^55\.4° slope needs supports\. Use 20 mm or longer to print without them\./);
  assert.equal(await page.locator("#diagram .slope.is-steep").textContent(), "55.4° slope");
  if (engine) {
    await settled(page);
    await page.click("#checks-tab");
    assert.equal(await page.locator(".check-badge").textContent(), "1 warning");
    assert.match(await page.locator("#checks").innerText(), /slopes 55\.4° from vertical and prints with supports/);
  }
  await page.fill("#transition", "20");
  assert.equal(await textOf(page, "fit-word"), "Prints without supports");
  await choose(page, "transitionMode", "auto");
  assert.equal(await page.inputValue("#transition"), "28");

  const wall = () => page.locator("#diagram .wall").first().getAttribute("points");
  const straight = await wall();
  for (const taper of TAPERS.slice(1)) {
    await page.selectOption("#a-taper", String(taper));
    assert.notEqual(await wall(), straight, `a taper of ${taper} shows in the diagram`);
  }
  assert.equal(await textOf(page, "a-taper-note"), "ID narrows to 59.67 mm. Contact about 1.43 mm past the bevel.");
  assert.equal(await page.locator("#b-taper-note").isVisible(), false);
  assert.equal(await page.locator("#stops-row").isHidden(), true);
  await page.fill("#b-measured", "90");
  await choose(page, "b-fit", "over");
  assert.equal(await page.isVisible("#stops-row"), false, "End A seats on the taper");
  assert.equal(await textOf(page, "stops-note"), "");
  const seated = await textOf(page, "code");
  assert.match(seated, /input a_taper: Angle = 5deg/);
  await page.selectOption("#a-taper", "0");
  assert.equal(await textOf(page, "stops-note"), "At End A, nothing stops the port from sliding past the collar.");
  assert.equal(await page.locator("#stops-row").isVisible(), true);
  await page.check("#stops");
  await page.selectOption("#a-taper", "5");
  assert.equal(await page.isVisible("#stops-row"), false);
  assert.equal(await textOf(page, "code"), seated, "a saved ridge preference cannot change a seated taper");
  await page.selectOption("#a-taper", "0");
  assert.equal(await page.isChecked("#stops"), true);
  await page.fill("#b-measured", "31.8");
  await choose(page, "b-fit", "inside");
  assert.equal(await page.locator("#stops-row").isHidden(), true);
  assert.doesNotMatch(await textOf(page, "code"), /let ridge =/);
  await page.fill("#b-measured", "90");
  await choose(page, "b-fit", "over");
  assert.equal(await page.locator("#stops-row").isVisible(), true);
  assert.equal(await page.isChecked("#stops"), true);
  assert.match(await textOf(page, "prompt"), /Stop ridges on where needed/);
  assert.match(await textOf(page, "stops-note"), /^End A has a ridge 2 mm high/);
  assert.match(await textOf(page, "code"), /let ridge = 2mm/);

  for (const id of ["a-collar", "b-collar"]) await page.fill(`#${id}`, "60");
  await page.fill("#transition", "70");
  assert.equal(await page.locator("#fit").getAttribute("data-state"), "fits");
  await choose(page, "bed", "180");
  assert.equal(await textOf(page, "fit-word"), "Too tall for the bed");
  assert.match(await textOf(page, "fit-problems"), /195\.5 mm tall, 15\.5 mm over the 180 mm print height/);
  await assertDownloads(page, false, "too tall");
  assert.doesNotMatch(await textOf(page, "code"), /fn build/);
  await choose(page, "bed", "256");
  if (engine) {
    await settled(page);
    assert.match(await page.locator("#checks").innerText(), /Prints with End B on the bed/);
  }
  assert.deepEqual(errors, []);
  await close();
});

for (const viewport of [DESKTOP, PHONE, SMALL_PHONE]) {
  check(`diagram labels on ${viewport.name}`, async () => {
    const { page, errors, close } = await openPage(viewport);
    await openMore(page);
    await page.selectOption("#a-taper", "0.5");
    await page.selectOption("#b-taper", "2.5");
    const extremes = [
      { a: "15", b: "15", collar: "60", transition: "120", wall: "2.4" },
      { a: "150", b: "148", collar: "12", transition: "10", wall: "5" },
      { a: "15", b: "150", collar: "12", transition: "10", wall: "1.2" },
      { a: "150", b: "15", collar: "60", transition: "120", wall: "2.4" },
      { a: "123.45", b: "111.35", collar: "33.35", transition: "43.75", wall: "3.15" },
    ];
    for (const unit of ["mm", "in"]) {
      for (const own of extremes) {
        await choose(page, "unit", "mm");
        await page.fill("#a-measured", own.a);
        await page.fill("#b-measured", own.b);
        await page.fill("#a-collar", own.collar);
        await page.fill("#b-collar", own.collar);
        await page.fill("#transition", own.transition);
        await page.fill("#wall", own.wall);
        await choose(page, "unit", unit);
        assert.equal(await page.locator("#fit").getAttribute("data-state") === "blocked", false, JSON.stringify(own));
        await assertDiagram(page, `${viewport.name} ${unit} ${JSON.stringify(own)}`);
        await assertFrame(page, viewport, `${viewport.name} ${unit} ${JSON.stringify(own)}`);
      }
    }
    await choose(page, "mode", "rings");
    await page.selectOption("#a-clearance-id", "custom");
    await page.fill("#a-clearance", "0.014");
    await assertDiagram(page, `${viewport.name} inch rings`);
    await assertFrame(page, viewport, `${viewport.name} custom inch rings`);
    await choose(page, "unit", "mm");
    await assertDiagram(page, `${viewport.name} metric rings`);
    await page.click("#agent summary");
    await assertFrame(page, viewport, `${viewport.name} ring prompt`);
    assert.ok(await page.locator("#prompt").evaluate((prompt) => prompt.scrollWidth <= prompt.clientWidth));
    assert.deepEqual(errors, []);
    await close();
  });
}

check("ring reach, clearance units and blocked ring instructions", async () => {
  const { page, errors, close } = await openPage(PHONE);
  await page.fill("#a-measured", "57");
  await page.selectOption("#a-taper", "0.5");
  await page.selectOption("#b-taper", "1");
  await page.selectOption("#b-clearance-id", "loose");
  assert.match(await textOf(page, "a-taper-note"), /Contact about 14\.32 mm past the bevel/);
  await choose(page, "mode", "rings");
  assert.match(await textOf(page, "a-taper-note"), /14\.32 mm past the bevel\. The 12 mm ring is too short/);
  assert.match(await textOf(page, "b-taper-note"), /11\.46 mm past the bevel\. The 12 mm ring is too short/,
    "ring reach includes the bevel");
  const source = await textOf(page, "code");
  assert.match(source, /let height = 12mm/);
  await openMore(page);
  await page.fill("#a-collar", "14");
  assert.match(await textOf(page, "a-taper-note"), /No contact within the collar/);
  assert.equal(await textOf(page, "code"), source, "collar length affects seating but not ring geometry");
  await page.selectOption("#b-clearance-id", "sliding");
  assert.match(await textOf(page, "b-taper-note"), /7\.16 mm past the bevel\.$/);
  await page.selectOption("#a-clearance-id", "custom");
  await page.fill("#a-clearance", "0");
  assert.match(await textOf(page, "ring-note"), /12 mm.*0\.1 mm.*0–1\.5 mm/);
  await choose(page, "unit", "in");
  assert.match(await textOf(page, "ring-note"), /0\.472 in.*0\.004 in.*0–0\.059 in/);
  assert.doesNotMatch(await textOf(page, "ring-note"), /mm/);
  await choose(page, "unit", "mm");
  await page.fill("#wall", "9");
  await settled(page, "blocked");
  const prompt = await textOf(page, "prompt");
  assert.match(prompt, /Wall thickness is 9 mm/);
  assert.match(prompt, /full adapter in https:\/\/feruscad\.com\/tools\/hose-adapter\/starter\.fcad as a reference/);
  assert.match(prompt, /Create fit-rings\.fcad with only the separate test rings/);
  assert.match(prompt, /12 mm rings.*±0\.1 mm.*1, 2 and 3 raised bands on End A and 4, 5 and 6 on End B/);
  assert.match(prompt, /feruscad export fit-rings\.fcad/);
  assert.doesNotMatch(prompt, /Keep .*bands|Keep the band markings|fn build/);
  assert.deepEqual(errors, []);
  await close();
});

async function assertLivePrompt(page, expected, offlineName) {
  const filename = offlineName ?? await page.getAttribute("#get-fcad", "download");
  const prompt = await textOf(page, "prompt");
  const code = await textOf(page, "code");
  assert.match(code, /fn build/);
  assert.ok(prompt.includes(`2. Save the current model below as ${filename} and edit it:\n\n\`\`\`fcad\n${code}\`\`\``));
  assert.doesNotMatch(prompt, /starter\.fcad|Resolve these problems/);
  for (const words of expected) assert.ok(prompt.includes(words), words);
}

if (engine) check("independent tapers, live prompt and ring downloads", async () => {
  const { page, errors, close } = await openPage(DESKTOP);
  await settled(page);
  await choose(page, "unit", "in");
  await assertLivePrompt(page, ["OD 2.5 in", "0.0098 in diametral clearance"]);
  await choose(page, "unit", "mm");
  assert.match(await textOf(page, "prompt"), /starter\.fcad/);
  await choose(page, "bed", "180");
  await settled(page);
  await assertLivePrompt(page, ["180 × 180 mm", "let bed = (180mm"]);
  await page.fill("#a-measured", "57");
  await page.fill("#b-measured", "38");
  await page.selectOption("#a-taper", "1");
  const one = await assertFilesMatch(page, "hose-adapter-57mm-to-38mm");
  assert.match(one, /input a_taper: Angle = 1deg/);
  assert.match(one, /input b_taper: Angle = 0deg/);
  assert.match(await textOf(page, "a-taper-note"), /Contact about 7\.16 mm past the bevel/);
  assert.equal(await page.isVisible("#b-taper-note"), false);
  assert.deepEqual((await diagramTexts(page)).filter((text) => text.startsWith("Seats")), ["Seats 8.84 mm"]);
  assert.match(await textOf(page, "checks"), /End A · 1° taper · Contact about 7\.16 mm/);
  await assertLivePrompt(page, ["OD 57 mm", "ID 38 mm", "1° taper per side", "0° taper per side"]);
  await page.selectOption("#b-taper", "2.5");
  const both = await assertFilesMatch(page, "hose-adapter-57mm-to-38mm");
  assert.match(both, /input b_taper: Angle = 2\.5deg/);
  assert.match(await textOf(page, "checks"), /End B · 2\.5° taper · Contact about 2\.86 mm/);
  assert.ok((await diagramTexts(page)).includes("Seats 4.54 mm"));
  await choose(page, "mode", "rings");
  const rings = await assertFilesMatch(page, "fit-rings-57mm-to-38mm");
  await assertLivePrompt(page, ["fit-test rings", "2.5° taper per side", "180 × 180 mm"]);
  assert.match(rings, /clearance: a_clearance - 0\.1mm/);
  assert.match(rings, /clearance: b_clearance \+ 0\.1mm/);
  assert.equal(await page.locator("#diagram [data-ring]").count(), 6);
  for (const words of ["1 band · tighter", "2 bands · nominal", "6 bands · looser", "ID 57.15 mm", "OD 37.65 mm"]) {
    assert.ok((await diagramTexts(page)).includes(words), words);
    assert.ok((await textOf(page, "checks")).includes(words), words);
  }
  assert.doesNotMatch(await textOf(page, "checks"), /Transition slope|Minimum bore/);
  await page.click("#model-tab");
  await modelShown(page);
  await page.waitForFunction(() => document.querySelector("#model-view").contentDocument.body.textContent.includes("b-6-looser"));
  await choose(page, "a-fit", "inside");
  await page.selectOption("#b-clearance-id", "custom");
  await page.fill("#b-clearance", "1.5");
  await settled(page);
  await assertLivePrompt(page, ["inside a hose of ID 57 mm", "1.5 mm diametral clearance (custom)"]);
  assert.equal(await page.locator("#diagram [data-ring]").count(), 5);
  assert.match(await textOf(page, "b-taper-note"), /17\.18 mm past the bevel\. The 12 mm ring is too short/);
  await choose(page, "mode", "adapter");
  await openMore(page);
  await page.fill("#a-collar", "29");
  await page.fill("#transition", "51");
  await page.fill("#wall", "2");
  await settled(page);
  await assertLivePrompt(page, ["29 mm collar", "2 mm wall", "Transition 51 mm", "Stop ridges off"]);
  await page.fill("#b-measured", "");
  await settled(page, "blocked");
  const blocked = await textOf(page, "prompt");
  assert.match(blocked, /End B diameter needs a number/);
  assert.match(blocked, /End A fits inside a hose of ID 57 mm/);
  assert.match(blocked, /https:\/\/feruscad\.com\/tools\/hose-adapter\/starter\.fcad/);
  assert.doesNotMatch(blocked, /fn build/);
  assert.deepEqual(errors, []);
  await close();
});

if (engine) check("files of every preset", async () => {
  const { page, errors, close } = await openPage(DESKTOP);
  for (const preset of PRESETS) {
    await page.click(`#presets button[value="${preset.id}"]`);
    const [from, to] = presetSizes(preset, "mm");
    assert.equal(await page.locator("#presets [aria-pressed=true]").getAttribute("aria-label"), `${preset.name}, ${from} mm to ${to} mm`);
    await assertFilesMatch(page, `hose-adapter-${preset.a.measured}mm-to-${preset.b.measured}mm`);
    assert.equal(await textOf(page, "build-status"), "");
  }
  await openMore(page);
  await page.selectOption("#b-taper", "0.5");
  await choose(page, "unit", "in");
  assert.match(await assertFilesMatch(page, "hose-adapter-100mm-to-63.5mm"), /input b_taper: Angle = 0\.5deg/);
  // many edits in a row end with the files of the last one
  await choose(page, "unit", "mm");
  for (const size of ["60", "61", "62", "62.5"]) {
    const links = await page.evaluate((value) => {
      const input = document.getElementById("b-measured");
      input.value = value;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      return ["get-3mf", "get-step", "get-fcad"].map((id) => document.getElementById(id).getAttribute("href"));
    }, size);
    assert.deepEqual(links, [null, null, null], "an edit takes the old files away at once");
    await page.waitForTimeout(150);
  }
  await assertFilesMatch(page, "hose-adapter-100mm-to-62.5mm");
  assert.deepEqual(errors, []);
  await close();
});

if (engine) check("camera and slow rebuilds", async () => {
  const { page, errors, close } = await openPage(DESKTOP);
  await settled(page);
  await page.click("#model-tab");
  assert.equal(await cameraOf(page), null);
  const box = await page.locator("#model-view").boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 120, box.y + box.height / 2 + 30, { steps: 6 });
  await page.mouse.up();
  await page.waitForTimeout(500);
  const turned = await cameraOf(page);
  assert.ok(turned, "a drag turns the model");
  await page.fill("#b-measured", "33");
  await settled(page);
  const flat = (value) => (typeof value === "number" ? [value] : value && typeof value === "object" ? Object.values(value).flatMap(flat) : []);
  const same = flat(await cameraOf(page));
  flat(turned).forEach((value, at) => assert.ok(Math.abs(value - same[at]) < 1e-3, "the camera stays through an edit"));

  // slow checks must not show the result of the model before
  await page.evaluate(() => {
    const own = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function (...all) { setTimeout(() => own.apply(this, all), 700); };
  });
  await page.click("#checks-tab");
  await page.fill("#b-measured", "35");
  await page.waitForSelector('#results[data-busy="true"]');
  assert.equal(await page.locator("#checks").innerText(), "Checking…");
  await assertDownloads(page, false, "slow rebuild");
  await settled(page);
  assert.match(await page.locator("#checks").innerText(), /OD 34\.75 mm · ID 29\.95 mm/);

  await page.click("#model-tab");
  await openMore(page);
  await page.fill("#wall", "9");
  await settled(page, "blocked");
  assert.equal(await page.locator("#model-stale").innerText(), "Last valid adapter");
  assert.deepEqual(errors, []);
  await close();
});

check("failed load and retry", async () => {
  let isOffline = true;
  const { page, close } = await openPage(PHONE, {
    before: (own) => own.route("**/feruscad_model.wasm.gz", (route) => (isOffline ? route.abort() : route.fallback())),
  });
  await settled(page, "failed");
  await assertDownloads(page, false, "offline");
  assert.equal(await page.locator("#build-status").innerText(), "Update failed");
  const sorry = ["The adapter could not be built. Check your connection, then try again or reload the page."];
  assert.deepEqual(await page.locator("#fit-problems li").allTextContents(), sorry);
  assertPublicCopy(await page.locator("#results").innerText(), "offline");
  await page.fill("#a-measured", "57");
  await settled(page, "failed");
  await assertLivePrompt(page, ["OD 57 mm"], "hose-adapter-57mm-to-31.8mm.fcad");
  await choose(page, "mode", "rings");
  await settled(page, "failed");
  await assertLivePrompt(page, ["OD 57 mm", "let height = 12mm"], "fit-rings-57mm-to-31.8mm.fcad");
  if (engine) {
    isOffline = false;
    await page.click("#retry");
    await settled(page);
    await assertDownloads(page, true, "after a retry");
  }
  await close();
});

for (const viewport of [DESKTOP, PHONE]) {
  check(`starter and agent prompt on ${viewport.name}`, async () => {
    const { page, errors, close } = await openPage(viewport);
    await page.waitForFunction(() => document.getElementById("code").textContent.includes("fn build"));
    await assertStarter(page, "hose-adapter");
    await assertAgentPrompt(page, "hose-adapter", viewport.name);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
    assert.deepEqual(errors, []);
    await close();
  });
}

check("dock, tabs and links", async () => {
  const { page, errors, close } = await openPage(PHONE);
  await page.waitForSelector("#dock:not([hidden])");
  assert.equal(await textOf(page, "dock-arrow"), "↓", "the results are further down");
  await page.locator("footer").scrollIntoViewIfNeeded();
  await page.waitForFunction(() => document.getElementById("dock-arrow").textContent === "↑");
  await page.click("#more summary");
  await page.locator("#wall").evaluate((own) => own.scrollIntoView({ block: "start" }));
  await page.waitForSelector("#dock:not([hidden])");
  assert.match(await page.locator("#dock").innerText(), /Prints without supports/);
  await page.click("#dock");
  await page.waitForSelector("#dock[hidden]", { state: "attached" });
  await page.locator("#diagram-tab").focus();
  await page.keyboard.press("ArrowRight");
  assert.equal(await page.locator("#model-tab").getAttribute("aria-selected"), "true");
  await page.click("#code-tab");
  await page.locator(".gen-guide").evaluate((own) => own.scrollIntoView());
  await page.waitForSelector("#dock:not([hidden])");
  await page.click("#dock");
  await assertOneView(page, "diagram", "the dock link shows what it names");
  assert.equal(await page.locator('link[rel="canonical"]').getAttribute("href"), `https://feruscad.com${PATH}`);
  assert.equal(await page.locator("header .brand").evaluate((own) => new URL(own.href).pathname), "/");
  assert.deepEqual(errors, []);
  await close();
});

try {
  const failures = [];
  await runAll(slowChecks, CHECKS_AT_ONCE, async (own) => {
    try {
      await own.run();
      passed(own.name);
    } catch (error) {
      failures.push(own.name);
      console.error(`FAILED ${own.name}\n${error.stack}`);
    }
  });
  if (failures.length > 0) process.exitCode = 1;
  else console.log(engine ? "hose-adapter: all passed" : "hose-adapter: passed without demos/feruscad_model.wasm.gz, so no model was built");
} finally {
  await browser.close();
  server.close();
}
