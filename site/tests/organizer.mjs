// Verify the drawer organizer: layout, fit problems, generated .fcad, and the page in a browser
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { homedir, tmpdir } from "node:os";
import { extname, join, normalize, resolve } from "node:path";
import { gunzipSync } from "node:zlib";

import { loadModelWasm } from "../demos/model-worker.js";
import { assertAgentPrompt, assertStarter } from "./agent-prompt.mjs";
import { readChecks } from "../tools/organizer/checks.js";
import { BEDS, LIMITS, MAX_OBJECTS, PRESETS, cleanName, parseConfig, units } from "../tools/organizer/config.js";
import { fcadSource } from "../tools/organizer/fcad.js";
import { GRID_HEIGHT_STEP, GRID_PITCH, planLayout } from "../tools/organizer/layout.js";

const SITE_DIR = resolve("site");
const ENGINE = join(SITE_DIR, "demos", "feruscad_model.wasm.gz");
const SCREENSHOT_DIR = process.env.SCREENSHOT_DIR ? resolve(process.env.SCREENSHOT_DIR) : "";
if (SCREENSHOT_DIR) mkdirSync(SCREENSHOT_DIR, { recursive: true });
const hasEngine = existsSync(ENGINE);

const passed = (name) => console.log(`ok ${name}`);

/* ---- layout */

const object = (name, length, width, height, quantity = 1, canTurn = true) => ({ name, length, width, height, quantity, canTurn });

function rawOf({ drawer = [250, 230, 50], tray = {}, mode = "exact", bed = { id: "x1c" }, objects }) {
  const [width, depth, height] = drawer;
  return {
    drawer: { width, depth, height },
    tray: { wall: 1.6, floor: 1.6, clearance: 2, heightMode: "auto", height: 40, ...tray },
    mode,
    bed: typeof bed === "string" ? { id: bed } : bed,
    objects: objects.map((row, index) => ({ id: index + 1, ...row })),
  };
}

function layOut(options) {
  const parsed = parseConfig(options.objects[0]?.id ? options : rawOf(options));
  assert.ok(parsed.ok, JSON.stringify(parsed.problems));
  return { config: parsed.config, layout: planLayout(parsed.config) };
}

const presetRaw = (preset, bed = "x1c") =>
  ({ ...structuredClone(preset), bed: { id: bed }, objects: preset.objects.map((row, index) => ({ ...row, id: index + 1 })) });

const apart = (a, b, gap) =>
  a.left + a.width + gap <= b.left || b.left + b.width + gap <= a.left || a.front + a.depth + gap <= b.front || b.front + b.depth + gap <= a.front;

/** What has to hold for every plan, whatever goes in */
function assertSoundPlan({ config, layout }, label) {
  const { plan } = layout;
  const { drawer, wall, clearance, bed } = config;
  const counts = new Map();
  for (const [at, part] of plan.parts.entries()) {
    assert.ok(part.left >= 0 && part.front >= 0, `${label}: ${part.name} starts outside of the drawer`);
    assert.ok(part.left + part.width <= drawer.width && part.front + part.depth <= drawer.depth, `${label}: ${part.name} leaves the drawer`);
    const [x, y] = part.isTurned ? [part.depth, part.width] : [part.width, part.depth];
    assert.ok(x <= bed.width && y <= bed.depth, `${label}: ${part.name} is larger than the bed`);
    for (const other of plan.parts.slice(at + 1)) assert.ok(apart(part, other, 50), `${label}: ${part.name} meets ${other.name}`);
    for (const [i, pocket] of part.pockets.entries()) {
      assert.ok(
        pocket.left - part.left >= wall && pocket.front - part.front >= wall
          && part.left + part.width - pocket.left - pocket.width >= wall
          && part.front + part.depth - pocket.front - pocket.depth >= wall,
        `${label}: ${part.name} has an outer wall under ${wall}`,
      );
      for (const other of part.pockets.slice(i + 1)) assert.ok(apart(pocket, other, wall), `${label}: a divider of ${part.name} is too thin`);
      assert.ok(plan.corner * 2 < Math.min(pocket.width, pocket.depth), `${label}: the corners take the whole compartment`);
      const own = pocket.object;
      if (!own) continue;
      counts.set(own.id, (counts.get(own.id) ?? 0) + 1);
      const holds = (length, width) => pocket.width >= length + clearance && pocket.depth >= width + clearance;
      assert.ok(holds(own.length, own.width) || (own.canTurn && holds(own.width, own.length)), `${label}: ${own.name} has too little room`);
    }
  }
  assert.ok(plan.height <= Math.min(drawer.height, bed.height), `${label}: the trays are too high`);
  if (layout.fits) {
    for (const own of config.objects) assert.equal(counts.get(own.id), own.quantity, `${label}: compartments of ${own.name}`);
  }
  // a square object clears the rounded corner
  const reach = plan.corner - clearance / 2;
  assert.ok(reach <= 0 || Math.SQRT2 * reach <= plan.corner + 1e-6, `${label}: square objects foul the corners`);
}

for (const preset of PRESETS) {
  for (const bed of BEDS) {
    const made = layOut(presetRaw(preset, bed.id));
    assertSoundPlan(made, `${preset.id} on ${bed.id}`);
    if (bed.id === "x1c") assert.ok(made.layout.fits, `${preset.id} fits the default printer`);
  }
}
passed("presets");

{
  const made = layOut(presetRaw(PRESETS[0]));
  const { plan } = made.layout;
  assert.equal(plan.parts.length, 1);
  assert.deepEqual([plan.parts[0].width, plan.parts[0].depth, plan.height], [units(249), units(229), units(26.6)]);
  const sizes = (name) => plan.parts[0].pockets.filter((own) => own.object?.name === name)
    .map((own) => [Math.max(own.width, own.depth), Math.min(own.width, own.depth)]);
  assert.deepEqual(sizes("Pens and pencils"), [[units(182), units(62)]]);
  assert.deepEqual(sizes("USB drives"), Array(3).fill([units(62), units(22)]));
  assert.deepEqual(sizes("Sticky notes"), Array(2).fill([units(78), units(78)]));
  assert.deepEqual(planLayout(made.config), made.layout, "the same input gives the same layout");
}
passed("exact compartments, quantities and repeatability");

{
  // two slots of 52 mm and three walls of 2 mm take 110 mm, and the gaps 1 mm
  const objects = [object("Block", 50, 50, 10, 2, false)];
  const tray = { wall: 2, clearance: 2 };
  const tight = layOut({ drawer: [111, 60, 30], tray, objects });
  assert.ok(tight.layout.fits);
  const [a, b] = tight.layout.plan.parts[0].pockets.filter((own) => own.object);
  assert.equal(Math.abs(a.left - b.left), units(54), "one divider lies between two compartments");
  const over = layOut({ drawer: [110.99, 60, 30], tray, objects });
  assert.equal(over.layout.fits, false);
  assert.match(over.layout.problems[0].message, /^1 of 2 objects did not fit: Block\. A drawer with 0\.01 mm more width or /);
}
passed("walls, clearance and gap add up to a hundredth of a millimeter");

{
  const long = (canTurn) => layOut({ drawer: [100, 220, 40], objects: [object("Ruler", 200, 30, 5, 1, canTurn)] }).layout;
  const turned = long(true);
  assert.ok(turned.fits);
  const pocket = turned.plan.parts[0].pockets.find((own) => own.object);
  assert.deepEqual([pocket.width, pocket.depth], [units(32), units(202)]);
  const fixed = long(false);
  assert.equal(fixed.problems[0].code, "object-over-drawer");
  assert.match(fixed.problems[0].message, /205\.2 × 35\.2 mm with walls, 106\.2 mm too wide .* without turning it\.$/);
}
passed("rotation");

{
  const made = layOut(presetRaw(PRESETS[1]));
  assertSoundPlan(made, "grid");
  const { plan } = made.layout;
  assert.equal(plan.height % GRID_HEIGHT_STEP, 0);
  assert.equal(plan.height, units(42));
  const shapes = new Set();
  for (const bin of plan.parts) {
    assert.equal(bin.width, bin.cells.across * units(42) - units(0.5), `${bin.name} width`);
    assert.equal(bin.depth, bin.cells.back * units(42) - units(0.5), `${bin.name} depth`);
    assert.equal((bin.left - plan.grid.left) % GRID_PITCH, 0, `${bin.name} is off the grid`);
    assert.equal((bin.front - plan.grid.front) % GRID_PITCH, 0, `${bin.name} is off the grid`);
    shapes.add([bin.cells.across, bin.cells.back].sort().join("×"));
  }
  assert.ok(shapes.size >= 4, `bins have unequal footprints, got ${[...shapes]}`);
  const single = layOut({ mode: "grid", drawer: [42, 42, 20], objects: [object("Coin", 25, 25, 3)] }).layout;
  assert.ok(single.fits);
  assert.deepEqual([single.plan.parts[0].width, single.plan.height], [units(41.5), units(7)]);
  assert.deepEqual(single.notes.map((own) => own.message), ["Loose flat-bottomed bins on a 42 mm grid. They do not lock into a Gridfinity baseplate."]);
  const tiny = layOut({ mode: "grid", drawer: [41, 100, 20], objects: [object("Coin", 25, 25, 3)] }).layout;
  assert.match(tiny.problems[0].message, /^One grid unit needs 41\.5 mm each way/);
}
passed("42 mm grid, 41.5 mm bins and 7 mm height steps");

{
  const { layout } = layOut({ drawer: [250, 230, 60], objects: [object("Vase", 60, 60, 70)] });
  assert.equal(layout.problems[0].message, "“Vase” is 70 mm tall. With the 1.6 mm floor it needs 71.6 mm, which is 11.6 mm more than the 60 mm drawer height.");
}
{
  const { problems } = layOut({ drawer: [250, 230, 22], objects: [object("Notes", 76, 76, 25), object("Clips", 45, 35, 24), object("Pen", 50, 10, 9)] }).layout;
  assert.deepEqual(problems, [{
    code: "object-too-tall",
    objects: [1, 2],
    message: "“Notes” (25 mm) and “Clips” (24 mm) are too tall. With the 1.6 mm floor the tallest needs 26.6 mm, which is 4.6 mm more than the 22 mm drawer height.",
  }]);
}
{
  const { layout } = layOut({ objects: [object("Ruler", 310, 30, 3)] });
  assert.equal(layout.problems[0].code, "object-over-drawer");
  assert.match(layout.problems[0].message, /315\.2 × 35\.2 mm with walls, 66\.2 mm too wide .*249 × 229 mm of room in this drawer, even turned 90°/);
}
{
  const { layout } = layOut({ drawer: [250, 300, 50], objects: [object("Board", 260, 260, 10)] });
  assert.match(layout.problems[0].message, /16\.2 mm too wide/);
}
{
  const { layout } = layOut({ drawer: [400, 300, 50], bed: "a1-mini", objects: [object("Ruler", 200, 30, 3), object("Pen", 100, 15, 10)] });
  assert.deepEqual(layout.problems.map((own) => own.code), ["object-over-bed"]);
  assert.match(layout.problems[0].message, /“Ruler”.*205\.2 × 35\.2 mm with walls, 25\.2 mm too wide for the 180 × 180 mm bed \(Bambu Lab A1 Mini\)/);
}
{
  const { config, layout } = layOut({ objects: [...PRESETS[0].objects, object("Tape", 80, 80, 20, 4)] });
  assert.deepEqual(layout.problems.map((own) => own.code), ["overflow"]);
  const { message } = layout.problems[0];
  assert.match(message, /^2 of 13 objects did not fit: .* cm² short\. A drawer with [\d.]+ mm more width or [\d.]+ mm more depth would hold everything\.$/);
  const [, wider, deeper] = /with ([\d.]+) mm more width or ([\d.]+) mm more depth/.exec(message);
  for (const [side, extra] of [["width", wider], ["depth", deeper]]) {
    const grown = { ...config, drawer: { ...config.drawer, [side]: config.drawer[side] + units(Number(extra)) } };
    assert.ok(planLayout(grown).fits, `${extra} mm more ${side} is enough`);
  }
}
{
  const custom = (height) => layOut({ tray: { heightMode: "custom", height }, objects: [object("Box", 40, 40, 30)] }).layout;
  assert.match(custom(60).problems[0].message, /^The tray height is 60 mm, which is 10 mm more than the 50 mm drawer height\.$/);
  const flat = (height) => layOut({ tray: { floor: 6, heightMode: "custom", height }, objects: [object("Card", 40, 40, 1)] }).layout;
  assert.ok(flat(7).fits, "the least height that the message names is accepted");
  assert.equal(flat(6.99).problems[0].message, "The tray height is 6.99 mm. With the 6 mm floor it needs at least 7 mm.");
  const low = custom(20);
  assert.ok(low.fits, "an object may stand above the rim while it clears the drawer");
  assert.match(low.notes[0].message, /^“Box” stands up to 11\.6 mm above the 20 mm rim/);
}
{
  const made = layOut({ drawer: [480, 390, 60], bed: "a1-mini", objects: [object("Pen", 150, 15, 12, 6), object("Card", 90, 60, 30, 3)] });
  assertSoundPlan(made, "split");
  assert.ok(made.layout.fits);
  assert.equal(made.layout.plan.parts.length, 9);
  assert.match(made.layout.notes[0].message, /^Split into 9 trays: the organizer is 479 mm wide and 389 mm deep, larger than the 180 × 180 mm bed/);
  const strips = layOut({ drawer: [700, 60, 30], objects: [object("Strip", 240, 30, 10, 2, false)] });
  assertSoundPlan(strips, "two long strips");
  assert.ok(strips.layout.fits, "two trays may both be longer than an even share");
  assert.deepEqual(strips.layout.plan.parts.map((part) => part.width), [units(245.2), units(245.2), units(207.6)]);
  const odd = layOut({ drawer: [541.99, 100, 50], bed: "a1-mini", objects: [object("Clip", 40, 40, 10)] });
  assertSoundPlan(odd, "an uneven share");
  assert.deepEqual(odd.layout.plan.parts.map((part) => part.width), [units(180), units(180), units(179.99)]);
  for (const bed of ["a1-mini", "ender-3", "mk4s", "x1c", "large-300"]) {
    const { notes } = layOut({ drawer: [541.99, 100, 50], bed, objects: [object("Clip", 40, 40, 10)] }).layout;
    assert.ok(notes.every((own) => own.code !== "arrange"), `${bed} lays out plates natively`);
  }
  const large = layOut({ drawer: [290, 200, 60], bed: "large-300", objects: [object("Card", 90, 60, 30)] }).layout;
  assert.equal(large.plan.parts.length, 1, "a 290 mm drawer fits one tray on a 300 mm bed");
  const turned = layOut({ drawer: [200, 245, 40], bed: "mk4s", objects: [object("Ruler", 30, 238, 5, 1, false)] });
  assertSoundPlan(turned, "turned tray");
  assert.ok(turned.layout.fits && turned.layout.plan.parts[0].isTurned, "a tray may lie turned on a bed that is not square");
}
{
  const { problems } = layOut({ drawer: [100, 100, 40], objects: [object("Vase", 60, 60, 70), object("Box", 70, 70, 20)] }).layout;
  assert.deepEqual(problems.map((own) => own.code), ["object-too-tall", "overflow"]);
  assert.match(problems[1].message, /would have room for them\.$/, "a wider drawer is no help for a tall object");
}
passed("fit problems in millimeters");

{
  const raw = rawOf({ drawer: ["", "9", "50"], tray: { wall: "0.1" }, objects: [object("Pen", "12,5", "-3", 10, "1.5")] });
  const { ok, problems } = parseConfig(raw);
  assert.equal(ok, false);
  assert.deepEqual(problems.map((own) => own.field), ["drawer-width", "drawer-depth", "tray-wall", "object-1-width", "object-1-quantity"]);
  assert.equal(problems[1].message, "Drawer depth is 9 mm, 31 mm below the 40 to 1200 mm range.");
  assert.equal(parseConfig(rawOf({ objects: [] })).problems[0].message, "Add at least one object.");
  const many = parseConfig(rawOf({ objects: [object("a", 5, 5, 5, 99), object("b", 5, 5, 5, 30)] }));
  assert.equal(many.problems[0].message, `The list has 129 objects, 9 more than the limit of ${MAX_OBJECTS}.`);
  assert.equal(cleanName(" a\n//\u200b b\u0000 ", "x"), "a // b");
  assert.equal(cleanName("\n", "Object 2"), "Object 2");
}
passed("input that is no size");

/* ---- the same rules for many made-up drawers, and the engine's own checks for some of them */

function randomFrom(seed) {
  let state = seed;
  return (least, most, step = 1) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    const steps = Math.floor((most - least) / step);
    return Number((least + Math.floor((state / 2 ** 32) * (steps + 1)) * step).toFixed(2));
  };
}

const engine = hasEngine ? await loadModelWasm(gunzipSync(readFileSync(ENGINE))) : null;

function modelOf(threemf) {
  const folder = mkdtempSync(join(tmpdir(), "organizer-"));
  try {
    const file = join(folder, "model.3mf");
    writeFileSync(file, threemf);
    execFileSync("unzip", ["-tq", file]);
    return execFileSync("unzip", ["-p", file, "3D/3dmodel.model"], { encoding: "utf8", maxBuffer: 1 << 28 });
  } finally {
    rmSync(folder, { recursive: true });
  }
}

function assertCleanBuild(plan, label) {
  const source = fcadSource(plan);
  const bedMm = [plan.bed.width / 100, plan.bed.depth / 100, plan.bed.height / 100];
  const preview = engine.preview({ name: "drawer-organizer", bed_mm: bedMm }, source);
  assert.ok(preview.ok, `${label}: ${preview.summary.errors}\n${source}`);
  const { ok, summary, threemfBytes } = engine.finish(preview.build);
  assert.ok(ok, `${label}: ${summary.check_text}`);
  assert.match(summary.check_text, /^printer with custom bed:/, label);
  assert.deepEqual(summary.warnings, [], `${label}: warnings\n${source}`);
  assert.doesNotMatch(summary.check_text, /^(?:warns|warning)/m, label);
  assert.equal(summary.parts.length, plan.parts.length, label);
  plan.parts.forEach((part, at) => {
    const [x, y, z] = summary.parts[at].bounds_mm.map((side) => Math.round(side * 100));
    assert.deepEqual([x, y, z], [part.width, part.depth, plan.height], `${label}: ${part.name} as built`);
  });
  const checks = readChecks(summary, plan);
  assert.deepEqual([checks.problems, checks.warnings], [[], []], label);
  assert.match(checks.facts[0], /fits the .* print area/, label);
  assert.ok(threemfBytes.length > 1000, label);
  return source;
}

{
  let fitting = 0;
  for (let seed = 1; seed <= 240; seed += 1) {
    const random = randomFrom(seed);
    const made = layOut({
      drawer: [random(60, 620, 0.5), random(60, 520, 0.5), random(20, 120)],
      tray: { wall: random(0.8, 4, 0.1), floor: random(0.6, 4, 0.1), clearance: random(0.4, 8, 0.1) },
      mode: random(0, 1) ? "grid" : "exact",
      bed: BEDS[random(0, BEDS.length - 1)].id,
      objects: Array.from({ length: random(1, 7) }, (_, i) =>
        object(`Thing ${i + 1}`, random(3, 190, 0.1), random(3, 90, 0.1), random(2, 60, 0.1), random(1, 6), random(0, 2) > 0)),
    });
    assertSoundPlan(made, `seed ${seed}`);
    assert.equal(made.layout.fits, !made.layout.problems, `seed ${seed}`);
    if (made.layout.fits) {
      fitting += 1;
      if (engine && fitting % 3 === 0) assertCleanBuild(made.layout.plan, `seed ${seed}`);
    }
  }
  assert.ok(fitting >= 40, `only ${fitting} of the made-up drawers fit`);
}
passed(engine ? "240 made-up drawers, a third of the fitting ones built" : "240 made-up drawers");

/* ---- the program */

function assertSpacing(source) {
  const lines = source.split("\n");
  const end = lines.findIndex((line) => line.startsWith("fn build"));
  assert.ok(end > 0);
  for (let i = 0; i < end; i += 1) {
    if (!lines[i].startsWith("///")) continue;
    assert.match(lines[i + 1], /^(?:input|let|struct) /, "a doc comment stands directly above its declaration");
    assert.equal(lines[i - 1], "", "one blank line stands before a documented declaration");
    assert.notEqual(lines[i - 2], "", "only one blank line stands before a documented declaration");
  }
}

{
  const { layout } = layOut(presetRaw(PRESETS[0], "mk4s"));
  const source = fcadSource(layout.plan);
  assertSpacing(source);
  assert.match(source, /fits_in\(tray_1, \(250mm, 210mm, 220mm\)\)\?/);
  assert.match(source, /fits_in\(tray_2, \(250mm, 210mm, 220mm\)\)\?/);
  assert.match(source, /\/\/ Scissors, 170 x 65 x 15 mm\n\s+Pocket\(left: [\d.]+mm, front: [\d.]+mm, width: (?:67mm, depth: 172mm|172mm, depth: 67mm)\),/);
  assert.doesNotMatch(source, /print:/);
}
if (engine) {
  for (const preset of PRESETS) {
    for (const bed of BEDS) {
      const { layout } = layOut(presetRaw(preset, bed.id));
      if (layout.fits) assertSpacing(assertCleanBuild(layout.plan, `${preset.id} on ${bed.id}`));
    }
  }
  const turned = layOut({
    drawer: [420, 245, 40],
    bed: "mk4s",
    objects: [object('Ruler — */ "24 cm" 🎉 {x} élan', 30, 238, 10, 1, false)],
  }).layout;
  assert.match(assertCleanBuild(turned.plan, "turned trays"), /on_bed: 90deg/);
  const { plan: crowd, notes } = layOut({ drawer: [1200, 1200, 60], bed: "a1-mini", objects: [object("Pen", 90, 60, 20)] }).layout;
  assert.ok(notes.some((own) => own.message === "48 of 49 trays have only spare compartments."));
  const refused = engine.finish(engine.preview({ name: "drawer-organizer", bed_mm: [180, 180, 180] }, fcadSource(crowd)).build);
  assert.equal(refused.ok, false);
  assert.deepEqual(readChecks(refused.summary, crowd).problems, ["This takes 49 print plates, and one file holds up to 36. Use a larger printer or a smaller drawer."]);
  const { wall, floor, clearance } = LIMITS;
  const ends = (end) => ({ wall: wall[end], floor: floor[end], clearance: clearance[end] });
  assertCleanBuild(layOut({ tray: ends("min"), objects: [object("Pin", 1, 1, 1, 5), object("Tile", 40, 30, 2, 4)] }).layout.plan, "thinnest");
  assertCleanBuild(layOut({ tray: ends("max"), objects: [object("Pin", 1, 1, 1, 2)] }).layout.plan, "thickest");
}
passed("generated .fcad");

if (process.env.FERUSCAD_BIN) {
  const folder = mkdtempSync(join(tmpdir(), "organizer-"));
  try {
    for (const preset of PRESETS) {
      const file = join(folder, `${preset.id}.fcad`);
      writeFileSync(file, fcadSource(layOut(presetRaw(preset, preset.id === "kitchen" ? "mk4s" : "x1c")).layout.plan));
      execFileSync(process.env.FERUSCAD_BIN, ["fmt", "--check", file]);
      execFileSync(process.env.FERUSCAD_BIN, ["test", file]);
      writeFileSync(file, readFileSync(file, "utf8").replace(/^(input height: Length = )[\d.]+mm( in [\d.]+mm\.\.=)([\d.]+mm)/m, "$1$3$2$3"));
      execFileSync(process.env.FERUSCAD_BIN, ["test", file]);
      const answer = execFileSync(process.env.FERUSCAD_BIN, ["check", "--ends", file], { encoding: "utf8" });
      assert.doesNotMatch(answer, /^warns|with \d+ warning/m, preset.id);
    }
  } finally {
    rmSync(folder, { recursive: true });
  }
  passed("command line: format, tests and range ends");
}

/* ---- the page */

const PAGE_FILES = ["index.html", "app.js", "layout.js", "config.js", "plan.js", "checks.js", "viewer.js", "fcad.js", "style.css"];
for (const name of PAGE_FILES) assert.ok(existsSync(join(SITE_DIR, "tools", "organizer", name)), `site/tools/organizer/${name}`);
assert.match(readFileSync(join(SITE_DIR, "sitemap.xml"), "utf8"), /<loc>https:\/\/feruscad\.com\/tools\/organizer\/<\/loc>/);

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
const PAGES_AT_ONCE = 5;

const VIEWPORTS = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "laptop", width: 1024, height: 768 },
  { name: "phone", width: 390, height: 844, isPhone: true },
  { name: "phone-with-bars", width: 390, height: 664, isPhone: true },
  { name: "small-phone", width: 375, height: 667, isPhone: true },
];

async function openPage({ width, height, isPhone = false }, { colorScheme = "light", path = "/tools/organizer/", before } = {}) {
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
  await before?.(page);
  await page.goto(ORIGIN + path);
  return { page, errors, close: () => context.close() };
}

const settled = (page, state = "ready") =>
  page.waitForSelector(`#results[data-build="${state}"]`, { state: "attached", timeout: WAIT_MS });

const modelShown = (page) =>
  page.waitForFunction(() => {
    const frame = document.getElementById("model-view");
    return frame.contentWindow.fcadViewer && frame.contentDocument.getElementById("axesSvg")?.childElementCount > 0;
  });

/** The camera of the viewer, or null until somebody turns the model */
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

async function download(page, id) {
  const [file] = await Promise.all([page.waitForEvent("download"), page.click(`#${id}`)]);
  return { name: file.suggestedFilename(), bytes: readFileSync(await file.path()) };
}

const DOWNLOADS = ["get-3mf", "get-fcad"];
async function assertDownloads(page, isEnabled, label) {
  for (const id of DOWNLOADS) {
    assert.equal(await page.locator(`#${id}`).getAttribute("aria-disabled"), isEnabled ? null : "true", `${label}: ${id}`);
    assert.equal(Boolean(await page.locator(`#${id}`).getAttribute("href")), isEnabled, `${label}: ${id} link`);
  }
}

/** The files on offer are the ones of the layout and the code on screen */
async function assertFilesMatch(page, label) {
  await assertDownloads(page, true, label);
  const shown = await page.locator("#code").textContent();
  const fcad = await download(page, "get-fcad");
  assert.equal(fcad.name, "drawer-organizer.fcad");
  assert.equal(fcad.bytes.toString("utf8"), shown, `${label}: the file is the code on screen`);
  const threemf = await download(page, "get-3mf");
  assert.equal(threemf.name, "drawer-organizer.3mf");
  assert.equal(threemf.bytes.subarray(0, 2).toString(), "PK");
  const model = modelOf(threemf.bytes);
  const parts = await page.locator("#plan [data-part]").count();
  assert.equal((model.match(/<item\b/g) ?? []).length, parts, `${label}: parts in the .3mf`);

  const bedId = await page.inputValue("#bed-id");
  const presetBed = BEDS.find((own) => own.id === bedId);
  const bedMm = presetBed
    ? [presetBed.width, presetBed.depth, presetBed.height]
    : [
      Number(await page.inputValue("#bed-width")),
      Number(await page.inputValue("#bed-depth")),
      Number(await page.inputValue("#bed-height")),
    ];
  const preview = engine.preview({ name: "drawer-organizer", bed_mm: bedMm }, shown);
  const again = engine.finish(preview.build);
  assert.ok(again.ok, label);
  assert.deepEqual(again.summary.warnings, [], label);
  assert.equal(modelOf(Buffer.from(again.threemfBytes)), model, `${label}: the .3mf holds the shape of the .fcad`);
  return shown;
}

const FORBIDDEN_COPY = /\b(?:webassembly|wasm|web\s*worker|worker|codegen|cadmpeg|readback|blob:|srcdoc|IR|MVP|milestone|slice|PR|pull request|engine|protocol|gridfinity[- ](?:certified|compatible|ready|approved)|certified|unprinted|physical testing|verified in cad|not (?:yet )?physically printed|guaranteed|will print successfully|drag to (?:rotate|orbit)|scroll to zoom|checked in [\d.]+ ?ms)\b|\b\d+[–-]\d+ ?s\b/i;

function assertPublicCopy(text, label) {
  const found = FORBIDDEN_COPY.exec(text.replace(/\bIR\b(?=[a-z])/g, ""));
  assert.equal(found, null, `${label}: "${found?.[0]}" is no public copy`);
}

/** The views share one place, so only the one of the selected tab shows */
async function assertOneView(page, view, label) {
  const shown = await page.locator(".gen-panel").evaluateAll((all) =>
    all.filter((own) => getComputedStyle(own).visibility === "visible").map((own) => own.id));
  assert.deepEqual(shown, [`${view}-panel`], `${label}: views on screen`);
  assert.equal(await page.locator(".gen-tabs-row [aria-selected=true]").getAttribute("id"), `${view}-tab`, `${label}: selected tab`);
}

async function assertFrame(page, viewport, label) {
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  assert.equal(wide, 0, `${label}: the page scrolls sideways`);
  assert.deepEqual(await page.locator("footer nav a").allTextContents(), ["GitHub", "Tools", "Documentation", "AI agents", "License"]);
  assert.equal(await page.locator("header nav [aria-current=page]").getAttribute("href"), "/tools/organizer/");
  assertPublicCopy(await page.evaluate(() => document.body.textContent), label);
  if (viewport.isPhone) {
    const small = await page.locator("#controls button:visible, #controls select:visible, #controls input:visible, #controls summary, #presets button, .gen-downloads a").evaluateAll((all) =>
      all.map((own) => (own.closest(".obj-turn, .gen-segments label") ?? own).getBoundingClientRect())
        .filter((box) => box.width > 0 && (box.height < 36 || box.width < 32)).length);
    assert.equal(small, 0, `${label}: small touch targets`);
  }
}

async function select(page, preset) {
  await page.click(`#presets button[value="${preset}"]`);
}

const pageChecks = [];
const check = (name, run) => pageChecks.push({ name, run });

for (const viewport of VIEWPORTS) {
  for (const colorScheme of ["light", "dark"]) {
    const label = `${viewport.name} ${colorScheme}`;
    check(`page on ${label}`, async () => {
      const { page, errors, close } = await openPage(viewport, { colorScheme });
      await page.waitForSelector("#plan svg [data-object]", { timeout: 5000 });
      assert.equal(await page.locator("#fit-word").textContent(), "Everything fits");
      assert.match(await page.locator("#fit-size").textContent(), /^1 tray, 249 × 229 × 26\.6 mm$/);
      assert.equal(await page.locator("#fit-count").textContent(), "9 compartments + 2 spare");
      assert.deepEqual(await page.locator("#presets button").evaluateAll((all) => all.map((own) => [own.textContent, own.ariaLabel])),
        PRESETS.map((own) => [own.label, own.name]));
      assert.equal(await page.locator("#more-note").textContent(), "26.6 mm high, 1.6 mm walls");
      await assertOneView(page, "plan", label);
      await assertFrame(page, viewport, label);
      if (SCREENSHOT_DIR) await page.screenshot({ path: join(SCREENSHOT_DIR, `${viewport.name}-${colorScheme}-plan.png`) });
      if (engine) {
        await settled(page);
        await page.click("#model-tab");
        await modelShown(page);
        await assertOneView(page, "model", label);
        await page.locator("#model-view").scrollIntoViewIfNeeded();
        assert.ok(await colorsInModel(page) > 12, `${label}: the 3D view shows a model`);
        await page.click("#checks-tab");
        assert.equal(await page.locator(".check-badge").textContent(), "All checks passed");
        assert.match(await page.locator("#checks").innerText(), /249 × 229 × 26\.6 mm · [\d.,]+ cm³/);
        assert.equal(await page.locator("#check-log").isVisible(), false, "the log stays closed");
        await page.click("#check-details summary");
        assert.match(await page.locator("#check-log").innerText(), /tray-1/);
        await assertFrame(page, viewport, `${label} with the log`);
        await page.click("#code-tab");
        assert.match(await page.locator("#code").innerText(), /fn build\(\) -> Result<Design>/);
        await assertFrame(page, viewport, `${label} with the code`);
        await page.click("#model-tab");
        if (SCREENSHOT_DIR) {
          await page.waitForTimeout(400);
          await page.evaluate(() => scrollTo(0, 0));
          await page.screenshot({ path: join(SCREENSHOT_DIR, `${viewport.name}-${colorScheme}-3d.png`) });
          await page.screenshot({ path: join(SCREENSHOT_DIR, `${viewport.name}-${colorScheme}-full.png`), fullPage: true });
        }
      }
      assert.deepEqual(errors, [], label);
      await close();
    });
  }
}

check("edits, fit problems and printer choice", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  const problems = () => page.locator("#fit-problems li").allTextContents();
  const isInvalid = (id) => page.locator(`#${id}`).getAttribute("aria-invalid");

  await select(page, "hardware");
  assert.match(await page.locator("#fit-size").textContent(), /^6 bins, 42 mm high/);
  const grid = await page.locator("#mode-grid").innerText();
  for (const words of ["42 mm grid", "41.5 mm wide", "7 mm height steps", "nominal Gridfinity grid dimensions", "has not been print-tested yet"]) {
    assert.ok(grid.includes(words), `the grid note has "${words}"`);
  }
  assert.match(grid, /third-party Gridfinity baseplates, magnets or stacking lips/);
  assertPublicCopy(await page.evaluate(() => document.body.textContent), "grid");

  await select(page, "desk");
  const before = await page.locator("#plan svg").innerHTML();
  await page.fill("#drawer-width", "300");
  assert.notEqual(await page.locator("#plan svg").innerHTML(), before, "the plan follows at once");
  assert.match((await page.locator("#fit-notes li").allTextContents()).join(" "), /^Split into 2 trays: the organizer is 299 mm wide, larger than the 256 × 256 mm bed/);
  assert.equal(await page.locator("#plan [data-part]").count(), 2);
  assert.equal(await page.locator("#presets [aria-pressed=true]").count(), 0, "an edited preset is no preset");

  await page.fill("#drawer-width", "");
  assert.deepEqual(await problems(), ["Drawer width needs a number in millimeters."]);
  assert.equal(await page.locator("#fit-word").textContent(), "Check the sizes");
  assert.equal(await isInvalid("drawer-width"), "true");
  await assertDownloads(page, false, "no width");
  await page.fill("#drawer-width", "250");
  assert.equal(await isInvalid("drawer-width"), null);

  const first = await page.locator("#objects > li").first().getAttribute("data-object");
  await page.fill(`#object-${first}-height`, "60");
  assert.match((await problems())[0], /^“Pens and pencils” is 60 mm tall\..*11\.6 mm more than the 50 mm drawer height\.$/);
  await page.fill(`#object-${first}-height`, "20");
  await page.fill(`#object-${first}-length`, "310");
  assert.match((await problems())[0], /66\.2 mm too wide.*even turned 90°/);
  assert.equal(await page.locator("#objects .is-unfit").getAttribute("data-object"), first);
  assert.match(await page.locator("#legend .is-missing").innerText(), /Pens and pencils\s+Not placed/);
  await page.fill(`#object-${first}-length`, "180");
  await page.fill(`#object-${first}-quantity`, "6");
  assert.match((await problems())[0], /^\d of 14 objects did not fit: .*more width or .* more depth would hold everything\.$/);
  assert.equal(await page.locator("#fit").getAttribute("data-state"), "blocked");
  await page.fill(`#object-${first}-quantity`, "1");
  assert.deepEqual(await problems(), []);

  await page.selectOption("#bed-id", "a1-mini");
  assert.match((await problems())[0], /180 × 180 mm bed \(Bambu Lab A1 Mini\)/);
  await page.selectOption("#bed-id", "custom");
  await page.fill("#bed-width", "200");
  await page.fill("#bed-depth", "240");
  assert.deepEqual(await problems(), []);
  assert.equal(await page.locator("#plan [data-part]").count(), 2);
  await page.selectOption("#bed-id", "x1c");

  const rows = await page.locator("#objects > li").count();
  await page.click("#add-object");
  assert.equal(await page.locator("#objects > li").count(), rows + 1);
  const added = page.locator("#objects > li").last();
  assert.equal(await added.locator("input[type=text]").evaluate((own) => own === document.activeElement), true);
  await added.locator("input[type=text]").fill("<b>Tape</b>");
  assert.match(await page.locator("#legend").innerText(), /<b>Tape<\/b>/, "a name is text and no markup");
  await added.locator(".obj-remove").click();
  assert.equal(await page.locator("#objects > li").count(), rows);

  assert.equal(await page.locator("#tray-wall").isVisible(), false);
  await page.click("#more summary");
  await page.fill("#tray-wall", "0.1");
  await page.click("#more summary");
  assert.equal(await page.locator("#tray-wall").isVisible(), false);
  await page.fill("#drawer-width", "248");
  assert.equal(await page.locator("#tray-wall").isVisible(), true, "a problem opens the drawer that holds it");
  await page.fill("#tray-wall", "1.6");
  await page.fill("#drawer-width", "247");
  await select(page, "kitchen");
  await select(page, "batteries");
  await page.click("#undo");
  assert.equal(await page.inputValue("#drawer-width"), "247", "a preset does not lose what somebody typed");
  assert.equal(await page.locator("#objects > li").count(), rows);
  assert.equal(await page.locator("#undo").isVisible(), false);
  assert.deepEqual(errors, []);
  await close();
});

if (engine) check("files, camera and rebuilds", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  await settled(page);
  const desk = await assertFilesMatch(page, "desk drawer");
  assert.match(desk, /Pens and pencils/);

  await page.click("#model-tab");
  const start = await cameraOf(page);
  const box = await page.locator("#model-view").boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 120, box.y + box.height / 2 + 30, { steps: 6 });
  await page.mouse.up();
  await page.waitForTimeout(500);
  const turned = await cameraOf(page);
  assert.equal(start, null);
  assert.ok(turned, "a drag turns the model");

  const first = await page.locator("#objects > li").first().getAttribute("data-object");
  await page.fill(`#object-${first}-width`, "50");
  await assertDownloads(page, false, "while it rebuilds");
  await settled(page);
  const same = await cameraOf(page);
  const flat = (value) => (typeof value === "number" ? [value] : value && typeof value === "object" ? Object.values(value).flatMap(flat) : []);
  flat(same).forEach((value, at) => assert.ok(Math.abs(value - flat(turned)[at]) < 1e-3, "the camera stays through an edit"));
  const edited = await assertFilesMatch(page, "after an edit");
  assert.match(edited, /Pens and pencils, 180 x 50 x 20 mm/);

  // slow checks must not show the result of the model before
  await page.evaluate(() => {
    const own = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function (...all) { setTimeout(() => own.apply(this, all), 700); };
    window.quicken = () => { Worker.prototype.postMessage = own; };
  });
  await page.click("#checks-tab");
  await page.fill("#drawer-width", "251");
  await page.waitForSelector('#results[data-busy="true"]');
  assert.equal(await page.locator("#checks").innerText(), "Checking…");
  await settled(page);
  assert.match(await page.locator("#checks").innerText(), /250 × 229 × 26\.6 mm/);
  await page.evaluate(() => window.quicken());
  await page.click("#model-tab");

  await page.fill("#drawer-width", "330");
  await settled(page);
  assert.match(await assertFilesMatch(page, "wider drawer"), /design\(parts: \[tray_1, tray_2\]/);
  await page.selectOption("#bed-id", "mk4s");
  await settled(page);
  assert.match(await assertFilesMatch(page, "other printer"), /fits_in\(tray_1, \(210mm, 250mm, 220mm\)\)/);

  await page.fill("#drawer-height", "15");
  await settled(page, "blocked");
  await assertDownloads(page, false, "blocked");
  assert.equal(await page.locator("#model-stale").innerText(), "Last layout that fits");
  assert.doesNotMatch(await page.locator("#code").textContent(), /fn build/);
  await page.fill("#drawer-height", "50");
  await settled(page);
  await assertDownloads(page, true, "back to a layout that fits");

  for (const preset of ["hardware", "batteries", "kitchen", "desk"]) {
    await select(page, preset);
    await settled(page);
    await assertFilesMatch(page, preset);
    assert.equal(await page.locator("#build-status").textContent(), "");
  }
  // many edits in a row end with the files of the last one
  for (const width of ["251", "252", "253", "254"]) {
    await page.fill("#drawer-width", width);
    await page.waitForTimeout(150);
  }
  await settled(page);
  assert.match(await assertFilesMatch(page, "last of many edits"), /for a drawer with 254 x 230 x 50 mm/);
  assert.deepEqual(errors, []);
  await close();
});

if (engine) check("refused model", async () => {
  const refusing = async (page) => {
    await page.route("**/tools/organizer/fcad.js", async (route) => {
      const source = readFileSync(join(SITE_DIR, "tools", "organizer", "fcad.js"), "utf8").replace(
        "export function fcadSource(plan) {",
        `export function fcadSource(given) {
           const isRefused = given.parts.some((part) => part.pockets.some((own) => own.object?.name === "Refused"));
           const plan = isRefused ? { ...given, bed: { ...given.bed, width: 10000, depth: 10000 } } : given;`,
      );
      await route.fulfill({ contentType: "text/javascript", body: source });
    });
  };
  const { page, errors, close } = await openPage(VIEWPORTS[0], { before: refusing });
  await settled(page);
  await page.locator("#objects > li input[type=text]").first().fill("Refused");
  await settled(page, "failed");
  await assertDownloads(page, false, "refused");
  await page.click("#checks-tab");
  assert.match(await page.locator(".check-badge").textContent(), /^1 problem$/);
  assert.match(await page.locator("#checks").innerText(), /Tray 1 is 249 mm along one side, more than the/);
  assert.equal(await page.locator("#model-stale").textContent(), "Last model that passed its checks");
  assert.equal(await page.locator("#fit-word").textContent(), "Not ready to print");
  await page.locator("#objects > li input[type=text]").first().fill("Pens");
  await settled(page);
  await assertDownloads(page, true, "after a refusal");
  assert.equal(await page.locator("#fit-word").textContent(), "Everything fits");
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
  assert.equal(await page.locator("#build-status").innerText(), "Update failed");
  await page.click("#checks-tab");
  assertPublicCopy(await page.locator("#results").innerText(), "offline");
  const sorry = ["The model could not be built. Check your connection, then try again or reload the page."];
  assert.deepEqual(await page.locator("#checks li").allTextContents(), sorry);
  assert.deepEqual(await page.locator("#fit-problems li").allTextContents(), sorry);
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
    await assertStarter(page, "organizer");
    await assertAgentPrompt(page, "organizer", viewport.name);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
    assert.deepEqual(errors, []);
    await close();
  });
}

check("dock and tabs", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[2]);
  await page.locator("#bed-id").scrollIntoViewIfNeeded();
  await page.waitForSelector("#dock:not([hidden])");
  assert.match(await page.locator("#dock").innerText(), /Everything fits/);
  await page.locator(".gen-guide").evaluate((own) => own.scrollIntoView());
  await page.waitForFunction(() => document.getElementById("dock-arrow").textContent === "↑");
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

for (const viewport of [VIEWPORTS[0], VIEWPORTS[2]]) {
  check(`from the homepage on ${viewport.name}`, async () => {
    const { page, close } = await openPage(viewport, { path: "/" });
    await page.locator(".organizer-link a").click();
    await page.waitForURL(`${ORIGIN}/tools/organizer/`);
    await close();
  });
}

try {
  const waiting = [...pageChecks];
  const failures = [];
  await Promise.all(Array.from({ length: PAGES_AT_ONCE }, async () => {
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
  else console.log(engine ? "organizer: all passed" : "organizer: passed without demos/feruscad_model.wasm.gz, so no model was built");
} finally {
  await browser.close();
  server.close();
}
