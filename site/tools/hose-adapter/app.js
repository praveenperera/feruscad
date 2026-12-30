import { createModelClient, SupersededError } from "../../demos/model-client.js";
import { copyOnPress } from "../copy.js";
import { readChecks } from "./checks.js";
import { BEDS, CLEARANCES, CUSTOM_CLEARANCE, LEAST_BORE, LIMITS, PRESETS, RING_HEIGHT, RING_OFFSET, TAPERS, fieldText, lengthText, mm, numberText, parseConfig, presetSizes, units } from "./config.js";
import { drawDiagram } from "./diagram.js";
import { fcadSource } from "./fcad.js";
import { agentPrompt, modelName } from "./prompt.js";
import { STEEPEST, contactText, shapeOf } from "./shape.js";
import { createViewer } from "./viewer.js";

const BUILD_DELAY_MS = 120;
const PROGRESS_DELAY_MS = 320;
const BUILD_TIMEOUT_MS = 60_000;
const CUSTOM_PRESET = "custom";
const ENDS = ["a", "b"];

const byId = (id) => document.getElementById(id);
const wide = matchMedia("(min-width: 78rem)");
const viewer = createViewer(byId("model-view"));
const client = createModelClient({
  workerUrl: new URL("../../demos/model-worker.js", import.meta.url),
  wasmUrl: new URL("../../demos/feruscad_model.wasm.gz", import.meta.url).href,
  timeoutMs: BUILD_TIMEOUT_MS,
});

/* ---- the form. `form` holds the text as typed, and only `parseConfig` reads it as numbers */

const endForm = ({ fit, measured }, unit) => ({
  fit,
  taper: 0,
  measured: fieldText(units(measured), unit),
  clearanceId: "sliding",
  clearance: fieldText(units(0.25), unit),
  collar: fieldText(units(25), unit),
});

const endsOf = (preset, unit) => ({ a: endForm(preset.a, unit), b: endForm(preset.b, unit), transitionMode: "auto" });

const defaults = {
  unit: "mm",
  ...endsOf(PRESETS[0], "mm"),
  transition: "30",
  wall: "2.4",
  mode: "adapter",
  hasStops: false,
  bed: BEDS[0].id,
};
const starterSource = fcadSource(shapeOf(parseConfig(defaults).config));
let form = { ...defaults };

/** The text of every length in the form, for a change of units */
function mapLengths(own, change) {
  const end = (key) => ({ ...own[key], measured: change(own[key].measured), clearance: change(own[key].clearance), collar: change(own[key].collar) });
  return { ...own, a: end("a"), b: end("b"), transition: change(own.transition), wall: change(own.wall) };
}

const MM_PER = { mm: 1, in: 25.4 };
function inUnit(own, unit) {
  if (own.unit === unit) return own;
  const change = (text) => {
    const value = text.trim() === "" ? NaN : Number(text.replace(",", "."));
    return Number.isFinite(value) ? fieldText(units(value * MM_PER[own.unit]), unit) : text;
  };
  return { ...mapLengths(own, change), unit };
}

function radios(host, name, choices) {
  host.replaceChildren(...choices.map(({ value, label }) => {
    const own = document.createElement("label");
    const input = Object.assign(document.createElement("input"), { type: "radio", name, value: String(value) });
    own.append(input, Object.assign(document.createElement("span"), { textContent: label }));
    return own;
  }));
}

function check(name, value) {
  for (const radio of document.querySelectorAll(`input[name="${name}"]`)) radio.checked = radio.value === String(value);
}

function drawChoices() {
  check("unit", form.unit);
  check("transitionMode", form.transitionMode);
  check("mode", form.mode);
  const rings = form.mode === "rings";
  byId("transition-group").hidden = rings;
  byId("ring-note").hidden = !rings;
  byId("results").dataset.mode = form.mode;
  byId("get-3mf").querySelector("small").textContent = rings ? "fit-test rings" : "for your slicer";
  byId("results").ariaLabel = rings ? "Your fit-test rings" : "Your adapter";
  byId("model-view").title = rings ? "Interactive 3D view of your fit-test rings" : "Interactive 3D view of your adapter";
  check("bed", form.bed);
  byId("stops").checked = form.hasStops;
  byId("transition").dataset.auto = String(form.transitionMode === "auto");
  for (const unit of document.querySelectorAll("#controls .gen-unit i")) unit.textContent = form.unit;
  for (const key of ENDS) {
    const { fit, clearanceId } = form[key];
    check(`${key}-fit`, fit);
    byId(`${key}-taper`).value = form[key].taper;
    byId(`${key}-cue`).textContent = rings ? (key === "a" ? "1–3 bands" : "4–6 bands") : (key === "a" ? "bottom of drawing" : "top of drawing");
    byId(`${key}-sizes`).hidden = rings;
    byId(`${key}-measured-label`).textContent = fit === "over" ? "Outside diameter" : "Inside diameter";
    byId(`${key}-custom-clearance`).hidden = clearanceId !== CUSTOM_CLEARANCE;
    byId(`${key}-clearance-id`).replaceChildren(
      ...CLEARANCES.map((own) => new Option(`${own.label}, ${lengthText(units(own.value), form.unit)}`, own.id)),
      new Option("Custom", CUSTOM_CLEARANCE),
    );
    byId(`${key}-clearance-id`).value = clearanceId;
    byId(`${key}-sizes`).querySelector('[data-size="inner"]').classList.toggle("is-fit", fit === "over");
    byId(`${key}-sizes`).querySelector('[data-size="outer"]').classList.toggle("is-fit", fit === "inside");
  }
}

function drawForm() {
  for (const key of ENDS) {
    for (const field of ["measured", "clearance", "collar"]) byId(`${key}-${field}`).value = form[key][field];
  }
  byId("wall").value = form.wall;
  byId("transition").value = form.transition;
  drawChoices();
}

function markPreset(id) {
  for (const button of byId("presets").children) button.setAttribute("aria-pressed", String(button.value === id));
}

function drawPresetSizes() {
  for (const preset of PRESETS) {
    const button = byId("presets").querySelector(`[value="${preset.id}"]`);
    const [from, to] = presetSizes(preset, form.unit);
    button.querySelector("small").textContent = `${from} → ${to}`;
    button.ariaLabel = `${preset.name}, ${from} ${form.unit} to ${to} ${form.unit}`;
  }
}

/** The form as it was last edited, which the custom preset brings back */
let edits = null;

/* ---- the build, as one of these states. Only `ready` has files to download
 *   blocked   the sizes have a problem, so there is nothing to build
 *   building  the shape or its checks are on the way
 *   ready     `checked` holds the files of the shape on screen
 *   failed    the shape was refused or could not be built
 */
let build = { kind: "blocked" };
/** The last build that passed, which returns to the 3D view when a newer one does not */
let checked = null;
/** The shape of the form, or null while `inputProblems` has a reason why there is none */
let shape = null;
let inputProblems = [];
let request = 0;
let buildTimer = null;
let progressTimer = null;

const canBuild = () => shape !== null && shape.problems.length === 0;

function setLink(link, file) {
  if (file) {
    link.href = file.url;
    link.download = file.name;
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

function drawBuild() {
  const isBuilding = build.kind === "building";
  drawFit();
  byId("results").dataset.build = build.kind;
  byId("results").setAttribute("aria-busy", String(isBuilding));
  setLink(byId("get-3mf"), build.kind === "ready" ? checked.files.threemf : null);
  setLink(byId("get-step"), build.kind === "ready" ? checked.files.step : null);
  setLink(byId("get-fcad"), build.kind === "ready" ? checked.files.fcad : null);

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

  const isStale = (build.kind === "blocked" || build.kind === "failed") && checked !== null;
  byId("model-stale").hidden = !isStale;
  byId("model-stale").textContent = checked?.shape.kind === "rings" ? "Last valid rings" : "Last valid adapter";
  const empty = byId("model-empty");
  empty.hidden = checked !== null || build.kind === "ready" || build.hasPreview === true;
  empty.textContent = {
    blocked: "Correct the sizes to see the 3D view.",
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
  const text = error instanceof Error ? error.message : "";
  const part = form.mode === "rings" ? "The fit-test rings" : "The adapter";
  if (/too long/.test(text)) return `${part} took too long to build. Try again.`;
  return `${part} could not be built. Check your connection, then try again or reload the page.`;
}

function bedMmOf(own) {
  const side = Number(mm(own.bed));
  return [side, side, side];
}

function filesOf(result, source, own) {
  const name = modelName(own);
  return {
    threemf: { name: `${name}.3mf`, url: URL.createObjectURL(new Blob([result.threemfBytes], { type: "model/3mf" })) },
    step: result.stepBytes?.length
      ? { name: `${name}.step`, url: URL.createObjectURL(new Blob([result.stepBytes], { type: "application/step" })) }
      : null,
    fcad: { name: `${name}.fcad`, url: URL.createObjectURL(new Blob([source], { type: "text/plain;charset=utf-8" })) },
  };
}

function accept(result, source, viewerHtml, own, bedKey) {
  if (checked) Object.values(checked.files).forEach((file) => file && URL.revokeObjectURL(file.url));
  checked = { source, bedKey, viewerHtml, files: filesOf(result, source, own), summary: result.summary, shape: own };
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

async function runBuild(source, ownShape, bedMm, bedKey) {
  const own = request;
  let viewerHtml = "";
  try {
    const result = await client.rebuild({
      name: "hose-adapter",
      source,
      includeStep: true,
      bedMm,
      onPreview: (preview) => {
        if (own !== request) return;
        viewerHtml = preview.viewerHtml;
        viewer.show(viewerHtml, { isChecked: false });
        build = { kind: "building", hasPreview: true };
        drawBuild();
      },
    });
    if (own !== request) return;
    if (result.ok) accept(result, source, viewerHtml, ownShape, bedKey);
    else {
      const { problems } = readChecks(result.summary, ownShape, form.unit);
      byId("prompt").textContent = agentPrompt(form, { kind: "blocked", problems });
      fail(problems, result.summary.check_text);
    }
  } catch (error) {
    if (error instanceof SupersededError || own !== request) return;
    fail([publicError(error)], "");
  }
}

/** Builds the shape that is on screen, or takes back the files of the same one */
function startBuild() {
  stopBuild();
  if (!canBuild()) {
    build = { kind: "blocked" };
    byId("prompt").textContent = agentPrompt(form, { kind: "blocked", problems: outcome().problems });
    drawBuild();
    drawChecks();
    return;
  }
  const source = fcadSource(shape);
  const bedMm = bedMmOf(shape);
  const bedKey = bedMm.join(",");
  drawCode(source);
  const isDefault = source === starterSource && form.unit === defaults.unit && !form.hasStops
    && form.transitionMode === "auto" && ENDS.every((key) => form[key].clearanceId === defaults[key].clearanceId);
  byId("prompt").textContent = agentPrompt(form, isDefault ? { kind: "starter" } : { kind: "live", shape, source });
  if (checked?.source === source && checked?.bedKey === bedKey) {
    build = { kind: "ready" };
    drawBuild();
    drawChecks();
    return;
  }
  build = { kind: "building", hasPreview: false };
  drawBuild();
  const own = shape;
  buildTimer = setTimeout(() => void runBuild(source, own, bedMm, bedKey), BUILD_DELAY_MS);
}

/* ---- results */

const rounded = (value) => Math.round(value * 10) / 10;
const shown = (length) => lengthText(length, form.unit);

const PROBLEMS = {
  bore: { word: "Bore too narrow", message: ({ bore }) => `The narrowest bore is ${shown(Math.max(0, bore))}. It needs at least ${shown(units(LEAST_BORE))}. Use a thinner wall or a larger diameter.` },
  tall: { word: "Too tall for the bed", message: ({ height, bed }) => `The adapter is ${shown(height)} tall, ${shown(height - bed)} over the ${mm(bed)} mm print height. Shorten the collars or the transition, or choose a larger bed.` },
  wide: { word: "Too wide for the bed", message: ({ width, bed }) => `The adapter is ${shown(width)} wide, ${shown(width - bed)} over the ${mm(bed)} mm bed. Choose a larger bed.` },
};

/** The headline, from the input, then the shape, then the build */
function outcome() {
  if (!shape) return { state: "blocked", word: "Check the sizes", size: "", bore: "", problems: inputProblems };
  if (shape.kind === "rings") {
    const problems = build.kind === "failed" ? build.messages : [];
    const size = `${shape.rings.length} fit-test rings · ${shown(shape.height)} tall`;
    return problems.length
      ? { state: "blocked", word: "Not ready to print", size, bore: "", problems }
      : { state: "fits", word: "Prints without supports", size, bore: "", problems };
  }
  const sizes = { size: `Ø${shown(shape.width)} × ${shown(shape.height)} tall`, bore: `Minimum bore ${shown(Math.max(0, shape.bore))}` };
  const [first] = shape.problems;
  if (first) return { state: "blocked", word: PROBLEMS[first.kind].word, ...sizes, problems: shape.problems.map((own) => PROBLEMS[own.kind].message(own)) };
  if (build.kind === "failed") return { state: "blocked", word: "Not ready to print", ...sizes, problems: build.messages };
  if (shape.isSteep) return { state: "warn", word: "Needs supports", ...sizes, problems: [] };
  return { state: "fits", word: "Prints without supports", ...sizes, problems: [] };
}

function setText(node, text) {
  if (node.textContent !== text) node.textContent = text;
}

function listItems(messages, className = "") {
  return messages.map((message) => Object.assign(document.createElement("li"), { className, textContent: message }));
}

function drawFit() {
  const { state, word, size, bore, problems } = outcome();
  for (const place of ["fit", "dock"]) {
    byId(place).dataset.state = state;
    setText(byId(`${place}-word`), word);
    setText(byId(`${place}-size`), size);
  }
  setText(byId("fit-bore"), bore);
  byId("fit-problems").hidden = problems.length === 0;
  byId("fit-problems").replaceChildren(...listItems(problems));
}

function drawEnds() {
  for (const key of ENDS) {
    const end = shape?.[key];
    const isOver = form[key].fit === "over";
    byId(`${key}-inner`).textContent = end ? shown(end.innerDiameter) : "–";
    byId(`${key}-outer`).textContent = end ? shown(end.outerDiameter) : "–";
    const note = byId(`${key}-taper-note`);
    note.hidden = !end?.taper;
    for (const label of byId(`${key}-sizes`).querySelectorAll("dt")) {
      const dimension = label.parentElement.dataset.size === "inner" ? "ID" : "OD";
      label.textContent = `${note.hidden ? "Adapter" : "Opening"} ${dimension}`;
    }
    if (note.hidden) note.textContent = "";
    else {
      const size = shown(2 * end.root - (isOver ? 2 * shape.wall : 0));
      const change = shape.kind === "rings" ? "Nominal fit" : `${isOver ? "ID narrows" : "OD widens"} to ${size}`;
      const beyondRing = shape.kind === "rings" && end.seat.kind === "contact" && end.seat.depth > shape.height;
      note.textContent = `${change}. ${contactText(end, form.unit)}.`
        + (beyondRing ? ` The ${shown(shape.height)} ring is too short to test that contact.` : "");
    }
  }
}

function drawTransition() {
  const note = byId("slope-note");
  note.hidden = !shape;
  if (shape?.kind !== "adapter") return;
  note.dataset.state = shape.isSteep ? "warn" : "ok";
  note.textContent = shape.isSteep
    ? `${rounded(shape.slope)}° slope needs supports. Use ${shown(shape.gentlest)} or longer to print without them. The .3mf turns supports on.`
    : `${rounded(shape.slope)}° slope prints without supports. The limit is ${STEEPEST}°.`;
}

function drawStops() {
  const note = byId("stops-note");
  const applicable = shape?.kind === "adapter" ? ENDS.filter((key) => shape[key].canPass) : [];
  byId("stops-row").hidden = !applicable.length;
  if (!applicable.length) {
    note.textContent = "";
    return;
  }
  const names = applicable.map((key) => `End ${key.toUpperCase()}`).join(" and ");
  const plural = applicable.length > 1;
  const subject = plural ? "hoses" : shape[applicable[0]].fit === "over" ? "port" : "hose";
  note.textContent = form.hasStops
    ? `${names} ${plural ? "have ridges" : "has a ridge"} ${lengthText(units(2), form.unit)} high where the collar stops.`
    : `At ${names}, nothing stops the ${subject} from sliding past the collar.`;
}

function diagramRoom() {
  const { clientWidth: width, clientHeight } = byId("diagram");
  return { width, height: wide.matches ? clientHeight : Math.min(400, Math.max(320, innerHeight * 0.5)) };
}

/** What the closed drawer holds, and open whenever something in it needs a change */
function drawMore() {
  const more = byId("more");
  if (shape?.isSteep || more.querySelector("[aria-invalid=true]")) more.open = true;
  if (!shape) {
    byId("more-note").textContent = "";
    return;
  }
  const collars = [...new Set(ENDS.map((key) => shape[key].collar))];
  const [first, last] = collars.map((collar) => numberText(collar, form.unit));
  byId("more-note").textContent = `${last ? `${first} and ${last}` : first} ${form.unit} collars, ${shown(shape.wall)} wall`;
}

function drawDiagramView() {
  if (!shape) return;
  const room = diagramRoom();
  if (room.width > 0) drawDiagram(byId("diagram"), shape, form.unit, room);
}

function pairs(rows) {
  const list = document.createElement("ul");
  list.className = "check-parts";
  list.append(...rows.map(({ title, size }) => {
    const item = document.createElement("li");
    item.append(
      Object.assign(document.createElement("span"), { className: "check-part-name", textContent: title }),
      Object.assign(document.createElement("span"), { className: "check-part-dims", textContent: size }),
    );
    return item;
  }));
  return list;
}

function lines(className, items) {
  const list = document.createElement("ul");
  list.className = className;
  list.append(...items);
  return list;
}

function drawChecks() {
  const host = byId("checks");
  // a quick update leaves the last checks in place until the new ones replace them
  const isOwn = build.kind === "ready" || (build.kind === "building" && byId("results").dataset.busy !== "true");
  const found = build.kind === "failed"
    ? { problems: build.messages, warnings: [], facts: [], parts: [] }
    : isOwn && checked ? readChecks(checked.summary, checked.shape, form.unit) : null;
  const log = build.kind === "failed" ? build.log : checked?.summary.check_text;
  const tab = byId("checks-tab");
  if (found?.problems.length || found?.warnings.length) tab.dataset.alert = "true";
  else delete tab.dataset.alert;
  byId("check-details").hidden = !found || !log;
  byId("check-log").textContent = (log ?? "").replace(/^ok, checked in .*$/gm, "ok");
  if (!found) {
    host.replaceChildren(Object.assign(document.createElement("p"), {
      className: "check-loading",
      textContent: build.kind === "blocked" ? "Correct the sizes to run the checks." : "Checking…",
    }));
    return;
  }

  const amount = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;
  const head = document.createElement("div");
  head.className = "check-head";
  head.append(Object.assign(document.createElement("span"), {
    className: `check-badge${found.problems.length ? " is-problem" : found.warnings.length ? " is-warn" : ""}`,
    textContent: found.problems.length
      ? amount(found.problems.length, "problem")
      : found.warnings.length ? amount(found.warnings.length, "warning") : "All checks passed",
  }));
  const blocks = [head];
  if (found.problems.length + found.warnings.length > 0) {
    blocks.push(lines("check-issues", [...listItems(found.problems), ...listItems(found.warnings, "is-warn")]));
  }
  if (found.parts.length > 0) blocks.push(pairs(found.parts));
  if (found.facts.length > 0) blocks.push(lines("check-facts", listItems(found.facts)));
  host.replaceChildren(...blocks);
}

const TOKENS = /(\/\/.*)|("(?:[^"\\]|\\.)*")|\b(\d+(?:\.\d+)?(?:[a-z]+\d*)?)\b|\b(input|let|fn|for|in|if|else|require|test|holds)\b|\b([A-Z][A-Za-z0-9]*)\b/g;
const TOKEN_CLASSES = ["c", "s", "n", "w", "t"];

function drawCode(source) {
  const nodes = [];
  let at = 0;
  for (const found of source.matchAll(TOKENS)) {
    const kind = TOKEN_CLASSES[found.slice(1).findIndex((group) => group !== undefined)];
    nodes.push(source.slice(at, found.index), Object.assign(document.createElement("span"), { className: kind, textContent: found[0] }));
    at = found.index + found[0].length;
  }
  byId("code").replaceChildren(...nodes, source.slice(at));
  byId("copy-code").hidden = false;
}

function drawNoCode() {
  byId("code").textContent = "// correct the sizes to see the code";
  byId("copy-code").hidden = true;
}

function update() {
  const parsed = parseConfig(form);
  shape = parsed.ok ? shapeOf(parsed.config) : null;
  inputProblems = parsed.ok ? [] : parsed.problems.map((own) => own.message);
  if (form.mode === "rings") {
    const range = `${numberText(units(LIMITS.clearance.min), form.unit)}–${shown(units(LIMITS.clearance.max))}`;
    byId("ring-note").textContent = `Test the first ${shown(RING_HEIGHT)} of each collar at your clearance and ${shown(RING_OFFSET)} tighter and looser.`
      + (shape && shape.rings.length < 6 ? ` Sizes outside ${range} clearance are omitted.` : "");
  }
  if (shape?.kind === "adapter" && form.transitionMode === "auto") {
    form.transition = fieldText(shape.transition, form.unit);
    byId("transition").value = form.transition;
  }
  const bad = new Set(parsed.ok ? shape.problems.flatMap((own) => own.fields) : parsed.problems.map((own) => own.field));
  for (const input of document.querySelectorAll('#controls input[type="number"]')) {
    if (bad.has(input.id)) input.setAttribute("aria-invalid", "true");
    else input.removeAttribute("aria-invalid");
  }
  drawEnds();
  drawTransition();
  drawStops();
  drawMore();
  drawDiagramView();
  byId("diagram-panel").dataset.stale = String(!shape);
  if (!canBuild()) drawNoCode();
  startBuild();
}

/** A change to an end or the transition leaves the preset */
function edited() {
  edits = form;
  markPreset(CUSTOM_PRESET);
  update();
}

/* ---- tabs */

function selectView(next) {
  byId("results").dataset.view = next;
  for (const tab of document.querySelectorAll(".gen-tabs-row [role=tab]")) {
    const isShown = tab.dataset.view === next;
    tab.setAttribute("aria-selected", String(isShown));
    tab.tabIndex = isShown ? 0 : -1;
  }
}

/* ---- start */

function selectPreset(id) {
  const preset = PRESETS.find((own) => own.id === id);
  if (preset) form = { ...form, ...endsOf(preset, form.unit) };
  else if (edits) {
    const { a, b, transitionMode, transition } = inUnit(edits, form.unit);
    form = { ...form, a, b, transitionMode, transition };
  }
  drawForm();
  markPreset(id);
  update();
  if (!preset) byId("a-measured").select();
}

for (const { id, name, note } of [...PRESETS, { id: CUSTOM_PRESET, name: "Custom", note: "your sizes" }]) {
  const button = Object.assign(document.createElement("button"), { type: "button", value: id });
  button.append(Object.assign(document.createElement("b"), { textContent: name }), Object.assign(document.createElement("small"), { textContent: note ?? "" }));
  button.addEventListener("click", () => selectPreset(id));
  byId("presets").append(button);
}
radios(byId("beds"), "bed", BEDS.map(({ id, side }) => ({ value: id, label: `${side} mm` })));

function onRadio(name, change) {
  for (const radio of document.querySelectorAll(`input[name="${name}"]`)) radio.addEventListener("change", () => change(radio.value));
}

for (const key of ENDS) {
  const setEnd = (change) => {
    form = { ...form, [key]: { ...form[key], ...change } };
  };
  const taper = byId(`${key}-taper`);
  taper.replaceChildren(...TAPERS.map((value) => new Option(value ? `${value}°` : "0°", value)));
  taper.addEventListener("change", () => {
    setEnd({ taper: Number(taper.value) });
    edited();
  });
  onRadio(`${key}-fit`, (fit) => {
    setEnd({ fit });
    drawChoices();
    edited();
  });
  for (const field of ["measured", "clearance", "collar"]) {
    byId(`${key}-${field}`).addEventListener("input", (event) => {
      setEnd({ [field]: event.target.value });
      edited();
    });
  }
  byId(`${key}-clearance-id`).addEventListener("change", (event) => {
    const clearanceId = event.target.value;
    const last = CLEARANCES.find((own) => own.id === form[key].clearanceId);
    setEnd(clearanceId === CUSTOM_CLEARANCE && last ? { clearanceId, clearance: fieldText(units(last.value), form.unit) } : { clearanceId });
    byId(`${key}-clearance`).value = form[key].clearance;
    drawChoices();
    edited();
  });
}
onRadio("unit", (unit) => {
  form = inUnit(form, unit);
  drawPresetSizes();
  drawForm();
  update();
});
onRadio("transitionMode", (transitionMode) => {
  form = { ...form, transitionMode };
  drawChoices();
  edited();
});
byId("transition").addEventListener("input", (event) => {
  form = { ...form, transitionMode: "custom", transition: event.target.value };
  drawChoices();
  edited();
});
onRadio("mode", (mode) => {
  form = { ...form, mode };
  drawChoices();
  update();
});
onRadio("bed", (bed) => {
  form = { ...form, bed };
  drawChoices();
  update();
});
byId("stops").addEventListener("change", (event) => {
  form = { ...form, hasStops: event.target.checked };
  update();
});
byId("wall").addEventListener("input", (event) => {
  form = { ...form, wall: event.target.value };
  update();
});

const tabs = [...document.querySelectorAll(".gen-tabs-row [role=tab]")];
for (const tab of tabs) {
  tab.addEventListener("click", () => selectView(tab.dataset.view));
  tab.addEventListener("keydown", (event) => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const next = tabs[(tabs.indexOf(tab) + step + tabs.length) % tabs.length];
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
new IntersectionObserver((entries) => { byId("dock").hidden = entries.at(-1).isIntersecting; }).observe(byId("results"));
// with everything above the window counted as seen, only results further down are not
new IntersectionObserver((entries) => {
  byId("dock-arrow").textContent = entries.at(-1).isIntersecting ? "↑" : "↓";
}, { rootMargin: "100000px 0px 0px 0px" }).observe(byId("results"));

wide.addEventListener("change", drawDiagramView);
let drawnRoom = "";
new ResizeObserver(([{ contentRect: { width, height } }]) => {
  // on a narrow window the drawing sets its own height
  const room = wide.matches ? `${width} ${height}` : String(width);
  if (room === drawnRoom) return;
  drawnRoom = room;
  drawDiagramView();
}).observe(byId("diagram"));

drawPresetSizes();
drawForm();
markPreset(PRESETS[0].id);
selectView("diagram");
update();
