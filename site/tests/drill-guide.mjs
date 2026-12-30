// Verify the pull drill guide: sizes, generated .fcad, built holes, and the page in a browser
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
import { readChecks } from "../tools/drill-guide/checks.js";
import {
  FIELDS, PULLS, entryText, keepLength, lengthText, mm, parseConfig, rangeText, readLength, startForm, typedEntry, units,
} from "../tools/drill-guide/config.js";
import { fcadSource } from "../tools/drill-guide/fcad.js";
import { fileName, planGuide } from "../tools/drill-guide/guide.js";

const PATH = "/tools/drill-guide/";
const LANES = Number(process.env.LANES ?? 2);
assert.ok(Number.isInteger(LANES) && LANES > 0);
const SITE_DIR = resolve("site");
const ENGINE = join(SITE_DIR, "demos", "feruscad_model.wasm.gz");
const SCREENSHOT_DIR = process.env.SCREENSHOT_DIR ? resolve(process.env.SCREENSHOT_DIR) : "";
if (SCREENSHOT_DIR) mkdirSync(SCREENSHOT_DIR, { recursive: true });

const passed = (name) => console.log(`ok ${name}`);

/* ---- sizes */

const typed = (text) => typedEntry(text, "mm");
const fit = (text) => typedEntry(text, "mm", FIELDS.seatFit);

function planOf(changes = {}) {
  const parsed = parseConfig({ ...startForm(), ...changes });
  assert.ok(parsed.ok, JSON.stringify(parsed.problems));
  return planGuide(parsed.config);
}

for (const [text, unit, length] of [
  ["38", "mm", 3800], ["38,5", "mm", 3850], [" 96 mm ", "in", 9600], ["1.5", "in", 3810], ["1-1/2", "in", 3810],
  ["1 1/2 in", "mm", 3810], ["3/16\"", "in", 476], [".5", "in", 1270], ["3 / 4", "in", 1905],
  ["", "mm", null], ["abc", "mm", null], ["-5", "mm", null], ["1e3", "mm", null], ["1/0", "in", null], ["5 ft", "in", null],
]) assert.equal(readLength(text, unit), length, `"${text}" in ${unit}`);

assert.equal(lengthText(units(38.1), "in"), "1-1/2 in");
assert.equal(lengthText(units(96), "in"), "3.78 in");
assert.equal(lengthText(units(4.7625), "in"), "3/16 in");
for (let length = units(-0.5); length <= units(224); length++) {
  const text = entryText({ kind: "size", length }, "in");
  assert.equal(readLength(text, "in", true), length, `${text} in round-trips to ${mm(length)} mm`);
}
for (const field of Object.values(FIELDS)) {
  for (const unit of ["mm", "in"]) {
    for (const end of rangeText(field, unit).match(/-?[\d.]+/g)) {
      const { length } = typedEntry(end, unit, field);
      assert.ok(length >= units(field.min) && length <= units(field.max), `${field.label}: the message names ${end} ${unit}`);
    }
  }
}
{
  const kept = keepLength(typed("41.3"));
  assert.equal(entryText(kept, "in"), "1.626");
  assert.equal(keepLength(kept).length, 4130, "a typed size survives both changes of the unit");
  assert.deepEqual(keepLength(typed("oops")), typed("oops"));
}
passed("lengths in millimeters and inches");

{
  const plan = planOf();
  assert.deepEqual([plan.hole, plan.width, plan.depth, plan.height], [530, 11730, 5265, 2400]);
  assert.deepEqual(plan.holes, [-4800, 4800]);
  assert.equal(fileName(plan), "pull-drill-guide-96mm-offset-38mm");
  const knob = planOf({ pull: "knob" });
  assert.deepEqual([knob.holes, knob.width], [[0], 6000]);
  assert.equal(fileName(knob), "pull-drill-guide-knob-offset-38mm");
  const inch = planOf({ unit: "in", pull: "custom" });
  assert.deepEqual([inch.pull.spacing, inch.offset, inch.drill], [7620, 3800, 500]);
  assert.equal(fileName(inch), "pull-drill-guide-76.2mm-offset-38mm");
  const small = (pull, more = {}) => planOf({ pull, bed: "180", ...more });
  assert.deepEqual(["128", "160", "192"].map((pull) => small(pull).placement), ["straight", "diagonal", "none"]);
  for (const offset of ["15", "38", "90"]) {
    const { widestSpacing } = small("192", { offset: typed(offset) });
    const at = (size) => small("custom", { offset: typed(offset), spacing: typed(mm(size)) }).placement;
    assert.notEqual(at(widestSpacing), "none", `${mm(widestSpacing)} mm fits at an offset of ${offset}`);
    assert.equal(at(widestSpacing + units(1)), "none");
  }
  const largest = planOf({ pull: "custom", spacing: typed("224"), offset: typed("120"), drill: typed("10"), lipThickness: typed("8") });
  assert.equal(largest.placement, "straight", "every size fits the 256 mm bed");
  assert.deepEqual(planOf({ corner: "left" }).holes, [-3532.5, 6067.5]);
  assert.deepEqual(planOf({ corner: "right" }).holes, [-6067.5, 3532.5]);
  assert.equal(planOf({ corner: "both" }).width, units(168));
  assert.equal(planOf({ mode: "sleeve" }).diameter, units(10.2));
  assert.equal(planOf({ mode: "sleeve", seatFit: fit("−0.1") }).diameter, units(9.9));
  assert.equal(planOf({ mode: "sleeve", seatFit: fit("+0.3") }).diameter, units(10.3));
  assert.equal(planOf({ hasLabel: true }).label.text, "96×38  5");
  assert.equal(planOf({ pull: "custom", spacing: typed("24.35"), offset: typed("33.4"), hasLabel: true }).label.text, "24.35×33.4");
  assert.equal(planOf({ hasLabel: true, mode: "sleeve", offset: typed("15") }).label.kind, "skipped");
}
{
  const { ok, problems } = parseConfig({
    ...startForm(), pull: "custom", spacing: typed("230"), offset: typed(""), drill: typed("2.99"), lipDepth: typed("x"),
  });
  assert.equal(ok, false);
  assert.deepEqual(problems, [
    { field: "spacing", message: "Hole spacing is 230 mm. It can be 24 to 224 mm." },
    { field: "offset", message: "Edge offset needs a size, such as 38 mm." },
    { field: "drill", message: "Drill bit is 2.99 mm. It can be 3 to 10 mm." },
    { field: "lip-depth", message: "Lip depth needs a size, such as 14 mm." },
  ]);
  assert.ok(parseConfig({ ...startForm(), spacing: typed("no") }).ok, "a custom spacing that is not in use does not count");
}
passed("guide sizes, printer beds and messages");

/* ---- the program and what it builds */

const engine = existsSync(ENGINE) ? await loadModelWasm(gunzipSync(readFileSync(ENGINE))) : null;

function modelOf(threemf) {
  const folder = mkdtempSync(join(tmpdir(), "drill-guide-"));
  try {
    const file = join(folder, "model.3mf");
    writeFileSync(file, threemf);
    execFileSync("unzip", ["-tq", file]);
    return execFileSync("unzip", ["-p", file, "3D/3dmodel.model"], { encoding: "utf8", maxBuffer: 1 << 28 });
  } finally {
    rmSync(folder, { recursive: true });
  }
}

/** Undo the bed rotation, then look from below with the lip at the top, as when drilling. */
function assertHoles(model, plan, label) {
  const turn = plan.placement === "diagonal" ? -Math.PI / 4 : 0;
  const points = [...model.matchAll(/<vertex x="([^"]+)" y="([^"]+)" z="([^"]+)"/g)].map(([, ...own]) => {
    const [x, y, z] = own.map(Number);
    return [y * Math.sin(turn) - x * Math.cos(turn), x * Math.sin(turn) + y * Math.cos(turn), z];
  });
  const ends = (axis) => {
    const own = points.map((point) => point[axis]);
    return [Math.min(...own), Math.max(...own)];
  };
  const [[left, right], [front, back], [bottom, top]] = [0, 1, 2].map(ends);
  const near = (value, length, what) => assert.ok(Math.abs(value - length / 100) < 0.02, `${label}: ${what} is ${value}, not ${mm(length)}`);
  near(right - left, plan.width, "width");
  near(back - front, plan.depth, "depth");
  near(top - bottom, plan.height, "height");
  const edge = back - plan.lipThickness / 100;
  const onPlate = (z) => Math.abs(z - bottom - plan.thickness / 100) < 0.02;
  const fences = points.filter(([, y, z]) => y < edge - 1 && z > bottom + plan.thickness / 100 + 1);
  for (const [side, axis, sign, nearest] of [["left", left, 1, plan.holes[0]], ["right", right, -1, plan.holes.at(-1)]]) {
    const inside = axis + sign * plan.lipThickness / 100;
    const found = fences.filter(([x]) => Math.abs(x - inside) < 0.02);
    assert.equal(found.length > 0, Boolean(plan.stop?.[side]), `${label}: ${side} stop`);
    if (found.length) near(sign * ((left + right) / 2 + nearest / 100 - inside), plan.stop.distance, "stop to hole");
  }
  const engraving = points.filter(([, y, z]) => Math.abs(z - bottom - 0.6) < 0.01 && y < edge - 1 && y > edge - plan.offset / 100 + plan.diameter / 200 + 1);
  assert.equal(engraving.length > 3, plan.label.kind === "engraved", `${label}: 0.6 mm recessed label`);
  if (plan.label.text === "96×38  5") {
    const centerX = (left + right) / 2;
    const centerY = edge - (plan.offset - plan.diameter / 2) / 200;
    const vertex = (x, y) => engraving.some(([a, b]) => Math.abs(a - centerX - x) < 0.01 && Math.abs(b - centerY - y) < 0.01);
    assert.ok(vertex(-16.5, 2.5) && vertex(-18.5, 0.5), "9 has its enclosed loop at the upper left");
    assert.ok(vertex(16.5, 2.5) && !vertex(18.5, 2.5), "5 reads upright at the right");
    for (const dx of [-1, 1]) {
      assert.ok(vertex(-7.5 + dx, -0.5), "both inner corners of × are 1 mm from its center");
      assert.ok(vertex(-7.5 + 2 * dx, 1.5) && vertex(-7.5 + 2 * dx, -2.5), "× has symmetric arms");
    }
  }
  const radius = plan.hole / 200;
  const inHoles = plan.holes.map((hole) => {
    const [x, y] = [(left + right) / 2 + hole / 100, edge - plan.offset / 100];
    const reach = points.map((point) => Math.hypot(point[0] - x, point[1] - y));
    if (plan.sleeve) {
      const seat = points.filter((_, i) => Math.abs(reach[i] - plan.diameter / 200) < 0.01);
      assert.ok(seat.filter(([, , z]) => onPlate(z)).length >= 12, `${label}: flush seat`);
      const floor = Math.min(...seat.map(([, , z]) => z)) - bottom;
      near(floor, plan.thickness - plan.sleeve.depth, "seat floor");
      assert.ok(floor >= 1.99);
    }
    assert.ok(Math.min(...reach) > radius - 0.02, `${label}: something stands in the hole`);
    const rim = reach.filter((own) => own < radius + 0.02).length;
    assert.ok(rim >= 24, `${label}: a round hole at ${mm(hole)}, found ${rim} points`);
    return rim;
  });
  return inHoles.length;
}

function assertSpacing(source) {
  const lines = source.split("\n");
  const end = lines.findIndex((line) => line.startsWith("fn build"));
  for (let i = 0; i < end; i += 1) {
    if (!lines[i].startsWith("/// ")) continue;
    assert.match(lines[i + 1], /^(?:input|let) /, "a doc comment stands directly above its declaration");
    assert.equal(lines[i - 1], "", "one blank line stands before a documented declaration");
    assert.notEqual(lines[i - 2], "", "only one blank line stands before a documented declaration");
  }
}

const ends = (end) => Object.fromEntries(Object.entries(FIELDS).map(([key, field]) => [key, typed(String(field[end]))]));
const CASES = [];
for (const unit of ["mm", "in"]) {
  for (const id of ["knob", ...PULLS[unit], "custom"]) {
    for (const hasNotch of [true, false]) CASES.push([`${id} in ${unit}${hasNotch ? "" : " without notch"}`, { pull: id, unit, hasNotch }]);
  }
}
for (const hasNotch of [true, false]) {
  const notch = hasNotch ? "" : " without notch";
  CASES.push([`smallest${notch}`, { pull: "custom", ...ends("min"), hasNotch }]);
  CASES.push([`largest${notch}`, { pull: "custom", ...ends("max"), hasNotch }]);
  CASES.push([`smallest knob${notch}`, { pull: "knob", ...ends("min"), hasNotch }]);
  CASES.push([`largest knob${notch}`, { pull: "knob", ...ends("max"), hasNotch }]);
  CASES.push([`diagonal${notch}`, { pull: "160", bed: "180", hasNotch }]);
}
CASES.push(["small bed", { pull: "128", bed: "180" }]);
for (const corner of ["left", "right", "both"]) {
  CASES.push([`${corner} stop`, { corner, sideOffset: typed("27.5") }]);
  CASES.push([`${corner} knob with sleeve`, { pull: "knob", corner, mode: "sleeve", hasLabel: true }]);
}
CASES.push(
  ["diagonal stops", { pull: "128", bed: "180", corner: "both", hasLabel: true }],
  ["custom sleeve", { corner: "right", mode: "sleeve", outer: typed("12"), seatFit: fit("-0.15"), seatDepth: typed("8") }],
  ["exact sleeve floor", { mode: "sleeve", thickness: typed("8.2"), seatDepth: typed("6.2") }],
  ["exact sleeve shoulder", { mode: "sleeve", drill: typed("8.3"), outer: typed("10.7"), seatFit: fit("-0.1") }],
  ["exact bed width", { bed: "180", pull: "custom", spacing: typed("116.4"), corner: "both", sideOffset: typed("28.8"), lipThickness: typed("3") }],
  ["exact engraving clearance", { drill: typed("10"), offset: typed("16.15"), hasLabel: true }],
  ["exact stop wall", { corner: "left", sideOffset: typed("13.1"), mode: "sleeve", outer: typed("18") }],
  ["engraved sleeve", { mode: "sleeve", hasLabel: true }],
  ["engraved decimals", { pull: "custom", spacing: typed("123.45"), offset: typed("67.89"), drill: typed("10"), hasLabel: true }],
  ["small label", { pull: "custom", spacing: typed("24.35"), offset: typed("33.4"), hasLabel: true }],
  ["skipped label", { pull: "custom", spacing: typed("24"), offset: typed("15"), mode: "sleeve", hasLabel: true }],
);

function assertStep(bytes) {
  const file = Buffer.from(bytes).toString("utf8");
  assert.ok(bytes.length > 1000);
  assert.match(file, /^ISO-10303-21;\s*HEADER;/);
  assert.match(file, /DATA;[\s\S]+MANIFOLD_SOLID_BREP\(/);
  assert.match(file, /ENDSEC;\s*END-ISO-10303-21;\s*$/);
}

function buildInEngine(source, label, bed) {
  const side = Number(mm(bed));
  const preview = engine.preview(
    { name: "pull-drill-guide", include_step: true, bed_mm: [side, side, side] },
    source,
  );
  assert.ok(preview.ok, `${label}: ${preview.summary.errors}\n${source}`);
  const result = engine.finish(preview.build);
  assert.ok(result.ok, `${label}: ${result.summary.check_text}`);
  assert.deepEqual(result.summary.warnings, [], label);
  assertStep(result.stepBytes);
  return result;
}

for (const [label, changes] of CASES) {
  const plan = planOf(changes);
  const source = fcadSource(plan);
  assertSpacing(source);
  assert.equal(source.includes("input spacing"), changes.pull !== "knob", label);
  assert.ok(source.includes(`input center_notch: Bool = ${plan.hasNotch}`), label);
  assert.equal(source.includes("STANDARD_NOZZLE.check_drawing"), plan.label.kind === "engraved", label);
  assert.ok(source.includes(`input edge_offset: Length = ${mm(plan.offset)}mm in 15mm..=120mm`), label);
  if (!engine) continue;
  const { summary, threemfBytes } = buildInEngine(source, label, plan.bed);
  assert.equal(assertHoles(modelOf(threemfBytes), plan, label), changes.pull === "knob" ? 1 : 2);
  const checks = readChecks(summary, plan, "mm");
  assert.deepEqual([checks.problems, checks.warnings, checks.facts.length], [[], [], 5], label);
  assert.equal(checks.facts[0], `Fits a ${mm(plan.bed)} × ${mm(plan.bed)} mm bed${plan.placement === "diagonal" ? " when it lies diagonally" : ""}`);
}
passed(engine ? `${CASES.length} generated guides, with their holes measured in the .3mf` : `${CASES.length} generated guides, not built`);

if (engine) {
  const refused = engine.preview({ name: "pull-drill-guide" }, fcadSource(planOf()).replace("let bed = 256mm", "let bed = 100mm"));
  assert.equal(refused.ok, false, "the program itself refuses a guide that is wider than the bed");
  assert.match(JSON.stringify(refused.summary.errors), /does not fit on the printer bed/);
  const sleeve = fcadSource(planOf({ mode: "sleeve", corner: "left" }));
  for (const [change, expected] of [
    [{ sleeve_length: "9mm" }, /leave 2 mm under the sleeve/],
    [{ sleeve_od: "7mm" }, /1 mm shoulder/],
    [{ sleeve_od: "18mm", side_offset: "10mm" }, /too close to the stop/],
  ]) {
    const bad = engine.preview({ name: "guide", overrides: change }, sleeve);
    assert.equal(bad.ok, false);
    assert.match(JSON.stringify(bad.summary.errors), expected);
  }
  for (const [input, value] of [["spacing", "128mm"], ["edge_offset", "39mm"], ["drill", "6mm"]]) {
    const changed = engine.preview({ name: "guide", overrides: { [input]: value } }, fcadSource(planOf({ hasLabel: true })));
    assert.equal(changed.ok, false);
    assert.match(JSON.stringify(changed.summary.errors), /update or remove the recessed label/);
  }
}

if (process.env.FERUSCAD_BIN) {
  const folder = mkdtempSync(join(tmpdir(), "drill-guide-"));
  const run = async (...all) => (await promisify(execFile)(process.env.FERUSCAD_BIN, all)).stdout;
  const waiting = [...CASES.entries()];
  const work = async () => {
    for (let own = waiting.shift(); own; own = waiting.shift()) {
      const [at, [label, changes]] = own;
      const file = join(folder, `guide-${at}.fcad`);
      writeFileSync(file, fcadSource(planOf(changes)));
      await run("fmt", "--check", file);
      assert.match(await run("test", file), /1 passed, 0 failed/, label);
      const answer = await run("check", "--ends", file);
      assert.doesNotMatch(answer, /^(?:warns|warning|fails|error)|with \d+ warning/m, label);
      assert.match(answer, /^ok, /m, label);
    }
  };
  try {
    await Promise.all(Array.from({ length: LANES }, work));
  } finally {
    rmSync(folder, { recursive: true });
  }
  passed(`command line: format, tests and range ends of ${CASES.length} files`);
}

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
  ".webp": "image/webp",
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

const VIEWPORTS = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "tablet", width: 1024, height: 768 },
  { name: "phone", width: 390, height: 664, isPhone: true },
  { name: "small-phone", width: 375, height: 667, isPhone: true },
];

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
  if (!engine) await page.route("**/feruscad_model.wasm.gz", (route) => route.abort());
  await before?.(page);
  await page.goto(ORIGIN + PATH);
  return { page, errors, close: () => context.close() };
}

const settled = (page, state = "ready") =>
  page.waitForSelector(`#results[data-build="${state}"]`, { state: "attached", timeout: WAIT_MS });

const modelShown = (page) =>
  page.waitForFunction(() => {
    const frame = document.getElementById("model-view");
    return frame.contentWindow.fcadViewer && frame.contentDocument.getElementById("axesSvg")?.childElementCount > 0;
  });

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

/** Clicks in the middle of the window, clear of the bar that a phone shows along the bottom */
async function choose(page, name, value) {
  const radio = page.locator(`#controls input[name="${name}"][value="${value}"]`);
  await radio.evaluate((own) => own.scrollIntoView({ block: "center" }));
  await radio.check({ force: true });
}

async function openDimensions(page) {
  if (!(await page.locator("#more").evaluate((own) => own.open))) await page.click("#more summary");
}

const FORBIDDEN_COPY = /\b(?:webassembly|wasm|web\s*worker|worker|codegen|cadmpeg|readback|blob:|srcdoc|IR|MVP|milestone|PR|pull request|engine|protocol|certified|physical testing|print-tested|guaranteed?s?|will print successfully|checked in [\d.]+ ?ms|\d+ ms)\b/;

function assertPublicCopy(text, label) {
  const found = new RegExp(FORBIDDEN_COPY.source, "i").exec(text.replace(/\b(?:ir|pr)\b/g, ""));
  assert.equal(found, null, `${label}: "${found?.[0]}" is no public copy`);
}

/** No label leaves the drawing, meets another one or lies on the guide */
async function assertDiagram(page, label) {
  const found = await page.locator("#plan svg").evaluate((root) => {
    const frame = root.getBoundingClientRect();
    const boxes = [...root.querySelectorAll("text")].map((own) => ({ words: own.textContent, box: own.getBoundingClientRect() }));
    const solids = [...root.querySelectorAll(".dg-plate, .dg-lip, .dg-cut, .dg-board")].map((own) => ({ words: own.getAttribute("class"), box: own.getBoundingClientRect() }));
    const meet = (a, b) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 1.5 && b.top < a.bottom - 1.5;
    const problems = [];
    boxes.forEach(({ words, box }, at) => {
      if (box.left < frame.left - 0.5 || box.right > frame.right + 0.5 || box.top < frame.top - 0.5 || box.bottom > frame.bottom + 0.5) problems.push(`"${words}" is cut off`);
      for (const other of [...boxes.slice(at + 1), ...solids]) if (meet(box, other.box)) problems.push(`"${words}" meets "${other.words}"`);
    });
    for (const { words, box } of solids) if (box.left < frame.left || box.right > frame.right || box.bottom > frame.bottom) problems.push(`${words} is cut off`);
    return problems;
  });
  assert.deepEqual(found, [], label);
}

const shownSize = (page, name) => page.locator(`#plan [data-size="${name}"]`).textContent();

async function assertFrame(page, viewport, label) {
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  assert.equal(wide, 0, `${label}: the page scrolls sideways`);
  assertPublicCopy(await page.evaluate(() => document.body.textContent), label);
  if (viewport.isPhone) {
    const small = await page.locator("#controls input:visible, .gen-downloads a, .gen-tabs-row button:visible").evaluateAll((all) =>
      all.map((own) => (own.closest("label") ?? own).getBoundingClientRect())
        .filter((box) => box.width > 0 && (box.height < 36 || box.width < 24)).length);
    assert.equal(small, 0, `${label}: small touch targets`);
  }
}

/** The views share one place, so only the one of the selected tab shows */
async function assertOneView(page, view, label) {
  const shown = await page.locator(".gen-panel").evaluateAll((all) =>
    all.filter((own) => getComputedStyle(own).visibility === "visible").map((own) => own.id));
  assert.deepEqual(shown, [`${view}-panel`], `${label}: views on screen`);
  assert.equal(await page.locator(".gen-tabs-row [aria-selected=true]").getAttribute("id"), `${view}-tab`, `${label}: selected tab`);
}

const pageChecks = [];
const check = (name, run) => pageChecks.push({ name, run });

for (const viewport of VIEWPORTS) {
  for (const colorScheme of ["light", "dark"]) {
    const label = `${viewport.name} ${colorScheme}`;
    const shot = async (page, name, options) => {
      if (SCREENSHOT_DIR) await page.screenshot({ path: join(SCREENSHOT_DIR, `${viewport.name}-${colorScheme}-${name}.png`), ...options });
    };
    check(`page on ${label}`, async () => {
      const { page, errors, close } = await openPage(viewport, { colorScheme });
      await page.waitForSelector("#plan svg [data-hole]");
      assert.equal(await page.locator("link[rel=canonical]").getAttribute("href"), `https://feruscad.com${PATH}`);
      assert.equal(await page.locator("#fit-word").textContent(), "Fits a 256 mm bed");
      assert.equal(await page.locator("#fit-size").textContent(), "117.3 × 52.65 × 24 mm");
      await assertDiagram(page, label);
      await assertOneView(page, "plan", label);
      await assertFrame(page, viewport, label);
      if (engine) await settled(page);
      if (viewport.isPhone) {
        await page.locator("#fit").evaluate((own) => own.scrollIntoView());
        await page.waitForSelector("#dock[hidden]", { state: "attached" });
      }
      await shot(page, "diagram");
      if (engine) {
        await page.click("#model-tab");
        await modelShown(page);
        await assertOneView(page, "model", label);
        await page.locator("#model-view").scrollIntoViewIfNeeded();
        await page.waitForTimeout(400);
        assert.ok(await colorsInModel(page) > 12, `${label}: the 3D view shows a model`);
        if (viewport.isPhone) await page.locator("#fit").evaluate((own) => own.scrollIntoView());
        await shot(page, "3d");
        await page.click("#checks-tab");
        await assertOneView(page, "checks", label);
        assert.equal(await page.locator(".check-badge").textContent(), "All checks passed");
        assert.match(await page.locator("#checks").innerText(), /117\.3 × 52\.65 × 24 mm/);
        await page.click("#check-details summary");
        assert.match(await page.locator("#check-log").innerText(), /drill-guide/);
        await assertFrame(page, viewport, `${label} with the log`);
        await page.click("#check-details summary");
        await shot(page, "checks");
        await page.click("#code-tab");
        await assertOneView(page, "code", label);
        assert.match(await page.locator("#code").innerText(), /fn build\(\) -> Result<Design>/);
        await page.click("#plan-tab");
      }
      await openDimensions(page);
      await assertFrame(page, viewport, `${label} with all fields`);
      await shot(page, "full", { fullPage: true });
      await choose(page, "mode", "sleeve");
      const stopPosition = () => page.locator(".dg-stop").evaluate((stop) => {
        const plate = document.querySelector(".dg-plate").getBoundingClientRect();
        return stop.getBoundingClientRect().x < plate.x + plate.width / 2 ? "left" : "right";
      });
      await choose(page, "corner", "right");
      assert.equal(await stopPosition(), "right");
      assert.match(await page.textContent("#plan"), /Drilling side/);
      assert.match(await page.textContent("#code"), /right stop.*drilling side/);
      if (SCREENSHOT_DIR) {
        if (engine) await settled(page);
        await page.locator("#fit").evaluate((own) => own.scrollIntoView());
        await page.waitForSelector("#dock[hidden]", { state: "attached" });
        await shot(page, "right-stop");
      }
      await choose(page, "corner", "left");
      assert.equal(await stopPosition(), "left");
      assert.match(await page.textContent("#code"), /left stop.*drilling side/);
      await page.check("#label");
      if (engine) await settled(page);
      await assertDiagram(page, `${label} with stop and sleeve`);
      await assertFrame(page, viewport, `${label} with stop and sleeve`);
      await page.evaluate(() => scrollTo(0, 0));
      await shot(page, "configured", { fullPage: true });
      if (viewport.isPhone) {
        await page.locator("#fit").evaluate((own) => own.scrollIntoView());
        await page.waitForSelector("#dock[hidden]", { state: "attached" });
      }
      await shot(page, "sleeve");
      if (engine && SCREENSHOT_DIR && viewport.name === "desktop") {
        await page.click("#model-tab");
        await modelShown(page);
        await page.locator("#model-view").scrollIntoViewIfNeeded();
        await page.waitForTimeout(400);
        await shot(page, "corner-3d");
        const box = await page.locator("#model-view").boundingBox();
        await page.mouse.move(box.x + 500, box.y + 345);
        await page.mouse.down();
        await page.mouse.move(box.x + 140, box.y + 115, { steps: 10 });
        await page.mouse.up();
        await page.mouse.move(box.x + 350, box.y + 225);
        for (let i = 0; i < 5; i++) await page.mouse.wheel(0, -220);
        await page.waitForTimeout(250);
        await shot(page, "engraving");
      }
      assert.deepEqual(errors, [], label);
      await close();
    });

    check(`diagram on ${label}`, async () => {
      const { page, errors, close } = await openPage(viewport, { colorScheme });
      await openDimensions(page);
      const fill = async (changes) => {
        for (const [id, text] of Object.entries(changes)) await page.fill(`#${id}`, text);
      };
      for (const unit of ["mm", "in"]) {
        await choose(page, "unit", unit);
        for (const id of ["knob", ...PULLS[unit], "custom"]) {
          const spacing = readLength(id, unit);
          await choose(page, "pull", id);
          assert.equal(await page.locator("#plan [data-hole]").count(), id === "knob" ? 1 : 2, `${label}: holes of ${id}`);
          if (spacing) assert.equal(await shownSize(page, "spacing"), lengthText(spacing, unit));
          await assertDiagram(page, `${label}: ${id} in ${unit}`);
          if (unit === "in" && id === "5" && SCREENSHOT_DIR) {
            if (engine) await settled(page);
            await shot(page, "inches", { fullPage: true });
          }
        }
      }
      await choose(page, "unit", "mm");
      await choose(page, "drill", "custom");
      for (const spacing of ["24", "224"]) {
        for (const offset of ["15", "120"]) {
          for (const [drill, thickness, lip, lipThickness] of [["3", "6", "6", "3"], ["10", "20", "30", "8"], ["3.33", "6.66", "30", "3"]]) {
            await fill({ spacing, offset, drill, thickness, "lip-depth": lip, "lip-thickness": lipThickness });
            assert.equal(await shownSize(page, "offset"), `${offset} mm`);
            assert.equal(await shownSize(page, "drill"), `${drill} mm`);
            await assertDiagram(page, `${label}: ${spacing} at ${offset} with ${drill}, ${thickness}, ${lip}`);
            await choose(page, "unit", "in");
            await assertDiagram(page, `${label}: ${spacing} at ${offset} with ${drill}, ${thickness}, ${lip} in inches`);
            await choose(page, "unit", "mm");
          }
        }
      }
      assert.deepEqual(errors, [], label);
      await close();
    });
  }
}

const DOWNLOADS = ["get-3mf", "get-step", "get-fcad"];
async function assertDownloads(page, isEnabled, label) {
  for (const id of DOWNLOADS) {
    assert.equal(await page.locator(`#${id}`).getAttribute("aria-disabled"), isEnabled ? null : "true", `${label}: ${id}`);
    assert.equal(Boolean(await page.locator(`#${id}`).getAttribute("href")), isEnabled, `${label}: ${id} link`);
  }
}

async function download(page, id) {
  const [file] = await Promise.all([page.waitForEvent("download"), page.click(`#${id}`)]);
  return { name: file.suggestedFilename(), bytes: readFileSync(await file.path()) };
}

/** The files on offer are the ones of the sizes and the code on screen */
async function assertFilesMatch(page, changes, name) {
  await settled(page);
  await assertDownloads(page, true, name);
  const plan = planOf(changes);
  const shown = await page.locator("#code").textContent();
  assert.equal(shown, fcadSource(plan), `${name}: the code has the sizes of the form`);
  const fcad = await download(page, "get-fcad");
  assert.equal(fcad.name, `${name}.fcad`);
  assert.equal(fcad.bytes.toString("utf8"), shown, `${name}: the file is the code on screen`);
  const threemf = await download(page, "get-3mf");
  assert.equal(threemf.name, `${name}.3mf`);
  const model = modelOf(threemf.bytes);
  assertHoles(model, plan, name);
  const step = await download(page, "get-step");
  assert.equal(step.name, `${name}.step`);
  assertStep(step.bytes);
  const rebuilt = buildInEngine(shown, name, plan.bed);
  assert.equal(modelOf(Buffer.from(rebuilt.threemfBytes)), model, `${name}: the .3mf holds the shape of the .fcad`);
  assert.ok(step.bytes.equals(Buffer.from(rebuilt.stepBytes)), `${name}: STEP matches the model`);
}

check("edits, units and problems", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  const problems = () => page.locator("#fit-problems li").allTextContents();
  const pressed = (name) => page.locator(`input[name="${name}"]:checked`).getAttribute("value");
  const presets = (id) => page.locator(`#${id} label`).allTextContents();
  const names = (id) => page.locator(`#${id} input`).evaluateAll((all) => all.map((own) => own.getAttribute("aria-label")));

  assert.deepEqual(await presets("pulls"), ["Knob", "64", "96", "128", "160", "192", "Custom"]);
  assert.deepEqual(await names("pulls"), ["Knob, 1 hole", "64 mm", "96 mm", "128 mm", "160 mm", "192 mm", "Custom"]);
  assert.deepEqual(await presets("drills"), ["4", "4.5", "5", "5.5", "6", "Custom"]);
  assert.equal(await page.locator("#drill-note").textContent(), "Hole prints at 5.3 mm for clearance");
  assert.equal(await page.locator("#pulls-note").isVisible(), false);

  const starter = await page.textContent("#code");
  await choose(page, "unit", "in");
  assert.equal(await page.textContent("#code"), starter);
  assert.match(await page.textContent("#prompt"), /Display units: in/);
  assert.ok((await page.textContent("#prompt")).includes(starter));
  assert.deepEqual(await presets("pulls"), ["Knob", "2-1/2", "3", "4", "5", "6", "Custom"]);
  assert.equal((await names("pulls"))[4], "5 in");
  assert.deepEqual(await presets("drills"), ["5/32", "11/64", "3/16", "7/32", "1/4", "Custom"]);
  assert.equal(await shownSize(page, "spacing"), "3.78 in", "a preset keeps its exact metric spacing");
  assert.equal(await page.inputValue("#offset"), "1.496");
  assert.equal(await pressed("drill"), "custom");
  assert.deepEqual([await shownSize(page, "offset"), await shownSize(page, "drill")], ["1.496 in", "0.197 in"]);
  assert.equal(await page.locator("#fit-size").textContent(), "4.618 × 2.073 × 0.945 in");
  assert.equal(await page.locator("#drill-note").textContent(), "Hole prints at 0.209 in for clearance");
  assert.match(await page.locator("#pulls-note").innerText(), /96 mm/);
  await choose(page, "unit", "mm");
  assert.equal(await page.textContent("#code"), starter);
  assert.equal(await pressed("pull"), "96");
  await choose(page, "pull", "128");
  await choose(page, "unit", "in");
  assert.match(await page.textContent("#pulls-note"), /128 mm/);
  assert.match(await page.textContent("#code"), /input spacing: Length = 128mm/);
  await choose(page, "pull", "5");
  const exact = await page.textContent("#code");
  assert.match(exact, /input spacing: Length = 127mm/);
  assert.match(await page.textContent("#pulls-note"), /127 mm/);
  await choose(page, "pull", "custom");
  await page.fill("#spacing", "5");
  assert.equal(await page.textContent("#code"), exact);
  await page.fill("#offset", "2 1/4");
  assert.equal(await shownSize(page, "offset"), "2-1/4 in");
  await choose(page, "unit", "mm");
  assert.equal(await page.inputValue("#offset"), "57.15");
  assert.equal(await pressed("drill"), "5");
  await choose(page, "drill", "4.5");
  await choose(page, "unit", "in");
  assert.equal(await pressed("drill"), "custom", "an exact size stays, also when no button has it");
  assert.equal(await page.inputValue("#drill"), "0.177");
  await choose(page, "unit", "mm");
  assert.equal(await pressed("drill"), "4.5");

  await openDimensions(page);
  assert.equal(await page.locator("#plan .dg-notch").count(), 1);
  assert.match(await page.locator("#plan").textContent(), /Center notch/);
  await page.uncheck("#notch");
  assert.equal(await page.locator("#plan .dg-notch").count(), 0);
  assert.match(await page.locator("#code").textContent(), /center_notch: Bool = false/);
  await page.check("#notch");

  await choose(page, "pull", "custom");
  assert.equal(await page.inputValue("#spacing"), "127");
  await page.fill("#spacing", "300");
  assert.deepEqual(await problems(), ["Hole spacing is 300 mm. It can be 24 to 224 mm."]);
  assert.equal(await page.locator("#spacing").getAttribute("aria-invalid"), "true");
  assert.equal(await page.locator("#fit-word").textContent(), "Check the sizes");
  assert.equal(await page.locator("#plan-panel").getAttribute("data-stale"), "true");
  assert.doesNotMatch(await page.locator("#code").textContent(), /fn build/);
  assert.match(await page.textContent("#prompt"), /300 mm apart[\s\S]*starter\.fcad/);
  assert.doesNotMatch(await page.textContent("#prompt"), /fn build/);
  await assertDownloads(page, false, "out of range");
  await page.fill("#spacing", "100");
  assert.deepEqual(await problems(), []);
  assert.equal(await page.locator("#spacing").getAttribute("aria-invalid"), null);

  await page.fill("#offset", "38");
  await choose(page, "bed", "180");
  await choose(page, "pull", "192");
  assert.equal(await page.locator("#fit-word").textContent(), "Too large for a 180 mm bed");
  assert.match((await problems())[0], /^The guide is 212\.8 mm wide and does not fit a 180 × 180 mm bed, even diagonally\. With this edge offset, the longest spacing that fits is 181 mm\.$/);
  await assertDownloads(page, false, "too large");
  await assertDiagram(page, "too large");
  await choose(page, "pull", "160");
  assert.equal(await page.locator("#fit-word").textContent(), "Fits a 180 mm bed diagonally");
  assert.equal(await page.locator("#fit-notes li").count(), 0);
  await choose(page, "bed", "256");
  assert.equal(await page.locator("#fit-word").textContent(), "Fits a 256 mm bed");
  assert.equal(await page.locator("#fit-notes li").count(), 0);
  assert.deepEqual(errors, []);
  await close();
});

check("sleeve shoulder, stop clearance and label space", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[2]);
  await choose(page, "mode", "sleeve");
  assert.match(await page.innerText("#seat-note"), /Seat Ø10.2 mm/);
  await page.fill("#seat-fit", "+0.3");
  assert.equal(await shownSize(page, "seat"), "Seat Ø10.3 mm");
  await page.fill("#outer", "7");
  assert.equal(await shownSize(page, "seat"), "Seat Ø7.3 mm");
  await page.fill("#seat-fit", "+0.29");
  await assertDownloads(page, false, "thin shoulder");
  assert.match(await page.innerText("#fit-problems"), /1 mm shoulder/);
  await page.fill("#outer", "18");
  await page.fill("#seat-fit", "0.2");
  await choose(page, "corner", "right");
  await page.fill("#side-offset", "13.09");
  assert.match(await page.innerText("#fit-problems"), /leave 4 mm/);
  await page.fill("#side-offset", "20");
  await page.fill("#seat-depth", "9");
  assert.match(await page.innerText("#fit-problems"), /2 mm under the sleeve/);
  assert.match(await page.textContent("#prompt"), /18 mm OD, 0.2 mm added to the diameter, 9 mm seat depth[\s\S]*starter\.fcad/);
  await page.fill("#seat-depth", "5");
  await page.fill("#offset", "15");
  await choose(page, "pull", "custom");
  await page.fill("#spacing", "24");
  await openDimensions(page);
  await page.check("#label");
  assert.match(await page.innerText("#fit-notes"), /without one/);
  assert.doesNotMatch(await page.textContent("#code"), /fn engraved/);
  if (engine) await settled(page);
  await assertDiagram(page, "short guide");
  await page.fill("#offset", "120");
  await page.fill("#spacing", "224");
  await choose(page, "corner", "both");
  await page.fill("#side-offset", "120");
  await choose(page, "unit", "in");
  await assertDiagram(page, "long guide");
  await assertFrame(page, VIEWPORTS[2], "long guide");
  assert.deepEqual(errors, []);
  await close();
});

if (engine) check("corner stops, live prompt, sleeves and engraved downloads", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  const verify = async (changes) => {
    const name = fileName(planOf(changes));
    await assertFilesMatch(page, changes, name);
    assert.equal(await page.textContent(".check-badge"), "All checks passed");
    const prompt = await page.textContent("#prompt");
    assert.ok(prompt.includes(`2. Save the current model below as ${name}.fcad and edit it:`));
    assert.ok(prompt.includes(await page.textContent("#code")));
    assert.ok(prompt.includes(`feruscad test ${name}.fcad`));
    assert.doesNotMatch(prompt, /starter\.fcad/);
  };
  await settled(page);
  await page.evaluate(() => {
    window.revoked = [];
    const revoke = URL.revokeObjectURL.bind(URL);
    URL.revokeObjectURL = (url) => { window.revoked.push(url); revoke(url); };
  });
  const oldStep = await page.getAttribute("#get-step", "href");
  await choose(page, "bed", "180");
  await verify({ bed: "180" });
  assert.ok(await page.evaluate((url) => window.revoked.includes(url), oldStep));
  await choose(page, "pull", "128");
  await choose(page, "corner", "both");
  assert.equal(await page.innerText("#fit-word"), "Fits a 180 mm bed diagonally");
  assert.equal(await page.locator(".dg-stop").count(), 2);
  assert.equal(await shownSize(page, "side-offset"), "32 mm");
  assert.equal(await page.innerText("#stop-note"), "192 mm between stops. No extra clearance is included.");
  await verify({ bed: "180", pull: "128", corner: "both" });
  await choose(page, "mode", "sleeve");
  assert.equal(await page.innerText("#fit-word"), "Too large for a 180 mm bed");
  assert.match(await page.innerText("#fit-problems"), /Reduce the side offset or remove a corner stop/);
  assert.doesNotMatch(await page.innerText("#fit-problems"), /longest spacing/);
  await assertDownloads(page, false, "too wide with sleeve");
  assert.match(await page.textContent("#prompt"), /Corner stop: both[\s\S]*starter\.fcad/);
  await page.fill("#side-offset", "25");
  await page.fill("#outer", "12");
  await page.fill("#seat-fit", "-0.15");
  await page.fill("#seat-depth", "7");
  const custom = { bed: "180", pull: "128", corner: "both", sideOffset: typed("25"), mode: "sleeve",
    outer: typed("12"), seatFit: fit("-0.15"), seatDepth: typed("7") };
  await verify(custom);
  assert.equal(await shownSize(page, "seat"), "Seat Ø11.85 mm");
  assert.equal(await shownSize(page, "seat-depth"), "7 mm deep");
  await openDimensions(page);
  await page.check("#label");
  await verify({ ...custom, hasLabel: true });
  assert.equal(await page.getAttribute("#imprint", "aria-label"), "128×38  5 mm");
  assert.equal(await page.isVisible("#imprint"), true);
  assert.match(await page.textContent("#prompt"), /128×38  5/);
  assert.match(await page.textContent("#prompt"), /Update or remove the recessed label/);
  const source = await page.textContent("#code");
  await choose(page, "unit", "in");
  assert.equal(await page.textContent("#code"), source);
  await choose(page, "unit", "mm");
  assert.equal(await page.textContent("#code"), source);
  await page.uncheck("#label");
  assert.equal(await page.isVisible("#imprint"), false);
  await verify(custom);
  await choose(page, "mode", "plain");
  await choose(page, "unit", "in");
  await choose(page, "pull", "5");
  await verify({ unit: "in", pull: "5", bed: "180", corner: "both", sideOffset: typed("25 mm") });
  assert.deepEqual(errors, []);
  await close();
});

if (engine) check("files of every preset", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  await assertFilesMatch(page, {}, "pull-drill-guide-96mm-offset-38mm");
  await choose(page, "pull", "knob");
  await assertDownloads(page, false, "while it rebuilds");
  await assertFilesMatch(page, { pull: "knob" }, "pull-drill-guide-knob-offset-38mm");
  for (const pull of ["64", "128", "160", "192"]) {
    await choose(page, "pull", pull);
    await assertFilesMatch(page, { pull }, `pull-drill-guide-${pull}mm-offset-38mm`);
  }
  await choose(page, "pull", "custom");
  await page.fill("#spacing", "101.6");
  await page.fill("#offset", "50.5");
  await openDimensions(page);
  await page.uncheck("#notch");
  const custom = { pull: "custom", spacing: typed("101.6"), offset: typed("50.5"), hasNotch: false };
  await assertFilesMatch(page, custom, "pull-drill-guide-101.6mm-offset-50.5mm");
  await choose(page, "bed", "180");
  await choose(page, "pull", "160");
  await assertFilesMatch(page, { ...custom, pull: "160", bed: "180", offset: typed("50.5") }, "pull-drill-guide-160mm-offset-50.5mm");
  await page.reload();
  await choose(page, "unit", "in");
  await assertFilesMatch(page, { unit: "in" }, "pull-drill-guide-96mm-offset-38mm");
  assert.equal(await page.locator(".check-part-dims").first().textContent(), await page.locator("#fit-size").textContent());
  // many edits in a row end with the files of the last one
  for (const offset of ["2", "2.1", "2.2", "2.25"]) {
    await page.fill("#offset", offset);
    await page.waitForTimeout(140);
  }
  await assertFilesMatch(page, { unit: "in", offset: typedEntry("2.25", "in") }, "pull-drill-guide-96mm-offset-57.15mm");
  await page.fill("#offset", "9");
  await settled(page, "blocked");
  await assertDownloads(page, false, "blocked");
  await page.fill("#offset", "2.25");
  await assertFilesMatch(page, { unit: "in", offset: typedEntry("2.25", "in") }, "pull-drill-guide-96mm-offset-57.15mm");
  assert.deepEqual(errors, []);
  await close();
});

check("failed load and retry", async () => {
  let isOffline = true;
  const { page, close } = await openPage(VIEWPORTS[2], {
    before: (own) => own.route("**/feruscad_model.wasm.gz", (route) => (isOffline ? route.abort() : route.fallback())),
  });
  await settled(page, "failed");
  await assertDownloads(page, false, "offline");
  await choose(page, "corner", "right");
  await settled(page, "failed");
  assert.ok((await page.textContent("#prompt")).includes(await page.textContent("#code")));
  assert.match(await page.textContent("#prompt"), /Corner stop: right/);
  assert.equal(await page.locator("#build-status").innerText(), "Update failed");
  assertPublicCopy(await page.locator("#results").innerText(), "offline");
  assert.deepEqual(await page.locator("#fit-problems li").allTextContents(), ["The guide could not be built. Check your connection, then try again or reload the page."]);
  if (engine) {
    isOffline = false;
    await page.click("#retry");
    await settled(page);
    await assertDownloads(page, true, "after a retry");
  }
  await close();
});

for (const viewport of [VIEWPORTS[0], VIEWPORTS[2]]) {
  check(`starter and agent prompt on ${viewport.name}`, async () => {
    const { page, errors, close } = await openPage(viewport);
    await page.waitForFunction(() => document.getElementById("code").textContent.includes("fn build"));
    await assertStarter(page, "drill-guide");
    await assertAgentPrompt(page, "drill-guide", viewport.name);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
    assert.deepEqual(errors, []);
    await close();
  });
}

check("dock and tabs", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[2]);
  await page.waitForSelector("#dock:not([hidden])");
  assert.match(await page.locator("#dock").innerText(), /Fits a 256 mm bed/);
  assert.equal(await page.locator("#dock-arrow").textContent(), "↓", "the diagram is further down");
  await page.focus("#offset");
  assert.equal(await page.isVisible("#dock"), false);
  assert.equal(await page.getAttribute("#dock", "hidden"), null);
  await page.locator("#offset").blur();
  assert.equal(await page.isVisible("#dock"), true);
  await page.locator(".gen-guide").evaluate((own) => own.scrollIntoView());
  await page.waitForFunction(() => document.getElementById("dock-arrow").textContent === "↑");
  await page.evaluate(() => scrollTo(0, 0));
  await page.waitForSelector("#dock:not([hidden])");
  await page.click("#dock");
  await page.waitForSelector("#dock[hidden]", { state: "attached" });
  await page.locator("#plan-tab").focus();
  await page.keyboard.press("ArrowRight");
  assert.equal(await page.locator("#model-tab").getAttribute("aria-selected"), "true");
  await page.click("#code-tab");
  await page.locator(".gen-guide").evaluate((own) => own.scrollIntoView());
  await page.waitForSelector("#dock:not([hidden])");
  await page.click("#dock");
  await assertOneView(page, "plan", "the dock link shows what it names");
  assert.deepEqual(errors, []);
  await close();
});

try {
  const waiting = [...pageChecks];
  const failures = [];
  await Promise.all(Array.from({ length: LANES }, async () => {
    for (let own = waiting.shift(); own; own = waiting.shift()) {
      try {
        await own.run();
        passed(own.name);
      } catch (error) {
        failures.push(own.name);
        console.error(`FAILED ${own.name}\n${error.stack}`);
      }
    }
  }));
  if (failures.length > 0) process.exitCode = 1;
  else console.log(engine ? "drill guide: all passed" : "drill guide: passed without demos/feruscad_model.wasm.gz, so no model was built");
} finally {
  await browser.close();
  server.close();
}
