import { createModelClient, SupersededError } from "../../demos/model-client.js";
import { copyOnPress } from "../copy.js";
import { PILOT_SHARE, planBox } from "./box.js";
import { lidScrews, openingReach, readChecks } from "./checks.js";
import {
  BEDS, CUSTOM_SCREW_ID, FITS, LIDS, LID_SCREWS, LID_THREADS, MOST_OPENINGS, MOUNTS, PRESETS, SCREWS, TABS, TAB_SCREWS, UNITS,
  mm, newForm, parseConfig, units, withNewOpening, withOpeningChoice, withOpeningText, withPreset, withText, withUnit, withoutOpening,
} from "./config.js";
import { drawDiagram } from "./diagram.js";
import { fcadSource } from "./fcad.js";
import { createOpenings } from "./openings.js";
import { boxPrompt, isStarter, unfinishedPrompt } from "./prompt.js";
import { createViewer } from "./viewer.js";

const BUILD_DELAY_MS = 120;
const PROGRESS_DELAY_MS = 320;
const BUILD_TIMEOUT_MS = 60_000;
const FILE_NAME = "project-box";

const byId = (id) => document.getElementById(id);
const wide = matchMedia("(min-width: 78rem)");
const viewer = createViewer(byId("model-view"));
const client = createModelClient({
  workerUrl: new URL("../../demos/model-worker.js", import.meta.url),
  wasmUrl: new URL("../../demos/feruscad_model.wasm.gz", import.meta.url).href,
  timeoutMs: BUILD_TIMEOUT_MS,
});

/* ---- the form */

let form = newForm();
let presetId = PRESETS[0].id;

const text = (length) => `${UNITS[form.unit].show(length)} ${form.unit}`;
const size = (...lengths) => `${lengths.map(UNITS[form.unit].show).join(" × ")} ${form.unit}`;
const words = { text, size };

function setText(node, value) {
  if (node.textContent !== value) node.textContent = value;
}

const choiceOf = (choices, id) => choices.find((own) => own.id === id);

function drawNotes() {
  const { mountHeight, boardThickness, wall, screw: customScrew } = form.lengths;
  const screw = choiceOf(SCREWS, form.screw);
  const diameter = screw ? units(screw.size) : customScrew.length;
  setText(byId("screw-note"), [
    diameter ? `${text(diameter * PILOT_SHARE)} pilot hole, so the screw cuts its own thread.` : "The screw cuts its own thread.",
    mountHeight.length && boardThickness.length && `Use screws up to ${text(mountHeight.length + boardThickness.length)} long.`,
  ].filter(Boolean).join(" "));
  const fit = choiceOf(FITS, form.fit);
  setText(byId("fit-note"), form.lid === "push" ? `${text(units(fit.gap))} gap on each side. ${fit.about}.` : `${text(units(fit.gap))} gap on each side of the lid lip.`);
  setText(byId("more-line"), `${wall.length === null ? "" : `${text(wall.length)} walls, `}${fit.id.toLowerCase()} fit${form.hasVents ? ", vents" : ""}`);
  const isRaised = plan !== null && plan.clearance > form.lengths.clearance.length;
  byId("clearance-note").hidden = !isRaised;
  if (isRaised) setText(byId("clearance-note"), `The box uses ${text(plan.clearance)} of side clearance to make room for the lid screws.`);
  setText(byId("preset-note"), choiceOf(PRESETS, presetId)?.note ?? "Measure your board and enter its sizes.");
  const { insert } = choiceOf(LID_THREADS, form.lidThread);
  setText(byId("lid-note"), [
    plan?.posts && `Use ${lidScrews(plan.posts)}.`,
    insert && `The holes fit inserts ${mm(units(insert.length))} mm long that need a ${mm(units(insert.bore))} mm hole.`,
  ].filter(Boolean).join(" "));
  setText(byId("tabs-note"), `${form.tabs === "two" ? "One on each side wall" : "Two on each side wall"}, level with the bottom of the box.`);
}

function drawPresetSizes() {
  for (const { id, name, lengths } of PRESETS) {
    const button = byId("presets").querySelector(`[value="${id}"]`);
    const [length, width] = [lengths.boardLength, lengths.boardWidth].map((own) => UNITS[form.unit].brief(units(own)));
    setText(button.querySelector("small"), `${length} × ${width}`);
    button.ariaLabel = `${name}, ${length} by ${width} ${form.unit}`;
  }
}

/** What the form shows and hides, by the names in `data-shown-by` and `data-hidden-by` */
const shownParts = () => ({
  hasMount: form.hasMount,
  hasHoles: form.hasMount && form.mount !== "supports",
  hasOffset: form.hasMount && form.mount === "offset",
  hasSupports: form.hasMount && form.mount === "supports",
  hasCustomScrew: form.screw === CUSTOM_SCREW_ID,
  hasOpenings: form.openings.length > 0,
  hasLidScrews: form.lid === "screws",
  hasTabs: form.tabs !== "none",
});

function drawOpenings() {
  openings.draw(form.openings, {
    unit: form.unit,
    size,
    reachOf: (id) => {
      const own = plan?.openings.find((opening) => opening.id === id);
      return own ? openingReach(own, plan, text) : "";
    },
  });
  byId("add-opening").disabled = form.openings.length >= MOST_OPENINGS;
}

function drawChoices() {
  const parts = shownParts();
  for (const radio of document.querySelectorAll("[data-choice]")) radio.checked = form[radio.name] === radio.value;
  for (const flag of document.querySelectorAll("[data-flag]")) flag.checked = form[flag.dataset.flag];
  for (const node of document.querySelectorAll("[data-shown-by]")) node.hidden = !parts[node.dataset.shownBy];
  for (const node of document.querySelectorAll("[data-hidden-by]")) node.hidden = parts[node.dataset.hiddenBy];
  for (const node of document.querySelectorAll("[data-unit]")) setText(node, form.unit);
  setText(byId("mount-key"), parts.hasSupports ? "Supports" : "Standoffs");
  for (const button of byId("presets").children) button.setAttribute("aria-pressed", String(button.value === presetId));
  drawPresetSizes();
}

function drawForm() {
  for (const field of document.querySelectorAll("[data-length]")) field.value = form.lengths[field.dataset.length].text;
  drawChoices();
}

/* ---- the build, as one of these states. Only `ready` has files to download
 *   blocked   the sizes do not go together, so there is nothing to build
 *   building  the shape or its checks are on the way
 *   ready     `checked` holds the files of the shape on screen
 *   failed    the shape was refused or could not be built
 */
let build = { kind: "blocked" };
/** The last build that passed, which returns to the 3D view when a newer one does not */
let checked = null;
/** The plan of the form, or null while `inputProblems` has a reason why there is none */
let plan = null;
let inputProblems = [];
let request = 0;
let buildTimer = null;
let progressTimer = null;

function setLink(link, url, name) {
  if (url) {
    link.href = url;
    link.download = name;
    link.removeAttribute("aria-disabled");
    return;
  }
  link.removeAttribute("href");
  link.removeAttribute("download");
  link.setAttribute("aria-disabled", "true");
}

function setProgress(isShown) {
  byId("build-progress").dataset.active = String(isShown);
  byId("results").dataset.busy = String(isShown);
}

/** Such as `project-box-70x50mm`, always in millimeters like the files themselves */
const fileNameOf = ({ board }) => `${FILE_NAME}-${mm(board.length)}x${mm(board.width)}mm`;

function drawBuild() {
  const isBuilding = build.kind === "building";
  const isReady = build.kind === "ready";
  drawFit();
  byId("results").dataset.build = build.kind;
  byId("results").setAttribute("aria-busy", String(isBuilding));
  setLink(byId("get-3mf"), isReady ? checked.files.threemf : null, isReady && `${fileNameOf(checked.plan)}.3mf`);
  setLink(byId("get-step"), isReady ? checked.files.step : null, isReady && `${fileNameOf(checked.plan)}.step`);
  setLink(byId("get-fcad"), isReady ? checked.files.fcad : null, isReady && `${fileNameOf(checked.plan)}.fcad`);

  if (!isBuilding) {
    clearTimeout(progressTimer);
    progressTimer = null;
    setProgress(false);
    byId("build-status").textContent = build.kind === "failed" ? "Update failed" : "";
  } else if (progressTimer === null) {
    // a quick update shows no sign of work at all
    progressTimer = setTimeout(() => {
      setProgress(true);
      byId("build-status").textContent = "Updating…";
      drawChecks();
    }, PROGRESS_DELAY_MS);
  }
  byId("retry").hidden = build.kind !== "failed";
  byId("build-status").dataset.state = build.kind === "failed" ? "error" : "idle";

  const stale = byId("model-stale");
  const isStale = (build.kind === "blocked" || build.kind === "failed") && checked !== null;
  stale.hidden = !isStale;
  stale.textContent = build.kind === "failed" ? "Last box that passed its checks" : "Last box that fits";
  const empty = byId("model-empty");
  empty.hidden = checked !== null || isReady || build.hasPreview === true;
  empty.textContent = {
    blocked: "The 3D view appears when the sizes fit together.",
    building: "Building the 3D view…",
    failed: "The 3D view could not be built.",
  }[build.kind] ?? "";
}

function restoreChecked() {
  if (build.hasPreview && checked) viewer.show(checked.viewerHtml, { isChecked: true });
  else if (build.hasPreview) byId("model-view").dataset.empty = "true";
}

function stopBuild() {
  clearTimeout(buildTimer);
  request += 1;
  client.cancelPending();
  restoreChecked();
}

/** An error here is one of the page or the network. A refused model comes back as a result */
function publicError(error) {
  const message = error instanceof Error ? error.message : "";
  if (/too large|too long/.test(message)) return "This box took too long to build. Try again, or use smaller sizes.";
  return "The model could not be built. Check your connection, then try again or reload the page.";
}

function filesOf(result, source) {
  return {
    threemf: URL.createObjectURL(new Blob([result.threemfBytes], { type: "model/3mf" })),
    step: URL.createObjectURL(new Blob([result.stepBytes], { type: "application/step" })),
    fcad: URL.createObjectURL(new Blob([source], { type: "text/plain;charset=utf-8" })),
  };
}

function bedMmOf(own) {
  const side = Number(mm(own.bed));
  return [side, side, side];
}

function accept(result, source, viewerHtml, own, bedKey) {
  if (checked) Object.values(checked.files).forEach((url) => URL.revokeObjectURL(url));
  checked = { source, bedKey, viewerHtml, files: filesOf(result, source), summary: result.summary, plan: own };
  viewer.accept();
  build = { kind: "ready" };
  drawBuild();
  drawChecks();
}

function fail(messages, log) {
  restoreChecked();
  build = { kind: "failed", messages, log };
  drawBuild();
  drawChecks();
}

async function runBuild(source, plan, bedMm, bedKey) {
  const own = request;
  let viewerHtml = "";
  try {
    const result = await client.rebuild({
      name: FILE_NAME,
      source,
      bedMm,
      includeStep: true,
      onPreview: (preview) => {
        if (own !== request) return;
        viewerHtml = preview.viewerHtml;
        viewer.show(viewerHtml, { isChecked: false });
        build = { kind: "building", hasPreview: true };
        drawBuild();
      },
    });
    if (own !== request) return;
    if (result.ok) accept(result, source, viewerHtml, plan, bedKey);
    else fail(readChecks(result.summary, plan, words).problems, result.summary.check_text);
  } catch (error) {
    if (error instanceof SupersededError || own !== request) return;
    fail([publicError(error)], "");
  }
}

/** Builds the box that is on screen, or takes back the files of the same one */
function startBuild() {
  stopBuild();
  if (!plan?.fits) {
    build = { kind: "blocked" };
    drawBuild();
    drawChecks();
    return;
  }
  const own = plan;
  const source = fcadSource(own);
  const bedMm = bedMmOf(own);
  const bedKey = bedMm.join(",");
  drawCode(source);
  if (checked?.source === source && checked?.bedKey === bedKey) {
    // sizes that only the checks name, such as the board thickness, are not always in the source
    checked = { ...checked, plan: own };
    build = { kind: "ready" };
    drawBuild();
    drawChecks();
    return;
  }
  build = { kind: "building", hasPreview: false };
  drawBuild();
  buildTimer = setTimeout(() => void runBuild(source, own, bedMm, bedKey), BUILD_DELAY_MS);
}

/* ---- results */

function listItems(messages, className = "") {
  return messages.map((message) => {
    const item = document.createElement("li");
    if (className) item.className = className;
    item.textContent = message;
    return item;
  });
}

function fillList(list, messages) {
  list.hidden = messages.length === 0;
  list.replaceChildren(...listItems(messages));
}

/** The headline, from the input, then the plan, then the build */
function outcome() {
  if (!plan) return { word: "Check the sizes", size: "", problems: inputProblems.map((own) => own.message), notes: [] };
  const outside = `${size(plan.footprint.x, plan.footprint.y, plan.assembledHeight)} with lid${plan.tabs ? " and tabs" : ""}`;
  if (!plan.fits) return { word: "Sizes do not fit", size: "", problems: plan.problems.map((own) => own.message), notes: plan.notes };
  return build.kind === "failed"
    ? { word: "Not ready to print", size: outside, problems: build.messages, notes: plan.notes }
    : { word: "Board fits", size: outside, problems: [], notes: plan.notes };
}

function drawFit() {
  const { word, size: outside, problems, notes } = outcome();
  for (const place of ["fit", "dock"]) {
    byId(place).dataset.state = problems.length > 0 ? "blocked" : "fits";
    setText(byId(`${place}-word`), word);
    setText(byId(`${place}-size`), outside);
  }
  fillList(byId("fit-problems"), problems);
  fillList(byId("fit-notes"), notes);
}

function drawDiagramView() {
  if (!plan) return;
  const host = byId("diagram");
  const width = host.clientWidth;
  if (width === 0) return;
  const height = wide.matches
    ? byId("diagram-panel").clientHeight - host.nextElementSibling.offsetHeight - 34
    : Math.min(500, Math.max(400, innerHeight * 0.62));
  drawDiagram(host, plan, { space: { width, height }, text, size });
}

function drawChecks() {
  const host = byId("checks");
  // a quick update leaves the last checks in place until the new ones replace them
  const isOwn = build.kind === "ready" || (build.kind === "building" && byId("results").dataset.busy !== "true");
  const found = build.kind === "failed"
    ? { problems: build.messages, warnings: [], facts: [], parts: [] }
    : isOwn && checked ? readChecks(checked.summary, checked.plan, words) : null;
  const log = build.kind === "failed" ? build.log : checked?.summary.check_text;
  const tab = byId("checks-tab");
  if (found?.problems.length || found?.warnings.length) tab.dataset.alert = "true";
  else delete tab.dataset.alert;
  byId("check-details").hidden = !found || !log;
  byId("check-log").textContent = (log ?? "").replace(/^ok, checked in .*$/gm, "ok");
  if (!found) {
    const line = document.createElement("p");
    line.className = "check-loading";
    line.textContent = build.kind === "blocked" ? "The checks run when the sizes fit together." : "Checking…";
    host.replaceChildren(line);
    return;
  }

  const badge = document.createElement("span");
  const amount = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;
  badge.className = `check-badge${found.problems.length ? " is-problem" : found.warnings.length ? " is-warn" : ""}`;
  badge.textContent = found.problems.length
    ? amount(found.problems.length, "problem")
    : found.warnings.length ? amount(found.warnings.length, "warning") : "All checks passed";
  const head = document.createElement("div");
  head.className = "check-head";
  head.append(badge);
  const blocks = [head];
  if (found.problems.length + found.warnings.length > 0) {
    const issues = document.createElement("ul");
    issues.className = "check-issues";
    issues.append(...listItems(found.problems), ...listItems(found.warnings, "is-warn"));
    blocks.push(issues);
  }
  if (found.parts.length > 0) {
    const parts = document.createElement("ul");
    parts.className = "check-parts";
    parts.append(...found.parts.map((part) => {
      const item = document.createElement("li");
      const name = document.createElement("span");
      name.className = "check-part-name";
      name.textContent = part.title;
      const dims = document.createElement("span");
      dims.className = "check-part-dims";
      dims.textContent = `${part.size} · ${part.volume}`;
      item.append(name, dims);
      return item;
    }));
    blocks.push(parts);
  }
  if (found.facts.length > 0) {
    const facts = document.createElement("ul");
    facts.className = "check-facts";
    facts.append(...listItems(found.facts));
    blocks.push(facts);
  }
  host.replaceChildren(...blocks);
}

const TOKENS = /(\/\/.*)|("(?:[^"\\]|\\.)*")|\b(\d+(?:\.\d+)?(?:[a-z]+\d*)?)\b|\b(input|let|fn|for|in|require|test|holds)\b|\b([A-Z][A-Za-z0-9]*)\b/g;
const TOKEN_CLASSES = ["c", "s", "n", "w", "t"];

function drawCode(source) {
  const nodes = [];
  let at = 0;
  for (const found of source.matchAll(TOKENS)) {
    nodes.push(source.slice(at, found.index));
    const node = document.createElement("span");
    node.className = TOKEN_CLASSES[found.slice(1).findIndex((group) => group !== undefined)];
    node.textContent = found[0];
    nodes.push(node);
    at = found.index + found[0].length;
  }
  byId("code").replaceChildren(...nodes, source.slice(at));
  byId("copy-code").hidden = false;
}

function drawNoCode() {
  byId("code").textContent = "// the code appears when the sizes fit together";
  byId("copy-code").hidden = true;
}

/** Puts each problem below its fields, since a phone shows the list of problems far away from them */
function drawFieldProblems(problems) {
  for (const node of document.querySelectorAll(".pb-error")) node.remove();
  for (const input of document.querySelectorAll("#controls [aria-invalid]")) {
    input.removeAttribute("aria-invalid");
    input.removeAttribute("aria-describedby");
  }
  const counts = new Map();
  for (const { fields: [first, ...others], message } of problems) {
    const count = (counts.get(first) ?? 0) + 1;
    counts.set(first, count);
    const id = count === 1 ? `problem-${first}` : `problem-${first}-${count}`;
    let last = byId(first).closest(".gen-fields");
    while (last.nextElementSibling?.matches(".pb-error")) last = last.nextElementSibling;
    last.after(Object.assign(document.createElement("p"), { className: "pb-error", id, textContent: message }));
    for (const input of [first, ...others].map(byId)) {
      input.setAttribute("aria-invalid", "true");
      input.setAttribute("aria-describedby", [input.getAttribute("aria-describedby"), id].filter(Boolean).join(" "));
    }
  }
}

/** A closed part of the form with a problem opens, so its field is in sight */
function revealProblems(problems) {
  const fields = problems.flatMap((own) => own.fields);
  if (fields.some((key) => byId(key).closest("#more"))) byId("more").open = true;
  const [first] = fields.map((key) => byId(key).closest(".pb-opening")).filter(Boolean);
  if (first && !document.querySelector(".pb-opening[open] [aria-invalid]")) first.open = true;
}

const starterPrompt = byId("prompt").textContent;

/** The prompt describes the box on screen. The starter box has a file of its own to link to */
function drawPrompt(problems) {
  const name = plan ? fileNameOf(plan) : FILE_NAME;
  let own = starterPrompt;
  if (problems.length > 0) own = unfinishedPrompt(form, problems.map(({ message }) => message), name);
  else if (!isStarter(form)) own = boxPrompt(plan, fcadSource(plan), name);
  setText(byId("prompt"), own);
}

function update() {
  const parsed = parseConfig(form);
  plan = parsed.ok ? planBox(parsed.config, text) : null;
  inputProblems = parsed.ok ? [] : parsed.problems;
  const problems = plan?.problems ?? inputProblems;
  drawOpenings();
  drawNotes();
  drawFieldProblems(problems);
  revealProblems(problems);
  drawDiagramView();
  byId("diagram-panel").dataset.stale = String(!plan);
  if (!plan?.fits) drawNoCode();
  drawPrompt(problems);
  startBuild();
}

/* ---- tabs */

function selectView(view) {
  byId("results").dataset.view = view;
  for (const tab of document.querySelectorAll(".gen-tabs-row [role=tab]")) {
    const isShown = tab.dataset.view === view;
    tab.setAttribute("aria-selected", String(isShown));
    tab.tabIndex = isShown ? 0 : -1;
  }
}

/* ---- start */

function presetButton(id, name, note = "") {
  const button = document.createElement("button");
  button.type = "button";
  button.value = id;
  button.append(Object.assign(document.createElement("b"), { textContent: name }), Object.assign(document.createElement("small"), { textContent: note }));
  return button;
}

for (const preset of PRESETS) {
  const button = presetButton(preset.id, preset.name);
  button.addEventListener("click", () => {
    form = withPreset(form, preset);
    presetId = preset.id;
    drawForm();
    update();
  });
  byId("presets").append(button);
}
const CUSTOM = "custom";
const customButton = presetButton(CUSTOM, "Custom", "your board");
customButton.addEventListener("click", () => {
  presetId = CUSTOM;
  drawChoices();
  byId("boardLength").focus();
  byId("boardLength").select();
});
byId("presets").append(customButton);

function segment(name, value, label, detail) {
  const node = document.createElement("label");
  const radio = document.createElement("input");
  radio.type = "radio";
  radio.name = name;
  radio.value = value;
  radio.dataset.choice = "";
  const own = document.createElement("span");
  own.textContent = label;
  if (detail) {
    const small = document.createElement("small");
    small.textContent = detail;
    own.append(" ", small);
  }
  node.append(radio, own);
  return node;
}
byId("screws").append(...SCREWS.map(({ id }) => segment("screw", id, id)), segment("screw", CUSTOM_SCREW_ID, "Custom"));
const segments = (host, name, choices, labelOf = (own) => own.name) =>
  byId(host).append(...choices.map((own) => segment(name, own.id, labelOf(own))));
segments("mounts", "mount", MOUNTS);
segments("lids", "lid", LIDS);
segments("lid-screws", "lidScrew", LID_SCREWS, ({ id }) => id);
segments("lid-threads", "lidThread", LID_THREADS);
segments("tab-counts", "tabs", TABS);
segments("tab-screws", "tabScrew", TAB_SCREWS, ({ id }) => id);
byId("fits").append(...FITS.map(({ id }) => segment("fit", id, id)));
byId("beds").append(...BEDS.map(({ id, side }) => segment("bed", id, `${side} mm`)));

/** The board, its mount and the openings belong to a preset. The box, the lid and the printer do not */
const PRESET_CHOICES = new Set(["screw", "hasMount", "mount"]);
const PRESET_LENGTHS = new Set([...Object.keys(PRESETS[0].lengths), "screw", "offsetX", "offsetY", "grip"]);

/** Takes a changed form. A change to what a preset sets makes the box a custom one */
function change(next, { isOfPreset }) {
  form = next;
  if (isOfPreset) presetId = CUSTOM;
  drawChoices();
  update();
}

const openings = createOpenings(byId("openings"), {
  onChoice: (id, choice) => change(withOpeningChoice(form, id, choice), { isOfPreset: true }),
  onText: (id, key, value) => change(withOpeningText(form, id, key, value), { isOfPreset: true }),
  onRemove: (id) => {
    const at = form.openings.findIndex((own) => own.id === id);
    change(withoutOpening(form, id), { isOfPreset: true });
    const next = form.openings[Math.min(at, form.openings.length - 1)];
    if (next) openings.focus(next.id);
    else byId("add-opening").focus();
  },
});
byId("add-opening").addEventListener("click", () => {
  change(withNewOpening(form), { isOfPreset: true });
  const { id } = form.openings.at(-1);
  openings.open(id);
  openings.focus(id);
});

for (const field of document.querySelectorAll("[data-length]")) {
  field.addEventListener("input", () => {
    const key = field.dataset.length;
    change(withText(form, key, field.value), { isOfPreset: PRESET_LENGTHS.has(key) });
  });
}
for (const radio of document.querySelectorAll("[data-choice]")) {
  radio.addEventListener("change", () => {
    if (radio.name === "unit") {
      form = withUnit(form, radio.value);
      drawForm();
      update();
      return;
    }
    change({ ...form, [radio.name]: radio.value }, { isOfPreset: PRESET_CHOICES.has(radio.name) });
  });
}
for (const flag of document.querySelectorAll("[data-flag]")) {
  flag.addEventListener("change", () => {
    const key = flag.dataset.flag;
    change({ ...form, [key]: flag.checked }, { isOfPreset: PRESET_CHOICES.has(key) });
  });
}
byId("controls").addEventListener("submit", (event) => event.preventDefault());

const tabs = [...document.querySelectorAll(".gen-tabs-row [role=tab]")];
for (const [at, tab] of tabs.entries()) {
  tab.addEventListener("click", () => selectView(tab.dataset.view));
  tab.addEventListener("keydown", (event) => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const next = tabs[(at + step + tabs.length) % tabs.length];
    selectView(next.dataset.view);
    next.focus();
  });
}

for (const id of ["get-3mf", "get-step", "get-fcad"]) {
  byId(id).addEventListener("click", (event) => {
    if (byId(id).getAttribute("aria-disabled") === "true") event.preventDefault();
  });
}

byId("retry").addEventListener("click", startBuild);

copyOnPress(byId("copy-code"), byId("code"));
copyOnPress(byId("copy-prompt"), byId("prompt"));

byId("dock").addEventListener("click", (event) => {
  event.preventDefault();
  selectView("diagram");
  byId("results").scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
});
new IntersectionObserver(([seen]) => { byId("dock").hidden = seen.isIntersecting; }).observe(byId("results"));
// with everything above the window counted as seen, only results further down are not
new IntersectionObserver(([seen]) => {
  byId("dock-arrow").textContent = seen.isIntersecting ? "↑" : "↓";
}, { rootMargin: "100000px 0px 0px 0px" }).observe(byId("results"));

let drawnFor = "";
new ResizeObserver(() => {
  const own = `${byId("diagram").clientWidth}/${wide.matches ? byId("diagram-panel").clientHeight : ""}`;
  if (own === drawnFor) return;
  drawnFor = own;
  drawDiagramView();
}).observe(byId("diagram-panel"));
document.fonts.ready.then(drawDiagramView);

drawForm();
selectView("diagram");
update();
