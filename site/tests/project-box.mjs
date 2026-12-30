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
import { planBox } from "../tools/project-box/box.js";
import { readChecks } from "../tools/project-box/checks.js";
import { FITS, LENGTHS, PRESETS, SCREWS, UNITS, mm, newForm, parseConfig, units, withPreset, withText, withUnit } from "../tools/project-box/config.js";
import { fcadSource } from "../tools/project-box/fcad.js";

const SITE_DIR = resolve("site");
const PAGE = "/tools/project-box/";
const ENGINE = join(SITE_DIR, "demos", "feruscad_model.wasm.gz");
const SCREENSHOT_DIR = process.env.SCREENSHOT_DIR ? resolve(process.env.SCREENSHOT_DIR) : "";
if (SCREENSHOT_DIR) mkdirSync(SCREENSHOT_DIR, { recursive: true });
const hasEngine = existsSync(ENGINE);

const passed = (name) => console.log(`ok ${name}`);

const wordsFor = (unit) => ({
  text: (length) => `${UNITS[unit].show(length)} ${unit}`,
  size: (...lengths) => `${lengths.map(UNITS[unit].show).join(" × ")} ${unit}`,
});
const { text, size } = wordsFor("mm");

const presetForm = (id, changes = {}) => ({ ...withPreset(newForm(), PRESETS.find((own) => own.id === id)), ...changes });
const typed = (form, lengths) => Object.entries(lengths).reduce((own, [key, value]) => withText(own, key, String(value)), form);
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
    const { board, standoffs, fits, notes } = planOf(presetForm(preset.id));
    assert.ok(fits, preset.id);
    assert.deepEqual(notes, [], preset.id);
    return [preset.id, [board.length, board.width, standoffs.holeX, standoffs.holeY, standoffs.screw.size].map((own) => own / 100)];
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
  assert.deepEqual(messagesOf(typed(form, { notchDepth: 25 })), ["The cable notch is 25 mm deep. It can go down 24.5 mm before it reaches the floor."]);
  assert.deepEqual(messagesOf(typed(form, { notchAt: 40 })), ["The cable notch runs into a corner. Move it to within 28.4 mm of the middle."]);
  assert.deepEqual(messagesOf(typed(form, { notchAt: -28.4 })), []);
  assert.deepEqual(messagesOf(typed(presetForm("pi-pico"), { notchWidth: 20 })), ["The cable notch is 20 mm wide. The front wall has room for 17.8 mm between its corners."]);
  const large = { boardLength: 190, holeX: 180 };
  assert.deepEqual(messagesOf(typed({ ...form, bed: "180" }, large)), ["The box is 198.8 mm long, 18.8 mm more than the 180 mm printer bed."]);
  assert.deepEqual(messagesOf(typed(form, large)), []);
  assert.deepEqual(messagesOf(typed({ ...form, hasStandoffs: false, hasNotch: false }, { holeX: "", notchDepth: 999 })), [], "what is off is not read");
  const tight = planOf(typed(form, { clearance: 0.5, corner: 12, holeX: 60, holeY: 40 }));
  assert.equal(tight.corner, units(3));
  assert.deepEqual(tight.notes, ["Corner radius reduced from 12 mm to 3 mm to clear the board and standoffs."]);
  assert.deepEqual(planOf({ ...form, bed: "180" }).notes, []);
}
passed("problems and notes");

/* ---- the program */

const engine = hasEngine ? await loadModelWasm(gunzipSync(readFileSync(ENGINE))) : null;

function tryBuild(plan) {
  const side = Number(mm(plan.bed));
  const preview = engine.preview({ name: "project-box", bed_mm: [side, side, side] }, fcadSource(plan));
  return preview.ok ? engine.finish(preview.build) : { ok: false, summary: preview.summary };
}

function assertCleanBuild(plan, label) {
  const { ok, summary, threemfBytes } = tryBuild(plan);
  assert.ok(ok, `${label}: ${summary.errors} ${summary.check_text}`);
  assert.deepEqual(summary.warnings, [], label);
  assert.doesNotMatch(summary.check_text, /^(?:warns|warning)/m, label);
  const { outside, wall, lip } = plan;
  assert.deepEqual(summary.parts.map((part) => [part.name, ...part.bounds_mm.map(units)]),
    [["box", outside.x, outside.y, outside.z], ["lid", outside.x, outside.y, wall + lip]], label);
  const { problems, warnings, facts } = readChecks(summary, plan, { text, size });
  assert.deepEqual([problems, warnings], [[], []], label);
  const [, asked, measured] = /^Lid gap: ([\d.]+) mm on each side .* measured ([\d.]+) mm/m.exec(facts.join("\n")) ?? [];
  assert.equal(units(Number(asked)), plan.fit.gap, label);
  assert.ok(Math.abs(units(Number(measured)) - plan.fit.gap) <= 2, `${label}: ${facts}`);
  assert.ok(facts.includes("Box and lid print without supports"), label);
  assert.ok(threemfBytes.length > 1000, label);
  return facts;
}

const BOOLEANS = [true, false];
/** A port notch of a Raspberry Pi would cut the floor of a box whose board lies on it */
const looseBoard = (form) => (form.hasStandoffs ? form : typed(form, { notchDepth: 8 }));
const variants = PRESETS.flatMap(({ id }) => BOOLEANS.flatMap((hasStandoffs) => BOOLEANS.flatMap((hasVents) =>
  BOOLEANS.flatMap((hasNotch) => FITS.map((fit) => ({
    label: `${id} standoffs ${hasStandoffs} vents ${hasVents} notch ${hasNotch} ${fit.id}`,
    plan: planOf(looseBoard(presetForm(id, { hasStandoffs, hasVents, hasNotch, fit: fit.id }))),
  }))))));

function randomFrom(seed) {
  let state = seed;
  return (least, most, step = 1) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    const steps = Math.floor((most - least) / step);
    return Number((least + Math.floor((state / 2 ** 32) * (steps + 1)) * step).toFixed(2));
  };
}

if (engine) {
  for (const { label, plan } of variants) assertCleanBuild(plan, label);
  passed(`${variants.length} combinations of presets, options and fits`);

  const facts = assertCleanBuild(planOf(presetForm("pi-zero")), "Pi Zero");
  assert.ok(facts.includes("Cable notch: 12 mm wide, open at the rim, down to 1.5 mm below the underside of the board"), String(facts));
  assert.ok(facts.includes("Screw length: up to 5.6 mm through a 1.6 mm board"), String(facts));
  assert.ok(facts.includes("Standoffs: 6.5 mm across, 2.1 mm pilot hole for an M2.5 screw, 2.2 mm wall"), String(facts));
  assert.match(tryBuild(planOf(newForm())).summary.check_text, /holds clearance:box\+lid\S*: 0\.\d+mm .*sliding fit/);

  const counts = { fits: 0, refused: 0 };
  for (let seed = 1; seed <= 110; seed += 1) {
    const random = randomFrom(seed);
    const [boardLength, boardWidth] = [random(20, 200, 0.5), random(20, 200, 0.5)];
    const span = (key, step = 0.1) => random(LENGTHS[key].min, LENGTHS[key].max, step);
    const form = typed({
      ...newForm(),
      screw: [...SCREWS.map((own) => own.id), "custom"][random(0, 3)],
      hasStandoffs: random(0, 3) > 0, hasNotch: random(0, 3) > 0, hasVents: random(0, 1) > 0,
      fit: FITS[random(0, 2)].id, bed: ["256", "180"][random(0, 1)],
    }, {
      boardLength, boardWidth, screw: span("screw"), standoff: span("standoff"), headroom: span("headroom"),
      clearance: random(0.5, 5, 0.1), wall: span("wall"), corner: span("corner"), lip: span("lip"),
      holeX: Math.max(6, boardLength - random(3, 14, 0.1)).toFixed(2), holeY: Math.max(6, boardWidth - random(3, 14, 0.1)).toFixed(2),
      notchWidth: random(4, 30, 0.5), notchDepth: random(3, 30, 0.5), notchAt: random(-40, 40, 0.5),
    });
    const plan = planOf(form);
    if (plan.fits) {
      counts.fits += 1;
      assertCleanBuild(plan, `seed ${seed}`);
    } else {
      counts.refused += 1;
      const { ok, summary } = tryBuild(plan);
      assert.equal(ok, false, `seed ${seed}: the file accepts what the page refuses: ${plan.problems.map((own) => own.message)}`);
      assert.match(String(summary.errors), /the (?:board|mounting|standoffs|notch|box)\b/, `seed ${seed}`);
    }
  }
  assert.ok(counts.fits >= 25 && counts.refused >= 25, JSON.stringify(counts));
  passed(`made-up boxes: ${counts.fits} built, ${counts.refused} refused by the page and by the file`);
}

if (process.env.FERUSCAD_BIN) {
  const run = (...args) => execFileSync(process.env.FERUSCAD_BIN, args, { encoding: "utf8" });
  const folder = mkdtempSync(join(tmpdir(), "project-box-"));
  try {
    for (const preset of PRESETS) {
      const file = join(folder, `${preset.id}.fcad`);
      writeFileSync(file, fcadSource(planOf(presetForm(preset.id))));
      run("fmt", "--check", file);
      run("test", file);
      assert.doesNotMatch(run("check", "--ends", "--builds", "0", file), /^warns|with \d+ warning/m, preset.id);
    }
  } finally {
    rmSync(folder, { recursive: true });
  }
  passed("command line: format, tests and range ends");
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
  for (const id of ["get-3mf", "get-fcad"]) {
    assert.equal(await page.locator(`#${id}`).getAttribute("aria-disabled"), isEnabled ? null : "true", `${label}: ${id}`);
    assert.equal(Boolean(await page.locator(`#${id}`).getAttribute("href")), isEnabled, `${label}: ${id} link`);
  }
}

async function download(page, id) {
  const [file] = await Promise.all([page.waitForEvent("download"), page.click(`#${id}`)]);
  return { name: file.suggestedFilename(), bytes: readFileSync(await file.path()) };
}

function modelOf(threemf) {
  const folder = mkdtempSync(join(tmpdir(), "project-box-"));
  try {
    const file = join(folder, "model.3mf");
    writeFileSync(file, threemf);
    execFileSync("unzip", ["-tq", file]);
    return execFileSync("unzip", ["-p", file, "3D/3dmodel.model"], { encoding: "utf8", maxBuffer: 1 << 28 });
  } finally {
    rmSync(folder, { recursive: true });
  }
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
  const again = engine.finish(engine.preview({ name: "project-box", bed_mm: [side, side, side] }, shown).build);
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
        if (!viewport.isPhone) return;
        await page.locator("#results").evaluate((own) => own.scrollIntoView());
        await page.waitForSelector("#dock[hidden]", { state: "attached" });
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
        { boardLength: 200, boardWidth: 20, clearance: 2, headroom: 5, holeX: 190, holeY: 12, standoff: 2, notchDepth: 3 },
        { boardLength: 20, boardWidth: 200, clearance: 2, headroom: 80, holeX: 12, holeY: 190, standoff: 20, notchWidth: 5 },
        { boardLength: 200, boardWidth: 200, clearance: 15, headroom: 5, holeX: 190, holeY: 190, standoff: 2 },
        { boardLength: 20, boardWidth: 20, clearance: 15, headroom: 80, holeX: 12, holeY: 12, standoff: 2 },
      ];
      for (const [i, shape] of shapes.entries()) {
        await page.click('#presets button[value="proto-70"]');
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
    "Top view without lid", "62 mm", "42 mm", "Board", "70 × 50 mm", "78.8 mm", "58.8 mm",
    "Section through the middle", "Lid lip3.5 mm", "Components18 mm", "Standoffs4 mm", "30.3 mm",
  ]);
  assert.equal(await page.locator('#diagram [data-view=top] [data-part=standoff]').count(), 4);

  assert.match(await page.locator("#notch-note").textContent(), /goes down to 13\.5 mm above the underside of the board\.$/);
  await page.fill("#headroom", "20");
  assert.match(await page.locator("#notch-note").textContent(), /goes down to 15\.5 mm above/, "a taller box lifts the notch");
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

  await page.locator("#hasStandoffs").uncheck();
  assert.equal(await page.locator('#diagram [data-part=standoff]').count(), 0);
  assert.equal(await page.locator("#holeX").isVisible(), false);
  assert.ok(!(await diagram(page)).some((own) => own.startsWith("Standoffs")));
  await page.locator("#hasNotch").uncheck();
  assert.equal(await page.locator('#diagram [data-part=notch]').count(), 0);
  await openMore(page);
  assert.ok(await page.locator('#diagram [data-part=vent]').count() > 5);
  await page.locator("#hasVents").uncheck();
  assert.equal(await page.locator('#diagram [data-part=vent]').count(), 0);

  await page.click('#presets button[value="pi-pico"]');
  assert.deepEqual([await page.inputValue("#holeX"), await page.inputValue("#holeY")], ["11.4", "47"]);
  assert.equal(await page.locator("#hasStandoffs").isChecked(), true);
  assert.equal(await page.locator('input[name="screw"][value="M2"]').isChecked(), true);
  assert.equal(await page.locator("#hasVents").isChecked(), false, "a preset keeps the lid");
  await pick(page, "screw", "custom");
  await page.fill("#screw", "5");
  assert.deepEqual(await problems(), ["Screw diameter is 5 mm. Enter 1.6 to 4 mm."]);
  await page.fill("#screw", "1.8");
  assert.equal(await page.locator("#screw-note").textContent(), "1.51 mm pilot hole, so the screw cuts its own thread. Use screws up to 5.6 mm long with a 1.6 mm board.");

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
  await page.locator("#hasStandoffs").uncheck();
  await page.locator("#hasNotch").uncheck();
  await page.locator("#hasVents").uncheck();
  await settled(page);
  assert.doesNotMatch(await assertFilesMatch(page, "project-box-70x50mm", "plain box"), /standoff|notch|vent/i);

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
  await page.waitForSelector("#dock:not([hidden])");
  assert.match(await page.locator("#dock").innerText(), /Board fits/);
  await page.waitForFunction(() => document.getElementById("dock-arrow").textContent === "↑");
  await page.fill("#holeY", "49");
  assert.match(await page.locator("#problem-holeY").innerText(), /^Hole spacing Y is 49 mm\./, "a phone shows the problem at its field");
  await page.locator("#holeY").scrollIntoViewIfNeeded();
  await shoot(page, "phone-light-problem");
  await page.fill("#holeY", "42");
  await page.locator(".gen-guide").scrollIntoViewIfNeeded();
  await page.waitForSelector("#dock:not([hidden])");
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
