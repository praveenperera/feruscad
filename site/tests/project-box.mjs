// Verify the project box: sizes, problems, generated .fcad, and the page in a browser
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
import { planBox, supportsOf } from "../tools/project-box/box.js";
import { readChecks } from "../tools/project-box/checks.js";
import {
  FITS, LENGTHS, LIDS, LID_SCREWS, LID_THREADS, MOST_OPENINGS, MOUNTS, PRESETS, SCREWS, SHAPES, TABS, TAB_SCREWS, UNITS, WALLS,
  mm, newForm, parseConfig, units, withNewOpening, withOpeningChoice, withOpeningText, withPreset, withText, withUnit, withoutOpening,
} from "../tools/project-box/config.js";
import { fcadSource } from "../tools/project-box/fcad.js";
import { boxPrompt, unfinishedPrompt } from "../tools/project-box/prompt.js";

const SITE_DIR = resolve("site");
const PAGE = "/tools/project-box/";
const ENGINE = join(SITE_DIR, "demos", "feruscad_model.wasm.gz");
const CLI = process.env.FERUSCAD_BIN ? (process.env.FERUSCAD_BIN.includes("/") ? resolve(process.env.FERUSCAD_BIN) : process.env.FERUSCAD_BIN) : "";
const SCREENSHOT_DIR = process.env.SCREENSHOT_DIR ? resolve(process.env.SCREENSHOT_DIR) : "";
if (SCREENSHOT_DIR) mkdirSync(SCREENSHOT_DIR, { recursive: true });
const hasEngine = existsSync(ENGINE);
/** `PART=model` and `PART=page` run one half each, so that the halves can run at the same time */
const PARTS = process.env.PART ? [process.env.PART] : ["model", "page"];
assert.ok(PARTS.every((own) => ["model", "page"].includes(own)), "PART is model or page");
const runs = (part) => PARTS.includes(part);

const passed = (name) => console.log(`ok ${name}`);

const wordsFor = (unit) => ({
  text: (length) => `${UNITS[unit].show(length)} ${unit}`,
  size: (...lengths) => `${lengths.map(UNITS[unit].show).join(" × ")} ${unit}`,
});
const { text, size } = wordsFor("mm");

const presetForm = (id, changes = {}) => ({ ...withPreset(newForm(), PRESETS.find((own) => own.id === id)), ...changes });
const typed = (form, lengths) => Object.entries(lengths).reduce((own, [key, value]) => withText(own, key, String(value)), form);
/** Adds an opening with a wall, a shape and its lengths */
function withOpening(form, { wall, shape, ...lengths }) {
  const more = withNewOpening(form);
  const { id } = more.openings.at(-1);
  return Object.entries(lengths).reduce((own, [key, value]) => withOpeningText(own, id, key, String(value)), withOpeningChoice(more, id, { wall, shape }));
}
const closed = (form) => form.openings.reduce((own, { id }) => withoutOpening(own, id), form);
const withOpenings = (form, ...openings) => openings.reduce(withOpening, closed(form));
/** Types into the only opening of the form */
const intoOpening = (form, lengths) =>
  Object.entries(lengths).reduce((own, [key, value]) => withOpeningText(own, own.openings[0].id, key, String(value)), form);
function planOf(form) {
  const parsed = parseConfig(form);
  assert.ok(parsed.ok, JSON.stringify(parsed.problems));
  return planBox(parsed.config, text);
}
const messagesOf = (form) => {
  const parsed = parseConfig(form);
  return (parsed.ok ? planBox(parsed.config, text) : parsed).problems.map((own) => own.message);
};

/* ---- sizes */

{
  const boards = Object.fromEntries(PRESETS.map((preset) => {
    const { board, mount, fits, notes } = planOf(presetForm(preset.id));
    assert.ok(fits, preset.id);
    assert.deepEqual(notes, [], preset.id);
    return [preset.id, [board.length, board.width, mount.holeX, mount.holeY, mount.screw.size].map((own) => own / 100)];
  }));
  assert.deepEqual(boards, {
    "proto-70": [70, 50, 62, 42, 2.5],
    "proto-80": [80, 60, 72, 52, 2.5],
    "sensor-50": [50, 40, 42, 32, 2.5],
    "pi-zero": [65, 30, 58, 23, 2.5],
    "pi-pico": [21, 51, 11.4, 47, 2],
  });
  const plan = planOf(newForm());
  assert.deepEqual([plan.room, plan.outside, plan.assembledHeight], [
    { x: units(74), y: units(54), z: units(25.5) }, { x: units(78.8), y: units(58.8), z: units(27.9) }, units(30.3),
  ]);
}
passed("presets and default sizes");

{
  const start = newForm();
  const inches = withUnit(start, "in");
  assert.equal(inches.lengths.boardLength.text, "2.756");
  assert.deepEqual(withUnit(inches, "mm"), start, "a change of unit and back moves nothing");
  assert.equal(fcadSource(planOf(inches)), fcadSource(planOf(start)), "the file does not depend on the unit on screen");
  assert.equal(withText(inches, "boardLength", "3.25").lengths.boardLength.length, units(82.55));
  assert.equal(withText(start, "boardLength", "70,5").lengths.boardLength.length, units(70.5));
  assert.equal(withUnit(withText(start, "wall", "x"), "in").lengths.wall.text, "x");
}
passed("millimeters and inches");

{
  const form = newForm();
  assert.deepEqual(messagesOf(typed(form, { boardLength: "" })), ["Board length needs a number from 20 to 200 mm."]);
  assert.deepEqual(messagesOf(typed(form, { boardLength: 12 })), ["Board length is 12 mm. Enter 20 to 200 mm."]);
  assert.deepEqual(messagesOf(typed(form, { holeX: 69 })), ["Hole spacing X is 69 mm. On a board length of 70 mm it can be up to 66.9 mm."]);
  assert.deepEqual(messagesOf(typed(form, { holeX: 66.9, clearance: 2.2 })), []);
  assert.deepEqual(messagesOf(typed(form, { holeY: 6.99 })), ["Hole spacing Y is 6.99 mm, and the standoffs run into each other. Use at least 7 mm."]);
  assert.deepEqual(messagesOf(typed(form, { clearance: 0.5, holeX: 66 })), ["The standoffs touch the walls along X. Add 1.25 mm of side clearance."]);
  assert.deepEqual(messagesOf(typed(form, { clearance: 1.75, holeX: 66 })), [], "the clearance that the message names is enough");
  assert.deepEqual(messagesOf(intoOpening(form, { depth: 25 })), ["The opening is 25 mm deep. It can go down 24.5 mm before it reaches the floor."]);
  assert.deepEqual(messagesOf(intoOpening(form, { at: 40 })), ["The opening runs into a corner. Move it to within 28.4 mm of the middle."]);
  assert.deepEqual(messagesOf(intoOpening(form, { at: -28.4 })), []);
  assert.deepEqual(messagesOf(intoOpening(presetForm("pi-pico"), { width: 20 })), ["The opening is 20 mm wide. The front wall has room for 17.8 mm between its corners."]);
  const large = { boardLength: 190, holeX: 180 };
  assert.deepEqual(messagesOf(typed({ ...form, bed: "180" }, large)), ["The box is 198.8 mm long, 18.8 mm more than the 180 mm printer bed."]);
  assert.deepEqual(messagesOf(typed(form, large)), []);
  assert.deepEqual(messagesOf(typed({ ...closed(form), hasMount: false }, { holeX: "", mountHeight: 999 })), [], "what is off is not read");
  const tight = planOf(typed(form, { clearance: 0.5, corner: 12, holeX: 60, holeY: 40 }));
  assert.equal(tight.corner, units(3));
  assert.deepEqual(tight.notes, ["Corner radius reduced from 12 mm to 3 mm to clear the board and standoffs."]);
  assert.deepEqual(planOf({ ...form, bed: "180" }).notes, []);
}
passed("problems and notes");

{
  const form = newForm();
  const slot = (wall, at, above, more = {}) => ({ wall, shape: "slot", width: 12, height: 6, at, above, ...more });
  const said = (...openings) => messagesOf(withOpenings(form, ...openings));

  const four = withOpenings(form, slot("front", 0, 0), slot("back", 0, 0), { wall: "left", shape: "round", diameter: 6, at: 5, above: 1 }, { wall: "right", shape: "notch", width: 10, depth: 8, at: -5 });
  assert.deepEqual(planOf(four).openings.map(({ name, wall, at, width, low, high }) => [name, wall, at, width, low, high]), [
    ["Opening 1", "front", 0, units(12), units(8), units(14)],
    ["Opening 2", "back", 0, units(12), units(8), units(14)],
    ["Opening 3", "left", units(5), units(6), units(9), units(15)],
    ["Opening 4", "right", units(-5), units(10), units(19.9), units(27.9)],
  ]);
  assert.deepEqual(messagesOf(four), []);
  assert.equal(planOf(typed(four, { boardThickness: 2.4 })).openings[0].low, units(8.8), "openings sit on the top of the board");

  assert.deepEqual(said(slot("front", 0, 0), slot("front", 10, 0)), ["Openings 1 and 2 overlap. Move one 3 mm along the front wall."]);
  assert.deepEqual(said(slot("front", 0, 0), slot("front", 12.5, 0)), ["Openings 1 and 2 need 1 mm of wall between them. Move one 0.5 mm along the front wall."]);
  assert.deepEqual(said(slot("front", 0, 0), slot("front", 13, 0)), []);
  assert.deepEqual(said(slot("front", 0, 0), slot("back", 0, 0)), [], "openings of two walls do not meet");
  assert.deepEqual(said(slot("front", 0, 0), slot("front", 0, 7)), [], "one opening above the other");

  assert.deepEqual(said(slot("left", 0, 12)), ["The opening reaches the lid lip. Lower it by 1.6 mm, or use a rim notch."]);
  assert.deepEqual(said(slot("left", 0, 10.4)), []);
  assert.deepEqual(said(slot("left", 0, -5)), ["The opening reaches the floor. Raise it by 0.4 mm."]);
  assert.deepEqual(said(slot("left", 0, 0, { height: 25 })), ["The opening is 25 mm high. There is room for 21 mm between the floor and the lid lip."]);
  assert.deepEqual(said(slot("left", 30, 0)), ["The opening runs into a corner. Move it to within 17.4 mm of the middle."]);

  const screwed = { ...form, lid: "screws" };
  assert.deepEqual(messagesOf(withOpenings(screwed, slot("left", 16, 0))), ["The opening runs into a lid screw post. Move it to within 15.33 mm of the middle."]);
  assert.deepEqual(messagesOf(withOpenings(screwed, slot("left", 15.3, 0))), []);
  const held = typed({ ...form, mount: "supports" }, { grip: 8 });
  assert.deepEqual(messagesOf(withOpenings(held, slot("left", 11, 0))), ["The opening runs into a board support. Move it to within 10 mm of the middle."]);

  const parsed = parseConfig(withOpenings(form, slot("left", "", 0), slot("right", 0, 0, { width: 2 })));
  assert.deepEqual(parsed.problems.map(({ fields, message }) => [fields.length, message]), [
    [1, "Opening 1: position needs a number from -100 to 100 mm."], [1, "Opening 2: width is 2 mm. Enter 4 to 60 mm."],
  ]);
  assert.match(planOf(withOpenings(form, slot("back", 0, 0, { width: 24 }))).notes[0], /^The opening is wider than 20 mm\. Its top edge needs supports\.$/);
}
passed("wall openings");

{
  const form = newForm();
  const offset = { ...form, mount: "offset" };
  const pi4 = typed(offset, { boardLength: 85, boardWidth: 56, holeX: 58, holeY: 49, offsetX: -10, offsetY: 0 });
  assert.deepEqual(messagesOf(closed(pi4)), []);
  const { mount } = planOf(closed(pi4));
  assert.deepEqual([mount.atX, mount.atY], [units(-10), 0]);
  assert.deepEqual(messagesOf(typed(offset, { offsetX: 3 })), ["Offset X puts holes past the edge of the board. With 62 mm spacing it can be up to 2.45 mm either way."]);
  assert.equal(fcadSource(planOf(typed(form, { offsetX: 2 }))), fcadSource(planOf(form)), "centered holes have no offset");
  assert.deepEqual(messagesOf(typed({ ...closed(form), mount: "supports" }, { boardLength: 21, grip: 7 })), ["Corner grip is 7 mm. On this board it can be up to 6.5 mm."]);

  const screwed = planOf({ ...form, lid: "screws" });
  assert.deepEqual(screwed.notes, ["Side clearance raised from 2 mm to 4.9 mm to make room for the lid screws."]);
  const { posts, room, wall, board, mount: standoffs } = screwed;
  for (const [x, y, radius] of [[(room.x - board.length) / 2, (room.y - board.width) / 2, 0], [(room.x - standoffs.holeX) / 2, (room.y - standoffs.holeY) / 2, standoffs.radius]]) {
    const away = Math.hypot(Math.max(wall + x - posts.seat, 0), Math.max(wall + y - posts.seat, 0)) - posts.radius - radius;
    assert.ok(away >= units(0.5) - 1, `the posts stay clear of the board and the standoffs: ${away}`);
  }
  assert.deepEqual(messagesOf(typed({ ...form, lid: "screws" }, { wall: 1.6 })), ["The lid is 1.6 mm thick. The head of an M3 screw needs 2.3 mm. Use thicker walls or M2.5 screws."]);
  assert.deepEqual(messagesOf(typed({ ...closed(form), lid: "screws", lidThread: "insert", hasMount: false }, { headroom: 5, lip: 2 })),
    ["A heat-set insert needs a bore 7.7 mm deep. Add 0.7 mm of component height."]);

  const four = planOf({ ...form, tabs: "four" });
  assert.deepEqual([four.outside.x, four.footprint.x, four.footprint.y], [units(78.8), units(78.8 + 2 * 13.5), units(58.8)]);
  const long = typed({ ...form, bed: "180" }, { boardLength: 165, holeX: 155 });
  assert.deepEqual(messagesOf(long), []);
  assert.deepEqual(messagesOf({ ...long, tabs: "two" }), ["The box is 200.8 mm long with its tabs, 20.8 mm more than the 180 mm printer bed."]);
  assert.match(messagesOf(typed({ ...closed(form), tabs: "four" }, { boardWidth: 24, holeY: 14 }))[0], /^Two tabs for M4 screws need 27 mm on each side wall, and .* Use 2 tabs or smaller screws\.$/);
}
passed("mounts, lid screws and tabs");

/* ---- the program */

function zipEntry(bytes, entry) {
  const folder = mkdtempSync(join(tmpdir(), "project-box-"));
  try {
    const file = join(folder, "model.3mf");
    writeFileSync(file, bytes);
    execFileSync("unzip", ["-tq", file]);
    return execFileSync("unzip", ["-p", file, entry], { encoding: "utf8", maxBuffer: 1 << 28 });
  } finally {
    rmSync(folder, { recursive: true });
  }
}
const modelOf = (threemf) => zipEntry(threemf, "3D/3dmodel.model");
const platesOf = (threemf) => (zipEntry(threemf, "Metadata/model_settings.config").match(/<plate>/g) ?? []).length;

const engine = hasEngine ? await loadModelWasm(gunzipSync(readFileSync(ENGINE))) : null;

function tryBuild(plan) {
  const side = Number(mm(plan.bed));
  const preview = engine.preview({ name: "project-box", bed_mm: [side, side, side], include_step: true }, fcadSource(plan));
  return preview.ok ? engine.finish(preview.build) : { ok: false, summary: preview.summary };
}

/** Two exact solids, named after the parts */
function assertStep(bytes, label) {
  const step = Buffer.from(bytes).toString("utf8");
  assert.ok(step.startsWith("ISO-10303-21;"), `${label}: STEP header`);
  assert.ok(step.trimEnd().endsWith("END-ISO-10303-21;"), `${label}: STEP end`);
  assert.equal((step.match(/MANIFOLD_SOLID_BREP\(/g) ?? []).length, 2, `${label}: box and lid are solids`);
  for (const part of ["box", "lid"]) assert.match(step, new RegExp(`PRODUCT\\(\\s*'${part}'`), `${label}: ${part} in the STEP file`);
  for (const surface of ["PLANE", "CYLINDRICAL_SURFACE", "CONICAL_SURFACE"]) assert.ok(step.includes(`${surface}(`), `${label}: ${surface}`);
  assert.doesNotMatch(step, /B_SPLINE|TRIANGULATED|FACETED/, `${label}: exact surfaces only`);
}

function assertCleanBuild(plan, label) {
  const { ok, summary, threemfBytes, stepBytes } = tryBuild(plan);
  assert.ok(ok, `${label}: ${summary.errors} ${summary.check_text}`);
  assert.deepEqual(summary.warnings, [], label);
  assert.doesNotMatch(summary.check_text, /^(?:warns|warning)/m, label);
  const { outside, footprint, wall, lip, mount } = plan;
  const lidHeight = mount.kind === "supports" ? wall + outside.z - supportsOf(plan).holdAt : wall + lip;
  assert.deepEqual(summary.parts.map((part) => [part.name, ...part.bounds_mm.map(units)]),
    [["box", footprint.x, footprint.y, outside.z], ["lid", outside.x, outside.y, lidHeight]], label);
  assertStep(stepBytes, label);
  const { problems, warnings, facts } = readChecks(summary, plan, { text, size });
  assert.deepEqual([problems, warnings], [[], []], label);
  const [, asked, measured] = /^Lid gap: ([\d.]+) mm on each side .* measured ([\d.]+) mm/m.exec(facts.join("\n")) ?? [];
  assert.equal(units(Number(asked)), plan.fit.gap, label);
  assert.ok(Math.abs(units(Number(measured)) - plan.fit.gap) <= 2, `${label}: ${facts}`);
  assert.ok(facts.includes("Box and lid print without supports"), label);
  assert.equal(platesOf(threemfBytes), plan.isSideBySide ? 1 : 2, `${label}: plates`);
  return facts;
}

/** Every preset with every mount and lid, and the other options in turn */
const variants = PRESETS.flatMap(({ id }, p) => ["none", ...MOUNTS.map((own) => own.id)].flatMap((mount, m) => LIDS.flatMap((lid, l) => LID_THREADS.map((thread, t) => {
  const turn = p + m + l + t;
  const start = presetForm(id, {
    hasMount: mount !== "none", mount: mount === "none" ? "centered" : mount,
    lid: lid.id, lidThread: thread.id, lidScrew: LID_SCREWS[turn % 2].id,
    tabs: TABS[turn % 3].id, tabScrew: "M3", hasVents: turn % 2 === 0, fit: FITS[turn % 3].id,
  });
  const port = withOpenings(start, { wall: "back", shape: "slot", width: 6, height: 5, at: 0, above: 0.5 }, { wall: "right", shape: "round", diameter: 4, at: 0, above: 1 });
  const form = turn % 4 === 3 ? closed(start) : port;
  return { label: `${id} ${mount} ${lid.id} ${thread.id} turn ${turn}`, plan: planOf(typed(form, { offsetX: 0.5, offsetY: -0.4, corner: 4 })) };
}))));

function randomFrom(seed) {
  let state = seed;
  return (least, most, step = 1) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    const steps = Math.floor((most - least) / step);
    return Number((least + Math.floor((state / 2 ** 32) * (steps + 1)) * step).toFixed(2));
  };
}

if (engine && runs("model")) {
  for (const { label, plan } of variants) assertCleanBuild(plan, label);
  passed(`${variants.length} combinations of presets, mounts and lids`);

  const facts = assertCleanBuild(planOf(presetForm("pi-zero")), "Pi Zero");
  assert.ok(facts.includes("The opening: 12 × 20 mm rim notch, front wall, down to 3.1 mm below the top of the board"), String(facts));
  assert.ok(facts.includes("Screw length: up to 5.6 mm through a 1.6 mm board"), String(facts));
  assert.ok(facts.includes("Standoffs: 6.5 mm across, 2.1 mm pilot hole for an M2.5 screw, 2.2 mm wall"), String(facts));
  assert.match(tryBuild(planOf(newForm())).summary.check_text, /holds clearance:box\+lid\S*: 0\.\d+mm .*sliding fit/);

  const nearWall = typed(newForm(), { holeX: 66, clearance: 1.75 });
  assertCleanBuild(planOf(withOpenings(nearWall, { wall: "left", shape: "slot", width: 12, height: 6, at: 15, above: -4 })), "an opening beside a standoff");

  const loaded = planOf(typed({
    ...withOpenings(newForm(), { wall: "left", shape: "slot", width: 13, height: 7, at: 0, above: -1.9 }, { wall: "back", shape: "round", diameter: 6, at: 12, above: 1 }),
    mount: "offset", lid: "screws", lidThread: "insert", tabs: "four",
  }, { offsetX: -2 }));
  const loadedFacts = assertCleanBuild(loaded, "every option");
  for (const fact of [
    "Opening 1: 13 × 7 mm slot, left wall, from 1.9 mm below the top of the board to 5.1 mm above the top of the board",
    "Opening 2: 6 mm round hole, back wall, from 1 mm above the top of the board to 7 mm above the top of the board",
    "Lid screws: four M3 countersunk screws, 9 to 10 mm long, with heat-set inserts",
    "Mounting tabs: 4 with 4.5 mm holes for M4 screws",
  ]) assert.ok(loadedFacts.includes(fact), `${fact}: ${loadedFacts.join("\n")}`);
  const held = assertCleanBuild(planOf({ ...newForm(), mount: "supports" }), "supports");
  assert.ok(held.includes("Board supports: 3 mm under each corner, held down by the lid"), String(held));

  const TWO_PLATES = "The box and lid do not fit side by side on the bed. The .3mf puts them on two plates.";
  const small = (lengths, own = {}) => planOf(typed({ ...newForm(), bed: "180", ...own }, lengths));
  for (const [label, plan, notes] of [
    ["a lid that takes a quarter turn", small({ boardWidth: 82, holeY: 74 }, { tabs: "two" }), []],
    ["the largest pair", small({ boardWidth: 87.4, holeY: 79 }, { tabs: "two" }), []],
    ["just too large a pair", small({ boardWidth: 87.5, holeY: 79 }, { tabs: "two" }), [TWO_PLATES]],
    ["two large squares", small({ boardLength: 100, boardWidth: 100, holeX: 92, holeY: 92 }), [TWO_PLATES]],
  ]) {
    assert.deepEqual(plan.notes, notes, label);
    assertCleanBuild(plan, label);
  }
  passed("notes about plates match the .3mf");

  const counts = { fits: 0, refused: 0 };
  for (let seed = 1; seed <= 110; seed += 1) {
    const random = randomFrom(seed);
    random(0, 1);
    const one = (all) => all[random(0, all.length - 1)];
    const span = (key, step = 0.1) => random(LENGTHS[key].min, LENGTHS[key].max, step);
    const [boardLength, boardWidth] = [random(20, 160, 0.5), random(20, 160, 0.5)];
    const start = typed({
      ...newForm(),
      screw: one([...SCREWS.map((own) => own.id), "custom"]), hasMount: random(0, 5) > 0, mount: one(MOUNTS).id, hasVents: random(0, 1) > 0,
      fit: one(FITS).id, bed: one(["256", "256", "180"]), lid: one(LIDS).id, lidScrew: one(LID_SCREWS).id, lidThread: one(LID_THREADS).id,
      tabs: one(TABS).id, tabScrew: one(TAB_SCREWS).id,
    }, {
      boardLength, boardWidth, boardThickness: random(0.6, 3.2, 0.1), screw: span("screw"), mountHeight: random(2, 10, 0.1), headroom: random(5, 40, 0.5),
      clearance: random(0.5, 8, 0.1), wall: span("wall"), corner: span("corner"), lip: random(2, 6, 0.1), grip: random(2, 6, 0.1),
      holeX: Math.max(6, boardLength - random(4, 20, 0.1)).toFixed(2), holeY: Math.max(6, boardWidth - random(4, 20, 0.1)).toFixed(2),
      offsetX: random(-4, 4, 0.1), offsetY: random(-4, 4, 0.1),
    });
    const form = withOpenings(start, ...Array.from({ length: random(0, 3) }, () => ({
      wall: one(WALLS).id, shape: one(SHAPES).id, width: random(4, 20, 0.5), height: random(2, 8, 0.5), diameter: random(2, 8.5, 0.5),
      depth: random(3, 15, 0.5), at: random(-20, 20, 0.5), above: random(-2, 6, 0.5),
    })));
    const plan = planOf(form);
    if (plan.fits) {
      counts.fits += 1;
      assertCleanBuild(plan, `seed ${seed}`);
    } else {
      counts.refused += 1;
      const { ok, summary } = tryBuild(plan);
      assert.equal(ok, false, `seed ${seed}: the file accepts what the page refuses: ${plan.problems.map((own) => own.message)}`);
      assert.match(String(summary.errors), /refused/, `seed ${seed}`);
    }
  }
  assert.ok(counts.fits >= 25 && counts.refused >= 25, JSON.stringify(counts));
  passed(`made-up boxes: ${counts.fits} built, ${counts.refused} refused by the page and by the file`);
}

const blockOf = (prompt, language) => new RegExp(`^\`\`\`${language}\\n([^]*?)\\n\`\`\`$`, "m").exec(prompt)?.[1] ?? null;
const commandsOf = (prompt) => prompt.match(/feruscad (?:check|test|look|export) [^"]*/g);

/** Boxes for both beds, including a 256 mm case that needs two plates and would fold to one under a stray 300 mm printer.json */
const promptSamples = [
  { bed: "256", board: 130, holes: 122, plates: 2 },
  { bed: "180", board: 100, holes: 92, plates: 2 },
].map(({ bed, board, holes, plates }) => {
  const form = typed({ ...newForm(), bed }, { boardLength: board, boardWidth: board, holeX: holes, holeY: holes });
  const plan = planOf(form);
  const refused = typed(form, { holeX: board - 1 });
  return {
    bed: Number(bed), plates, plan,
    prompts: [
      { kind: "box", text: boxPrompt(plan, fcadSource(plan), "box"), source: fcadSource(plan) },
      { kind: "unfinished", text: unfinishedPrompt(refused, messagesOf(refused), "box"), source: readFileSync(join(SITE_DIR, "tools", "project-box", "starter.fcad"), "utf8") },
    ],
  };
});
for (const { bed, prompts } of promptSamples) {
  for (const { kind, text: prompt } of prompts) {
    const label = `${kind} prompt for ${bed} mm`;
    const commands = commandsOf(prompt);
    assert.deepEqual(commands.map((own) => own.split(" ")[1]), ["check", "test", "look", "export"], label);
    assert.ok(commands.every((own) => own.includes("box.fcad --printer box-printer.json")), `${label}: ${commands}`);
    assert.deepEqual(JSON.parse(blockOf(prompt, "json")), { format: "kit-printer", version: 1, name: `${bed} mm printer`, bed_mm: { width: bed, depth: bed, height: bed } }, label);
  }
}
passed("prompts for both printer beds");

if (CLI && runs("model")) {
  for (const { bed, plates, prompts } of promptSamples) {
    for (const { kind, text: prompt, source } of prompts) {
      const label = `${kind} prompt for ${bed} mm`;
      const folder = mkdtempSync(join(tmpdir(), "project-box-prompt-"));
      try {
        const [fcad, printer] = [blockOf(prompt, "fcad"), blockOf(prompt, "json")];
        assert.equal(fcad === null, kind === "unfinished", label);
        writeFileSync(join(folder, "box.fcad"), fcad === null ? source : `${fcad}\n`);
        writeFileSync(join(folder, "printer.json"), JSON.stringify({ format: "kit-printer", version: 1, name: "300 mm printer", bed_mm: { width: 300, depth: 300, height: 300 } }));
        writeFileSync(join(folder, "box-printer.json"), printer);
        for (const command of commandsOf(prompt)) {
          const answer = execFileSync(CLI, command.split(" ").slice(1), { cwd: folder, encoding: "utf8", stdio: "pipe" });
          assert.match(answer, new RegExp(`^printer "${bed} mm printer" from box-printer\\.json`), `${label}: ${command}`);
        }
        assertStep(readFileSync(join(folder, "box.step")), label);
        assert.equal(platesOf(readFileSync(join(folder, "out", "box", "box.3mf"))), kind === "box" ? plates : 1, `${label}: plates`);
      } finally {
        rmSync(folder, { recursive: true });
      }
    }
  }
  passed("command line: every command of the prompts");

  const run = (...args) => execFileSync(CLI, args, { encoding: "utf8" });
  const folder = mkdtempSync(join(tmpdir(), "project-box-"));
  try {
    const options = { "supports-screws": { mount: "supports", lid: "screws", tabs: "two" }, "offset-inserts": { mount: "offset", lid: "screws", lidThread: "insert", tabs: "four" } };
    const samples = [
      ...PRESETS.map(({ id }) => [id, presetForm(id)]),
      ...Object.entries(options).map(([name, own]) => [name, withNewOpening({ ...newForm(), ...own })]),
    ];
    for (const [name, form] of samples) {
      const file = join(folder, `${name}.fcad`);
      writeFileSync(file, fcadSource(planOf(form)));
      run("fmt", "--check", file);
      run("test", file);
      assert.doesNotMatch(run("check", "--ends", "--builds", "0", file), /^warns|with \d+ warning/m, name);
    }
  } finally {
    rmSync(folder, { recursive: true });
  }
  passed("command line: format, tests and range ends");
}

/* ---- the page */

if (!runs("page")) process.exit();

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
const PAGES_AT_ONCE = 5;
const VIEWPORTS = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "laptop", width: 1024, height: 768 },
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
  page.on("response", (response) => { if (response.status() >= 400) errors.push(`${response.status()} ${response.url()}`); });
  await before?.(page);
  await page.goto(ORIGIN + PAGE);
  return { page, errors, close: () => context.close() };
}

const settled = (page, state = "ready") =>
  page.waitForSelector(`#results[data-build="${state}"]`, { state: "attached", timeout: WAIT_MS });

const modelShown = (page) =>
  page.waitForFunction(() => {
    const frame = document.getElementById("model-view");
    return frame.contentWindow.fcadViewer && frame.contentDocument.getElementById("axesSvg")?.childElementCount > 0;
  });

const viewOf = async (page) => {
  await modelShown(page);
  return page.evaluate(() => JSON.parse(document.getElementById("model-view").contentWindow.fcadViewer.view()));
};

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

async function assertDownloads(page, isEnabled, label) {
  for (const id of ["get-3mf", "get-step", "get-fcad"]) {
    assert.equal(await page.locator(`#${id}`).getAttribute("aria-disabled"), isEnabled ? null : "true", `${label}: ${id}`);
    assert.equal(Boolean(await page.locator(`#${id}`).getAttribute("href")), isEnabled, `${label}: ${id} link`);
  }
}

async function download(page, id) {
  const [file] = await Promise.all([page.waitForEvent("download"), page.click(`#${id}`)]);
  return { name: file.suggestedFilename(), bytes: readFileSync(await file.path()) };
}

/** The files on offer are the ones of the sizes and the code on screen */
async function assertFilesMatch(page, name, label) {
  await assertDownloads(page, true, label);
  const shown = await page.locator("#code").textContent();
  const fcad = await download(page, "get-fcad");
  assert.equal(fcad.name, `${name}.fcad`);
  assert.equal(fcad.bytes.toString("utf8"), shown, `${label}: the file is the code on screen`);
  const threemf = await download(page, "get-3mf");
  assert.equal(threemf.name, `${name}.3mf`);
  assert.equal(threemf.bytes.subarray(0, 2).toString(), "PK");
  const model = modelOf(threemf.bytes);
  assert.equal((model.match(/<item\b/g) ?? []).length, 2, `${label}: box and lid`);
  const side = Number(await page.locator('input[name="bed"]:checked').inputValue());
  const step = await download(page, "get-step");
  assert.equal(step.name, `${name}.step`);
  assertStep(step.bytes, label);
  const again = engine.finish(engine.preview({ name: "project-box", bed_mm: [side, side, side], include_step: true }, shown).build);
  assert.deepEqual(Buffer.from(again.stepBytes), step.bytes, `${label}: the .step holds the shape of the .fcad`);
  assert.equal(modelOf(Buffer.from(again.threemfBytes)), model, `${label}: the .3mf holds the shape of the .fcad`);
  return shown;
}

const FORBIDDEN_COPY = /\b(?:webassembly|wasm|web\s*worker|worker|codegen|cadmpeg|readback|blob:|srcdoc|IR|MVP|milestone|pull request|engine|protocol|certified|physical testing|guaranteed|says what|gives a new one|a size that stays|seamless(?:ly)?|effortless(?:ly)?|checked in [\d.]+ ?ms)\b|\(\d+ ms\)/i;

/** The views share one place, so only the one of the selected tab shows */
async function assertOneView(page, view, label) {
  const shown = await page.locator(".gen-panel").evaluateAll((all) =>
    all.filter((own) => getComputedStyle(own).visibility === "visible").map((own) => own.id));
  assert.deepEqual(shown, [`${view}-panel`], `${label}: views on screen`);
  assert.equal(await page.locator(".gen-tabs-row [aria-selected=true]").getAttribute("id"), `${view}-tab`, `${label}: selected tab`);
}

async function assertFrame(page, viewport, label) {
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0, `${label}: the page scrolls sideways`);
  const found = FORBIDDEN_COPY.exec(await page.evaluate(() => document.body.innerText));
  assert.equal(found, null, `${label}: "${found?.[0]}" is no public copy`);
  if (!viewport.isPhone) return;
  const small = await page.locator("#controls :is(input, summary):visible, #presets button, .gen-downloads a, .gen-tabs-row button:visible").evaluateAll((all) =>
    all.map((own) => (own.closest(".gen-segments label, .gen-check") ?? own).getBoundingClientRect())
      .filter((box) => box.width > 0 && (box.height < 36 || box.width < 32)).length);
  assert.equal(small, 0, `${label}: small touch targets`);
}

/** Every text of the diagram stays inside of it and off the other ones */
async function assertCleanDiagram(page, label) {
  const faults = await page.evaluate(() => {
    const root = document.querySelector("#diagram svg");
    const outer = root.getBoundingClientRect();
    const all = [...root.querySelectorAll("text")].map((node) => ({ words: node.textContent, box: node.getBoundingClientRect() }));
    const found = all.filter(({ box }) => box.left < outer.left - 1 || box.right > outer.right + 1 || box.top < outer.top - 2 || box.bottom > outer.bottom + 1)
      .map(({ words }) => `${words} is cut off`);
    all.forEach((a, i) => all.slice(i + 1).forEach((b) => {
      const across = Math.min(a.box.right, b.box.right) - Math.max(a.box.left, b.box.left);
      const down = Math.min(a.box.bottom, b.box.bottom) - Math.max(a.box.top, b.box.top);
      if (across > 1 && down > 2) found.push(`${a.words} over ${b.words}`);
    }));
    return found;
  });
  assert.deepEqual(faults, [], label);
}

const shoot = async (page, name, options = {}) => {
  if (SCREENSHOT_DIR) await page.screenshot({ path: join(SCREENSHOT_DIR, `${name}.png`), ...options });
};
const shootDiagram = async (page, name) => {
  if (SCREENSHOT_DIR) await page.locator("#diagram-panel").screenshot({ path: join(SCREENSHOT_DIR, `${name}.png`) });
};
const texts = (page, selector) => page.locator(selector).allTextContents();
const diagram = (page) => texts(page, "#diagram text");
const pick = (page, name, value) => page.locator(`input[name="${name}"][value="${value}"]`).check();
const openMore = (page) => page.evaluate(() => { document.getElementById("more").open = true; });

const openOpening = (page, at = 0) => page.locator(".pb-opening").nth(at).evaluate((own) => { own.open = true; });
const fillOpening = (page, key, value) => page.locator(`.pb-opening[open] input[id$="-${key}"]`).fill(String(value));
const pickOpening = (page, name, value) => page.locator(`.pb-opening[open] input[name$="-${name}"][value="${value}"]`).check();
const promptOf = (page) => page.locator("#prompt").textContent();

const pageChecks = [];
const check = (name, run) => pageChecks.push({ name, run });

for (const viewport of VIEWPORTS) {
  for (const colorScheme of ["light", "dark"]) {
    const label = `${viewport.name} ${colorScheme}`;
    check(`page on ${label}`, async () => {
      const { page, errors, close } = await openPage(viewport, { colorScheme });
      await page.waitForSelector('#diagram svg [data-part="board"]');
      assert.equal(await page.locator("#fit-size").textContent(), "78.8 × 58.8 × 30.3 mm with lid");
      assert.equal(await page.locator("header nav [aria-current=page] strong").textContent(), "Electronics project box");
      await assertCleanDiagram(page, label);
      await assertOneView(page, "diagram", label);
      await assertFrame(page, viewport, label);
      const toResults = async () => {
        if (viewport.isPhone) await page.locator("#results").evaluate((own) => own.scrollIntoView());
      };
      if (engine) await settled(page);
      await toResults();
      await shoot(page, `${viewport.name}-${colorScheme}-diagram`);
      if (engine) {
        await page.click("#model-tab");
        await modelShown(page);
        await page.waitForTimeout(400);
        assert.ok(await colorsInModel(page) > 12, `${label}: the 3D view shows a model`);
        assert.equal(await page.evaluate(() => document.getElementById("model-view").contentDocument.getElementById("explodeVal").textContent), "60%", "the lid is lifted");
        await toResults();
        await shoot(page, `${viewport.name}-${colorScheme}-3d`);
        await page.click("#checks-tab");
        assert.equal(await page.locator(".check-badge").textContent(), "All checks passed");
        const checks = await page.locator("#checks").innerText();
        assert.match(checks, /78\.8 × 58\.8 × 27\.9 mm · [\d.,]+ cm³/);
        assert.match(checks, /Lid gap: 0\.2 mm on each side/);
        assert.match(checks, /fit the 256 mm printer bed, side by side/);
        await toResults();
        await shoot(page, `${viewport.name}-${colorScheme}-checks`);
        await assertFrame(page, viewport, `${label} with the checks`);
        await page.click("#code-tab");
        assert.match(await page.locator("#code").innerText(), /fn build\(\) -> Result<Design>/);
        await openMore(page);
        await assertFrame(page, viewport, `${label} with the code`);
        await page.click("#diagram-tab");
        await page.evaluate(() => scrollTo(0, 0));
        await shoot(page, `${viewport.name}-${colorScheme}-full`, { fullPage: true });
      }
      assert.deepEqual(errors, [], label);
      await close();
    });
  }
}

for (const viewport of [VIEWPORTS[0], VIEWPORTS[3]]) {
  check(`diagrams of many shapes on ${viewport.name}`, async () => {
    const { page, errors, close } = await openPage(viewport);
    for (const unit of ["mm", "in"]) {
      await page.check('input[name="unit"][value="mm"]');
      for (const { id } of PRESETS) {
        await page.click(`#presets button[value="${id}"]`);
        await pick(page, "unit", unit);
        await assertCleanDiagram(page, `${id} in ${unit}`);
        await shootDiagram(page, `${viewport.name}-shape-${id}-${unit}`);
        await pick(page, "unit", "mm");
      }
      const shapes = [
        { boardLength: 200, boardWidth: 20, clearance: 2, headroom: 5, holeX: 190, holeY: 12, mountHeight: 2 },
        { boardLength: 20, boardWidth: 200, clearance: 2, headroom: 80, holeX: 12, holeY: 190, mountHeight: 20 },
        { boardLength: 200, boardWidth: 200, clearance: 15, headroom: 5, holeX: 190, holeY: 190, mountHeight: 2 },
        { boardLength: 20, boardWidth: 20, clearance: 15, headroom: 80, holeX: 12, holeY: 12, mountHeight: 2 },
      ];
      for (const [i, shape] of shapes.entries()) {
        await page.click('#presets button[value="proto-70"]');
        if (i < 2) {
          await openOpening(page);
          await fillOpening(page, "width", 5);
          await fillOpening(page, "depth", 3);
        }
        for (const [key, value] of Object.entries(shape)) await page.fill(`#${key}`, String(value));
        assert.deepEqual(await texts(page, "#fit-problems li"), [], `shape ${i}`);
        await pick(page, "unit", unit);
        await assertCleanDiagram(page, `shape ${i} in ${unit}`);
        await shootDiagram(page, `${viewport.name}-shape-${i}-${unit}`);
        await pick(page, "unit", "mm");
      }
    }
    assert.deepEqual(errors, []);
    await close();
  });
}

check("edits, options and problems", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  const problems = () => texts(page, "#fit-problems li");
  assert.deepEqual(await diagram(page), [
    "Top view, front at the bottom", "62 mm", "42 mm", "Board", "70 × 50 mm", "78.8 mm", "58.8 mm",
    "Section through the middle", "Lid lip3.5 mm", "Components18 mm", "Standoffs4 mm", "30.3 mm",
  ]);
  assert.equal(await page.locator('#diagram [data-view=top] [data-part=standoff]').count(), 4);

  await openOpening(page);
  const note = page.locator(".pb-opening[open] .pb-opening-end p");
  assert.match(await note.textContent(), /down to 11\.9 mm above the top of the board\.$/);
  await page.fill("#headroom", "20");
  assert.match(await note.textContent(), /down to 13\.9 mm above/, "a taller box lifts the notch");
  await page.fill("#headroom", "18");
  await page.fill("#boardLength", "90");
  assert.ok((await diagram(page)).includes("98.8 mm"), "the diagram follows at once");
  assert.equal(await page.locator("#presets [aria-pressed=true]").getAttribute("value"), "custom");
  await page.fill("#holeX", "80");
  assert.ok((await diagram(page)).includes("80 mm"));
  await page.fill("#holeX", "89");
  assert.match((await problems())[0], /^Hole spacing X is 89 mm\. On a board length of 90 mm/);
  assert.equal(await page.locator("#holeX").getAttribute("aria-invalid"), "true");
  assert.equal(await page.locator("#fit-word").textContent(), "Sizes do not fit");
  await assertDownloads(page, false, "holes outside of the board");
  assert.doesNotMatch(await page.locator("#code").textContent(), /fn build/);
  assert.equal(await page.locator("#problem-holeX").textContent(), (await problems())[0]);
  assert.equal(await page.locator("#holeX").getAttribute("aria-describedby"), "problem-holeX");
  await shoot(page, "desktop-light-problem");
  await page.fill("#holeX", "");
  assert.deepEqual(await problems(), ["Hole spacing X needs a number from 6 to 196 mm."]);
  await page.fill("#holeX", "80");
  assert.deepEqual(await problems(), []);

  await page.locator("#hasMount").uncheck();
  assert.equal(await page.locator('#diagram [data-part=standoff]').count(), 0);
  assert.equal(await page.locator("#holeX").isVisible(), false);
  assert.ok(!(await diagram(page)).some((own) => own.startsWith("Standoffs")));
  await page.click(".pb-opening[open] button");
  assert.equal(await page.locator('#diagram [data-part=opening]').count(), 0);
  assert.equal(await page.evaluate(() => document.activeElement.id), "add-opening", "the focus stays in the form");
  await openMore(page);
  assert.ok(await page.locator('#diagram [data-part=vent]').count() > 5);
  await page.locator("#hasVents").uncheck();
  assert.equal(await page.locator('#diagram [data-part=vent]').count(), 0);

  await page.click('#presets button[value="pi-pico"]');
  assert.deepEqual([await page.inputValue("#holeX"), await page.inputValue("#holeY")], ["11.4", "47"]);
  assert.equal(await page.locator("#hasMount").isChecked(), true);
  assert.equal(await page.locator('input[name="screw"][value="M2"]').isChecked(), true);
  assert.equal(await page.locator("#hasVents").isChecked(), false, "a preset keeps the lid");
  await pick(page, "screw", "custom");
  await page.fill("#screw", "5");
  assert.deepEqual(await problems(), ["Screw diameter is 5 mm. Enter 1.6 to 4 mm."]);
  await page.fill("#screw", "1.8");
  assert.equal(await page.locator("#screw-note").textContent(), "1.51 mm pilot hole, so the screw cuts its own thread. Use screws up to 5 mm long.");

  await page.click('#presets button[value="proto-70"]');
  await pick(page, "unit", "in");
  assert.equal(await page.inputValue("#boardLength"), "2.756");
  assert.deepEqual(await page.locator("#presets [aria-pressed=true]").evaluate((own) => [own.innerText.split("\n"), own.ariaLabel]),
    [["Protoboard", "2.76 × 1.97"], "Protoboard, 2.76 by 1.97 in"]);
  assert.ok((await diagram(page)).includes("2.756 × 1.969 in"));
  assert.equal(await page.locator(".gen-unit i").first().textContent(), "in");
  await page.fill("#boardLength", "3");
  assert.ok((await diagram(page)).includes("3 × 1.969 in"));
  await pick(page, "unit", "mm");
  assert.equal(await page.inputValue("#boardLength"), "76.2");
  assert.equal(await page.inputValue("#holeX"), "62");

  await page.fill("#corner", "12");
  assert.match((await texts(page, "#fit-notes li"))[0], /^Corner radius reduced from 12 mm to /);
  await pick(page, "bed", "180");
  await page.fill("#boardLength", "190");
  assert.match((await problems())[0], /18\.8 mm more than the 180 mm printer bed\.$/);
  assert.deepEqual(errors, []);
  await close();
});

if (engine) check("files, camera and rebuilds", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  await settled(page);
  await assertFilesMatch(page, "project-box-70x50mm", "default");
  await page.click("#model-tab");

  const start = await viewOf(page);
  const box = await page.locator("#model-view").boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 120, box.y + box.height / 2 + 30, { steps: 6 });
  await page.mouse.up();
  await page.waitForTimeout(500);
  const turned = await viewOf(page);
  assert.equal(start.camera, null);
  assert.ok(turned.camera, "a drag turns the model");
  await openMore(page);
  await page.fill("#headroom", "25");
  await assertDownloads(page, false, "while it rebuilds");
  await settled(page);
  const same = await viewOf(page);
  assert.ok(Math.abs(same.camera.yaw - turned.camera.yaw) < 1e-3, "the camera stays through an edit");
  assert.equal(same.link, turned.link, "the lid stays lifted");
  assert.match(await assertFilesMatch(page, "project-box-70x50mm", "taller"), /input headroom: Length = 25mm/);

  for (const fit of ["Snug", "Loose"]) {
    await pick(page, "fit", fit);
    await settled(page);
    assert.match(await assertFilesMatch(page, "project-box-70x50mm", fit), new RegExp(`input fit: Fit = \\.${fit}`));
    assert.match(await page.locator("#checks").textContent(), new RegExp(`Lid gap: ${{ Snug: 0.1, Loose: 0.3 }[fit]} mm on each side`));
  }
  await page.locator("#hasMount").uncheck();
  await openOpening(page);
  await page.click(".pb-opening[open] button");
  await page.locator("#hasVents").uncheck();
  await settled(page);
  assert.doesNotMatch(await assertFilesMatch(page, "project-box-70x50mm", "plain box"), /standoff|opening_|vent/i);

  await page.click('#presets button[value="pi-pico"]');
  await pick(page, "unit", "in");
  await settled(page);
  assert.match(await assertFilesMatch(page, "project-box-21x51mm", "Pico in inches"), /input hole_x: Length = 11\.4mm/);
  await pick(page, "unit", "mm");
  await settled(page);
  await assertDownloads(page, true, "back in millimeters");

  await page.fill("#clearance", "0");
  await settled(page, "blocked");
  await assertDownloads(page, false, "blocked");
  assert.equal(await page.locator("#model-stale").innerText(), "Last box that fits");
  for (const clearance of ["2", "2.5", "3", "3.5"]) {
    await page.fill("#clearance", clearance);
    await page.waitForTimeout(150);
  }
  await settled(page);
  assert.match(await assertFilesMatch(page, "project-box-21x51mm", "last of many edits"), /input clearance: Length = 3\.5mm/);
  assert.deepEqual(errors, []);
  await close();
});

check("openings", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  const rows = () => page.locator(".pb-opening summary").evaluateAll((all) => all.map((own) => own.innerText.split("\n").filter(Boolean).join(" ")));
  assert.deepEqual(await rows(), ["Front wall Rim notch, 10 × 8 mm"]);
  assert.equal(await page.locator(".pb-opening[open]").count(), 0, "the default form is short");
  await page.click("#add-opening");
  assert.deepEqual(await rows(), ["1 Front wall Rim notch, 10 × 8 mm", "2 Left wall Slot, 13 × 7 mm"]);
  assert.deepEqual(await texts(page, "#fit-problems li"), [], "a new opening fits");
  assert.equal(await page.locator('#diagram [data-view=top] [data-part=opening][data-wall=left]').count(), 1);
  assert.equal(await page.locator("#diagram [data-part=badge]").count(), 2);
  await pickOpening(page, "shape", "round");
  await fillOpening(page, "diameter", 6);
  await pickOpening(page, "wall", "front");
  assert.equal(await page.locator('.pb-opening[open] input[id$="-width"]').isVisible(), false);
  assert.deepEqual(await rows(), ["1 Front wall Rim notch, 10 × 8 mm", "2 Front wall Round hole, 6 mm"]);
  assert.equal(await page.locator('#diagram [data-view=top] [data-part=opening][data-wall=front]').count(), 2);

  await fillOpening(page, "above", 10);
  const [message] = await texts(page, "#fit-problems li");
  assert.match(message, /^Openings 1 and 2 overlap\./);
  assert.equal(await page.locator(".pb-opening .pb-error").first().textContent(), message);
  assert.equal(await page.locator('.pb-opening[open] input[id$="-at"]').getAttribute("aria-invalid"), "true");
  assert.equal(await page.locator("#diagram [data-view=top] [data-refused=true]").count(), 2, "the diagram marks both");
  await shoot(page, "desktop-light-openings-overlap");
  await fillOpening(page, "at", 14);
  await fillOpening(page, "above", 1);
  assert.deepEqual(await texts(page, "#fit-problems li"), []);

  await pick(page, "unit", "in");
  assert.equal(await page.inputValue('.pb-opening[open] input[id$="-diameter"]'), "0.236");
  await pick(page, "unit", "mm");
  await page.locator(".pb-opening[open] button").click();
  assert.deepEqual(await rows(), ["Front wall Rim notch, 10 × 8 mm"]);
  while (await page.locator("#add-opening").isEnabled()) await page.click("#add-opening");
  assert.equal(await page.locator(".pb-opening").count(), MOST_OPENINGS);
  await page.click('#presets button[value="proto-70"]');
  assert.deepEqual(await rows(), ["Front wall Rim notch, 10 × 8 mm"], "a preset brings its own openings");
  assert.deepEqual(errors, []);
  await close();
});

check("side openings in the section", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  const cut = page.locator("#diagram [data-view=section] [data-part=opening][data-wall=left] rect");
  const above = page.locator("#diagram [data-view=top] [data-part=opening][data-wall=left]");
  const heightOf = async () => Number(await cut.getAttribute("height"));
  await page.click("#add-opening");
  assert.equal(await cut.count(), 1, "a slot in the middle of the wall");
  const fullSlot = await heightOf();
  for (const [at, count] of [[10, 0], [-10, 0], [6.5, 0], [6.4, 1], [-6.4, 1]]) {
    await fillOpening(page, "at", at);
    assert.deepEqual(await texts(page, "#fit-problems li"), [], `at ${at}`);
    assert.equal(await cut.count(), count, `a 13 mm slot at ${at} in the section`);
    assert.equal(await above.count(), 1, `a 13 mm slot at ${at} from above`);
  }
  assert.ok(Math.abs(await heightOf() / fullSlot - (7 - 2 * (0.8 - Math.sqrt(0.8 ** 2 - 0.7 ** 2))) / 7) < 0.01, "an off-center slot narrows at its rounded corners");
  await pickOpening(page, "shape", "notch");
  await fillOpening(page, "at", 0);
  const fullNotch = await heightOf();
  await fillOpening(page, "at", 6);
  assert.ok(Math.abs(await heightOf() / fullNotch - (8 - (2 - Math.sqrt(2 ** 2 - 1.5 ** 2))) / 8) < 0.01, "an off-center notch lifts at its rounded bottom corners");
  await pickOpening(page, "shape", "round");
  await fillOpening(page, "diameter", 10);
  await fillOpening(page, "at", 0);
  const whole = await heightOf();
  await fillOpening(page, "at", 3);
  assert.ok(Math.abs(await heightOf() / whole - 0.8) < 0.01, "the cut beside the middle of a round hole is shorter");
  assert.deepEqual(errors, []);
  await close();
});

check("two problems of one field", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[2]);
  await page.click('#presets button[value="pi-pico"]');
  await openOpening(page);
  await pickOpening(page, "shape", "round");
  await fillOpening(page, "diameter", 40);
  const expected = [
    "The opening is 40 mm wide. The front wall has room for 17.8 mm between its corners.",
    "The opening is 40 mm high. There is room for 13 mm between the floor and the lid lip.",
  ];
  const nearField = page.locator(".pb-opening[open] .gen-fields ~ .pb-error");
  assert.deepEqual(await texts(page, "#fit-problems li"), expected);
  assert.deepEqual(await nearField.allTextContents(), expected);
  assert.deepEqual(await nearField.evaluateAll((all) => all.map((own) => own.checkVisibility())), [true, true]);
  const described = () => page.locator('.pb-opening[open] input[id$="-diameter"]').evaluate((own) =>
    (own.getAttribute("aria-describedby") ?? "").split(" ").filter(Boolean).map((id) => [document.querySelectorAll(`[id="${id}"]`).length, document.getElementById(id)?.textContent]));
  assert.deepEqual(await described(), expected.map((message) => [1, message]));
  await fillOpening(page, "diameter", 15);
  assert.deepEqual(await described(), [[1, expected[1].replace("40 mm high", "15 mm high")]]);
  await fillOpening(page, "diameter", 6);
  assert.deepEqual(await described(), []);
  assert.equal(await nearField.count(), 0);
  assert.deepEqual(errors, []);
  await close();
});

if (engine) check("checks of a size outside the source", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  await settled(page);
  await page.click("#checks-tab");
  const source = await page.locator("#code").textContent();
  assert.match(await page.locator("#checks").textContent(), /Screw length: up to 5\.6 mm through a 1\.6 mm board/);
  await page.fill("#boardThickness", "0.6");
  assert.equal(await page.locator("#results").getAttribute("data-build"), "ready", "nothing to build again");
  assert.equal(await page.locator("#code").textContent(), source);
  const checks = await page.locator("#checks").textContent();
  assert.match(checks, /Screw length: up to 4\.6 mm through a 0\.6 mm board/);
  assert.doesNotMatch(checks, /5\.6 mm/);
  assert.deepEqual(errors, []);
  await close();
});

check("mounts, lid and tabs", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  const isShown = (id) => page.locator(`#${id}`).isVisible();
  assert.deepEqual([await isShown("offsetX"), await isShown("grip"), await isShown("lid-screws"), await isShown("tab-screws")], [false, false, false, false]);
  await pick(page, "mount", "offset");
  await page.fill("#offsetX", "-2");
  const middles = await page.locator("#diagram [data-view=top] [data-part=standoff] .dia-post").evaluateAll((all) => all.map((own) => Number(own.getAttribute("cx"))));
  const board = await page.locator("#diagram [data-view=top] [data-part=board] rect").evaluate((own) => Number(own.getAttribute("x")) + Number(own.getAttribute("width")) / 2);
  assert.ok((Math.min(...middles) + Math.max(...middles)) / 2 < board - 5, "the holes move to the left");
  await page.fill("#offsetX", "-9");
  assert.match((await texts(page, "#fit-problems li"))[0], /^Offset X puts holes past the edge of the board\./);
  assert.equal(await page.locator("#problem-offsetX").isVisible(), false, "a wide window shows the problem once, in the results");

  await pick(page, "mount", "supports");
  assert.deepEqual(await texts(page, "#fit-problems li"), []);
  assert.deepEqual([await isShown("holeX"), await isShown("grip"), await isShown("screws")], [false, true, false]);
  assert.equal(await page.locator("#diagram [data-view=top] [data-part=support]").count(), 4);
  assert.equal(await page.locator("#mount-key").textContent(), "Supports");

  await pick(page, "tabs", "two");
  assert.equal(await page.locator("#fit-size").textContent(), "105.8 × 58.8 × 30.3 mm with lid and tabs");
  assert.equal(await page.locator("#diagram [data-view=top] [data-part=tab]").count(), 2);
  await pick(page, "tabs", "four");
  assert.equal(await page.locator("#diagram [data-view=top] [data-part=tab]").count(), 4);
  await pick(page, "lid", "screws");
  assert.equal(await page.locator("#diagram [data-view=top] [data-part=lid-screw]").count(), 4);
  assert.match((await texts(page, "#fit-notes li"))[0], /^Side clearance raised from 2 mm/);
  assert.equal(await page.locator("#clearance-note").textContent(), "The box uses 4.9 mm of side clearance to make room for the lid screws.");
  assert.match(await page.locator("#lid-note").textContent(), /^Use four M3 countersunk screws, 7 to 12 mm long/);
  assert.equal(await isShown("tab-screws"), true);
  await assertCleanDiagram(page, "every option");

  await pick(page, "bed", "180");
  await page.click('#presets button[value="proto-80"]');
  await page.fill("#boardLength", "150");
  assert.match((await texts(page, "#fit-problems li"))[0], /long with its tabs, .* more than the 180 mm printer bed\.$/);
  await pick(page, "tabs", "none");
  assert.deepEqual(await texts(page, "#fit-problems li"), []);
  assert.deepEqual(errors, []);
  await close();
});

check("live prompt", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[2]);
  const start = await promptOf(page);
  assert.ok(start.includes("https://feruscad.com/tools/project-box/starter.fcad"));
  await pick(page, "unit", "in");
  assert.equal(await promptOf(page), start, "another unit is the same box");
  await pick(page, "unit", "mm");

  await page.fill("#boardLength", "90");
  await page.fill("#holeX", "80");
  await page.click("#add-opening");
  await pick(page, "lid", "screws");
  await pick(page, "tabs", "two");
  const own = await promptOf(page);
  const source = await page.locator("#code").textContent();
  assert.ok(own.includes(`2. Save the current model below as project-box-90x50mm.fcad and edit it:\n\`\`\`fcad\n${source.trimEnd()}\n\`\`\``), own);
  assert.ok(!own.includes("starter.fcad"));
  for (const words of [
    "- Board: 90 × 50 × 1.6 mm", "Hole spacing 80 × 42 mm, centered on the board", "- Opening 2: 13 × 7 mm slot in the left wall, centered",
    "- Lid: held by screws, four M3 countersunk screws", "- Mounting tabs: 2, with 4.5 mm holes for M4 screws", "- Printer bed: 256 × 256 mm",
    "My request (replace this with your own):", "ask me before you install", 'feruscad check project-box-90x50mm.fcad', "--step project-box-90x50mm.step",
  ]) assert.ok(own.includes(words), `the prompt has "${words}":\n${own}`);
  await page.click("#agent summary");
  const spare = await page.locator("#prompt").evaluate((node) => [node.scrollWidth - node.clientWidth, document.documentElement.scrollWidth - document.documentElement.clientWidth]);
  assert.deepEqual(spare, [0, 0], "the prompt wraps");
  await shoot(page, "phone-light-prompt", { fullPage: true });

  await pick(page, "bed", "180");
  const small = await promptOf(page);
  assert.ok(small.includes("- Printer bed: 180 × 180 mm") && small.includes('feruscad export project-box-90x50mm.fcad --printer project-box-90x50mm-printer.json'), small);
  await pick(page, "bed", "256");
  assert.equal(await promptOf(page), own);

  await page.fill("#holeX", "95");
  const blocked = await promptOf(page);
  const [problem] = await texts(page, "#fit-problems li");
  assert.ok(blocked.includes(`These sizes do not go together yet:\n- ${problem}`), blocked);
  assert.ok(blocked.includes("hole spacing x 95 mm"), blocked);
  assert.ok(blocked.includes("https://feruscad.com/tools/project-box/starter.fcad"));
  assert.doesNotMatch(blocked, /fn build/);
  await page.fill("#holeX", "wide");
  assert.ok((await promptOf(page)).includes('hole spacing x "wide" (not a number)'));

  await pick(page, "lid", "push");
  await pick(page, "tabs", "none");
  await page.click('#presets button[value="proto-70"]');
  assert.equal(await promptOf(page), start, "back at the start the prompt is too");
  assert.deepEqual(errors, []);
  await close();
});

if (engine) check("files of every option", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0]);
  await settled(page);
  const links = () => page.evaluate(() => ["get-3mf", "get-step", "get-fcad"].map((id) => document.getElementById(id).href));
  const before = await links();
  await page.click("#add-opening");
  await pick(page, "lid", "screws");
  await pick(page, "lidThread", "insert");
  await pick(page, "tabs", "four");
  for (const mount of ["offset", "supports", "centered"]) {
    await pick(page, "mount", mount);
    await settled(page);
    const source = await assertFilesMatch(page, "project-box-70x50mm", mount);
    assert.match(source, /input opening_2_width: Length = 13mm/);
    assert.match(source, /input lid_bore: Length = 4mm/);
    assert.match(source, /input tab_hole: Length = 4\.5mm/);
    assert.match(source, { offset: /input offset_x/, supports: /input grip/, centered: /input hole_x/ }[mount]);
  }
  const gone = await page.evaluate((urls) => Promise.all(urls.map((url) => fetch(url).then(() => false, () => true))), before);
  assert.deepEqual(gone, [true, true, true], "the files of older boxes are let go");
  errors.splice(0, errors.length, ...errors.filter((own) => !/ERR_FILE_NOT_FOUND/.test(own)));
  await page.click("#model-tab");
  await modelShown(page);
  assert.ok(await colorsInModel(page) > 12, "the 3D view shows the box");
  await shoot(page, "desktop-light-all-3d");
  await page.click("#checks-tab");
  assert.equal(await page.locator(".check-badge").textContent(), "All checks passed");
  await shoot(page, "desktop-light-all-checks");
  assert.deepEqual(errors, []);
  await close();
});

for (const viewport of [VIEWPORTS[0], VIEWPORTS[2]]) {
  for (const colorScheme of ["light", "dark"]) {
    const label = `every option on ${viewport.name} ${colorScheme}`;
    check(label, async () => {
      const { page, errors, close } = await openPage(viewport, { colorScheme });
      await pick(page, "mount", "offset");
      await page.fill("#offsetX", "-2");
      await page.click("#add-opening");
      await page.click("#add-opening");
      await pickOpening(page, "shape", "round");
      await fillOpening(page, "diameter", 8);
      await pick(page, "lid", "screws");
      await pick(page, "tabs", "four");
      assert.deepEqual(await texts(page, "#fit-problems li"), [], label);
      await assertCleanDiagram(page, label);
      await assertFrame(page, viewport, label);
      if (engine) await settled(page);
      await page.evaluate(() => scrollTo(0, 0));
      await shoot(page, `${viewport.name}-${colorScheme}-all-full`, { fullPage: true });
      await page.locator("#results").evaluate((own) => own.scrollIntoView());
      await shoot(page, `${viewport.name}-${colorScheme}-all-diagram`);
      assert.deepEqual(errors, [], label);
      await close();
    });
  }
}

if (engine) check("failed load and retry", async () => {
  let isOffline = true;
  const { page, close } = await openPage(VIEWPORTS[2], {
    before: (own) => own.route("**/feruscad_model.wasm.gz", (route) => (isOffline ? route.abort() : route.fallback())),
  });
  await settled(page, "failed");
  await assertDownloads(page, false, "offline");
  assert.deepEqual(await texts(page, "#fit-problems li"), ["The model could not be built. Check your connection, then try again or reload the page."]);
  await assertFrame(page, VIEWPORTS[2], "offline");
  isOffline = false;
  await page.click("#retry");
  await settled(page);
  await assertDownloads(page, true, "after a retry");
  await close();
});

if (engine) check("failed checks after a first view and retry", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[0], {
    before: (own) => own.addInitScript(() => {
      const Original = window.Worker;
      let isBroken = true;
      window.Worker = class extends Original {
        set onmessage(run) {
          super.onmessage = (event) => {
            const { protocol, id, op } = event.data;
            const isLost = op === "finish" && isBroken;
            if (isLost) isBroken = false;
            run(isLost ? { data: { protocol, id, op, error: "The checks were lost" } } : event);
          };
        }
      };
    }),
  });
  const view = page.locator("#model-view");
  const visibility = () => view.evaluate((own) => getComputedStyle(own).visibility);
  await page.click("#model-tab");
  await settled(page, "failed");
  await assertDownloads(page, false, "lost checks");
  assert.equal(await visibility(), "hidden", "a view without checks is taken away");
  await page.click("#retry");
  await settled(page);
  await assertDownloads(page, true, "after a retry");
  assert.equal(await visibility(), "visible", "the retry brings the view back");
  await modelShown(page);
  assert.ok(await view.evaluate((own) => own.contentWindow.fcadViewer.swaps) > 0, "the same page shows the new model");
  assert.ok(await colorsInModel(page) > 12, "the 3D view shows the box");
  assert.deepEqual(errors, []);
  await close();
});

for (const viewport of [VIEWPORTS[0], VIEWPORTS[2]]) {
  check(`starter and agent prompt on ${viewport.name}`, async () => {
    const { page, errors, close } = await openPage(viewport);
    await page.waitForFunction(() => document.getElementById("code").textContent.includes("fn build"));
    await assertStarter(page, "project-box");
    await assertAgentPrompt(page, "project-box", viewport.name);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
    assert.deepEqual(errors, []);
    await close();
  });
}

check("dock and tabs", async () => {
  const { page, errors, close } = await openPage(VIEWPORTS[2]);
  assert.match(await page.locator("#dock").innerText(), /View diagram/);
  assert.equal(await page.locator("#dock-arrow").textContent(), "↓");
  await page.locator(".gen-guide").scrollIntoViewIfNeeded();
  assert.match(await page.locator("#dock").innerText(), /Board fits/);
  await page.waitForFunction(() => document.getElementById("dock-arrow").textContent === "↑");
  await page.fill("#holeY", "49");
  assert.match(await page.locator("#problem-holeY").innerText(), /^Hole spacing Y is 49 mm\./, "a phone shows the problem at its field");
  await page.locator("#holeY").scrollIntoViewIfNeeded();
  await shoot(page, "phone-light-problem");
  await page.fill("#holeY", "42");
  await page.locator("#holeY").blur();
  await page.evaluate(() => scrollTo({ top: 0, behavior: "instant" }));
  await page.click("#dock");
  await page.waitForFunction(() => Math.abs(document.getElementById("results").getBoundingClientRect().top - 24) < 1);
  await page.locator("#diagram-tab").focus();
  await page.keyboard.press("ArrowRight");
  assert.equal(await page.locator("#model-tab").getAttribute("aria-selected"), "true");
  await page.click("#code-tab");
  await page.evaluate(() => scrollTo({ top: 0, behavior: "instant" }));
  await page.click("#dock");
  await assertOneView(page, "diagram", "the dock link shows what it names");
  assert.deepEqual(errors, []);
  await close();
});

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
  else console.log(engine ? "project box: all passed" : "project box: passed without demos/feruscad_model.wasm.gz, so no model was built");
} finally {
  await browser.close();
  server.close();
}
