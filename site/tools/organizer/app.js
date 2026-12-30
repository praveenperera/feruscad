import { createModelClient, SupersededError } from "../../demos/model-client.js";
import { copyOnPress } from "../copy.js";
import { connectDock } from "../dock.js";
import { emptyHistory, historyWithout, remember, stepBack, stepForward, withoutObject } from "./arrangement.js";
import { readChecks } from "./checks.js";
import { BEDS, CUSTOM_BED_ID, MAX_NAME_LENGTH, MAX_ROWS, PRESETS, entryText, formFor, inUnit, measure, mm, newObject, parseConfig, units } from "./config.js";
import { createEditor } from "./editor.js";
import { boardOf, cutsOn, rangeOfCut, simplest } from "./edits.js";
import { fcadSource } from "./fcad.js";
import { planLayout } from "./layout.js";
import { drawLegend, drawPlan, marginText, tintOf } from "./plan.js";
import { promptFor } from "./prompt.js";
import { START_STATE, encodeForm, keep, keptText, loadKept, presetOf, readHash } from "./state.js";
import { createViewer } from "./viewer.js";

const BUILD_DELAY_MS = 120;
const PROGRESS_DELAY_MS = 320;
const BUILD_TIMEOUT_MS = 60_000;
const KEEP_DELAY_MS = 250;
const COPIED_MS = 1600;

const byId = (id) => document.getElementById(id);
const wide = matchMedia("(min-width: 78rem)");
const viewer = createViewer(byId("model-view"));
const client = createModelClient({
  workerUrl: new URL("../../demos/model-worker.js", import.meta.url),
  wasmUrl: new URL("../../demos/feruscad_model.wasm.gz", import.meta.url).href,
  timeoutMs: BUILD_TIMEOUT_MS,
});

/* ---- the form. `form` holds the sizes as typed, and only `parseConfig` reads them as lengths */

let nextObjectId = 1;
const withId = (row) => ({ ...row, id: nextObjectId++ });
const withIds = (own) => ({ ...own, objects: own.objects.map(withId) });

let form = withIds(formFor(PRESETS[0]));
/** The layouts by hand before and after the one on screen */
let histories = { exact: emptyHistory(), grid: emptyHistory() };

function setPath(path, value) {
  const [group, key] = path.split(".");
  form[group][key] = value;
}

/** A fraction needs a space and a slash, which a phone leaves out of its number keys */
const LENGTH_KEYS = { mm: "decimal", in: "text" };
const EXAMPLES = { mm: "250", in: "12 1/2" };

const TURN_ICON = '<svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true"><path d="M14.6 7.2A6 6 0 1 0 15 10M15 3.2v4.2h-4.2"/></svg>';
const SCOOP_ICON = '<svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true"><path d="M2.5 14.5V5h3c0 6.5 7 6.5 7 0h3v9.5z"/></svg>';
const REMOVE_ICON = '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="m4 4 8 8M12 4l-8 8"/></svg>';

function rowField(row, key, label, name) {
  const field = document.createElement("label");
  field.className = "obj-size";
  const words = document.createElement("span");
  words.textContent = label;
  const input = document.createElement("input");
  input.id = `object-${row.id}-${key}`;
  if (key === "quantity") {
    input.type = "number";
    input.inputMode = "numeric";
    input.step = "1";
    input.min = "1";
    input.value = String(row.quantity);
  } else {
    input.type = "text";
    input.spellcheck = false;
    input.inputMode = LENGTH_KEYS[form.unit];
    input.value = entryText(row[key], form.unit);
  }
  if (key === "pocketDepth") input.placeholder = "Full";
  input.setAttribute("aria-label", key === "pocketDepth" ? `Pocket depth for ${name}, full if empty` : `${label} of ${name}`);
  input.addEventListener("input", () => {
    row[key] = input.value;
    edited();
  });
  field.append(words, input);
  return field;
}

function rowToggle(row, key, { label, title, name, icon }) {
  const field = document.createElement("label");
  field.className = "obj-toggle";
  field.title = title;
  const input = document.createElement("input");
  input.type = "checkbox";
  input.checked = row[key];
  input.setAttribute("aria-label", name);
  input.addEventListener("change", () => {
    row[key] = input.checked;
    edited();
  });
  const words = document.createElement("span");
  words.textContent = label;
  field.append(words, input);
  field.insertAdjacentHTML("beforeend", icon);
  return field;
}

function objectRow(row, index) {
  const item = document.createElement("li");
  item.className = "obj";
  item.dataset.object = String(row.id);
  item.style.setProperty("--tint", tintOf(index));
  const shownName = row.name || `object ${index + 1}`;

  const title = document.createElement("div");
  title.className = "obj-title";
  const number = document.createElement("span");
  number.className = "obj-number";
  number.setAttribute("aria-hidden", "true");
  number.textContent = String(index + 1);
  const name = document.createElement("input");
  name.type = "text";
  name.className = "obj-name";
  name.maxLength = MAX_NAME_LENGTH;
  name.value = row.name;
  name.placeholder = `Object ${index + 1}`;
  name.setAttribute("aria-label", `Name of object ${index + 1}`);
  name.addEventListener("input", () => {
    row.name = name.value;
    edited();
  });
  title.append(number, name);

  const remove = document.createElement("button");
  remove.type = "button";
  remove.className = "obj-remove";
  remove.disabled = form.objects.length === 1;
  remove.setAttribute("aria-label", `Remove ${shownName}`);
  remove.innerHTML = REMOVE_ICON;
  remove.addEventListener("click", () => {
    const at = form.objects.indexOf(row);
    form.objects.splice(at, 1);
    for (const mode of Object.keys(histories)) {
      form.arranged[mode] = withoutObject(form.arranged[mode], at);
      histories[mode] = historyWithout(histories[mode], at);
    }
    drawObjects();
    edited();
    const next = byId("objects").children[Math.min(at, form.objects.length - 1)];
    next?.querySelector(".obj-remove:not(:disabled), input")?.focus();
  });

  item.append(
    title,
    rowField(row, "length", "Length", shownName),
    rowField(row, "width", "Width", shownName),
    rowField(row, "height", "Height", shownName),
    rowField(row, "quantity", "Qty", shownName),
    rowField(row, "pocketDepth", "Pocket", shownName),
    rowToggle(row, "hasScoop", { label: "Scoop", title: "Finger scoop", name: `Finger scoop for ${shownName}`, icon: SCOOP_ICON }),
    rowToggle(row, "canTurn", { label: "Turn", title: "Allow 90° rotation", name: `Allow 90° rotation of ${shownName}`, icon: TURN_ICON }),
    remove,
  );
  return item;
}

function drawObjects() {
  byId("objects").replaceChildren(...form.objects.map(objectRow));
  byId("add-object").disabled = form.objects.length >= MAX_ROWS;
}

function drawChoices() {
  for (const radio of document.querySelectorAll('input[name="mode"]')) radio.checked = radio.value === form.mode;
  for (const radio of document.querySelectorAll('input[name="heightMode"]')) radio.checked = radio.value === form.tray.heightMode;
  for (const radio of document.querySelectorAll('input[name="unit"]')) radio.checked = radio.value === form.unit;
  byId("skip-empty").checked = form.skipEmpty;
  byId("mode-exact").hidden = form.mode !== "exact";
  byId("mode-grid").hidden = form.mode !== "grid";
  byId("custom-height").hidden = form.tray.heightMode !== "custom";
  const bed = BEDS.find((own) => own.id === form.bed.id);
  byId("custom-bed").hidden = bed !== undefined;
  byId("bed-size").hidden = bed === undefined;
  byId("bed-size").textContent = bed ? measure(form.unit).size(units(bed.width), units(bed.depth), units(bed.height)) : "";
}

function drawForm() {
  for (const field of document.querySelectorAll("[data-path]")) {
    const [group, key] = field.dataset.path.split(".");
    if (field.id === "bed-id") {
      field.value = form.bed.id;
      continue;
    }
    field.value = entryText(form[group][key], form.unit);
    field.inputMode = LENGTH_KEYS[form.unit];
    if (group === "drawer") field.placeholder = EXAMPLES[form.unit];
  }
  for (const label of document.querySelectorAll(".gen-unit i")) label.textContent = form.unit;
  byId("objects-cue").textContent = `size of one, in ${form.unit === "mm" ? "mm" : "inches"}`;
  drawChoices();
  drawObjects();
}

/** The own list that a preset or a link replaced. It stays on offer until somebody takes it back */
let replaced = null;

function drawStart() {
  const preset = presetOf(form);
  for (const button of byId("presets").children) button.setAttribute("aria-pressed", String(button.value === preset?.id));
  byId("undo").hidden = replaced === null;
}

/** Shows another form, and keeps the one on screen if somebody made it, or changed its other layout by hand */
function replaceForm(next) {
  const isOwn = presetOf(form) === null || Object.values(form.arranged).some(Boolean);
  if (isOwn && keptText(form) !== keptText(next)) replaced = form;
  form = withIds(next);
  histories = { exact: emptyHistory(), grid: emptyHistory() };
  drawForm();
}

/* ---- the link and what the browser keeps. Both follow the form, and an opened link alone changes neither */

let keepTimer = null;

/** The bare address opens what the browser keeps, so it stands for the start design only if nothing else is there */
function drawAddress() {
  const state = encodeForm(form);
  const { current } = loadKept();
  const isBare = state === START_STATE && (current === null || encodeForm(current) === START_STATE);
  history.replaceState(null, "", isBare ? location.pathname + location.search : `#${state}`);
}

/** A link has only the layout that was on screen. If the rest is the same too, the page keeps the other layout as well */
function openLink(next) {
  if (encodeForm(form) !== encodeForm(next)) replaceForm(next);
}

function keepNow() {
  if (keepTimer === null) return;
  clearTimeout(keepTimer);
  keepTimer = null;
  keep({ current: form, replaced });
  drawAddress();
}

function keepSoon() {
  clearTimeout(keepTimer);
  keepTimer = setTimeout(keepNow, KEEP_DELAY_MS);
}

function showLinkNote(text) {
  byId("link-note").hidden = text === "";
  byId("link-note").textContent = text;
}

/* ---- the build, as one of these states. Only `ready` has files to download
 *   blocked   the layout has a problem, so there is nothing to build
 *   building  the shape or its checks are on the way
 *   ready     `checked` holds the files of the shape on screen
 *   failed    the shape was refused or could not be built
 */
let build = { kind: "blocked" };
/** The last build that passed, which returns to the 3D view when a newer one does not */
let checked = null;
/** The layout of the form, or null while `inputProblems` has a reason why there is none */
let layout = null;
/** The same layout as something to edit by hand, or null while there is none */
let board = null;
let inputProblems = [];
let request = 0;
let buildTimer = null;
let progressTimer = null;

function setLink(link, url) {
  if (url) {
    link.href = url;
    link.removeAttribute("aria-disabled");
    return;
  }
  link.removeAttribute("href");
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

  const stale = byId("model-stale");
  const isStale = (build.kind === "blocked" || build.kind === "failed") && checked !== null;
  stale.hidden = !isStale;
  stale.textContent = build.kind === "failed" ? "Last model that passed its checks" : "Last layout that fits";
  const empty = byId("model-empty");
  empty.hidden = checked !== null || build.kind === "ready" || build.hasPreview === true;
  empty.textContent = {
    blocked: "The 3D view appears when everything fits.",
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
  if (/too large/.test(text)) return "This organizer is too large to build in the browser. Use fewer objects.";
  if (/too long/.test(text)) return "This organizer took too long to build. Use fewer objects or try again.";
  return "The model could not be built. Check your connection, then try again or reload the page.";
}

function filesOf(result, source) {
  return {
    threemf: URL.createObjectURL(new Blob([result.threemfBytes], { type: "model/3mf" })),
    fcad: URL.createObjectURL(new Blob([source], { type: "text/plain;charset=utf-8" })),
  };
}

function bedMmOf({ bed }) {
  return [Number(mm(bed.width)), Number(mm(bed.depth)), Number(mm(bed.height))];
}

function accept(result, source, viewerHtml, plan, bedKey) {
  if (checked) Object.values(checked.files).forEach((url) => URL.revokeObjectURL(url));
  checked = { source, bedKey, viewerHtml, files: filesOf(result, source), summary: result.summary, plan };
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
      name: "drawer-organizer",
      source,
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
    if (result.ok) accept(result, source, viewerHtml, plan, bedKey);
    else fail(readChecks(result.summary, plan).problems, result.summary.check_text);
  } catch (error) {
    if (error instanceof SupersededError || own !== request) return;
    fail([publicError(error)], "");
  }
}

/** Builds the layout that is on screen, or takes back the files of the same one */
function startBuild() {
  stopBuild();
  if (!layout?.fits) {
    build = { kind: "blocked" };
    drawBuild();
    drawChecks();
    return;
  }
  const { plan } = layout;
  const source = fcadSource(plan);
  const bedMm = bedMmOf(plan);
  const bedKey = bedMm.join(",");
  drawCode(source);
  if (checked?.source === source && checked?.bedKey === bedKey) {
    // the same shape can come with another unit
    checked.plan = plan;
    build = { kind: "ready" };
    drawBuild();
    drawChecks();
    return;
  }
  build = { kind: "building", hasPreview: false };
  drawBuild();
  buildTimer = setTimeout(() => void runBuild(source, plan, bedMm, bedKey), BUILD_DELAY_MS);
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

function sizeSummary({ parts, mode, height, unit }) {
  const { length, size } = measure(unit);
  const pockets = parts.flatMap((part) => part.pockets);
  const fitted = pockets.filter((pocket) => pocket.object).length;
  const spare = pockets.length - fitted;
  const thing = mode === "grid" ? "bin" : "tray";
  return {
    size: parts.length === 1
      ? `1 ${thing}, ${size(parts[0].width, parts[0].depth, height)}`
      : `${parts.length} ${thing}s, ${length(height)} high`,
    count: `${fitted} ${fitted === 1 ? "compartment" : "compartments"}${spare > 0 ? ` + ${spare} spare` : ""}`,
  };
}

function setText(node, text) {
  if (node.textContent !== text) node.textContent = text;
}

/** The headline, from the input, then the layout, then the build */
function outcome() {
  if (!layout) return { word: "Check the sizes", size: "", count: "", problems: inputProblems, notes: [] };
  if (!layout.fits) return { word: "Does not fit", size: "", count: "", problems: layout.problems.map((own) => own.message), notes: layout.notes };
  const summary = sizeSummary(layout.plan);
  return build.kind === "failed"
    ? { word: "Not ready to print", ...summary, problems: build.messages, notes: layout.notes }
    : { word: "Everything fits", ...summary, problems: [], notes: layout.notes };
}

function drawFit() {
  const { word, size, count, problems, notes } = outcome();
  for (const place of ["fit", "dock"]) {
    byId(place).dataset.state = problems.length > 0 ? "blocked" : "fits";
    setText(byId(`${place}-word`), word);
    setText(byId(`${place}-size`), size);
  }
  setText(byId("fit-count"), count);
  fillList(byId("fit-problems"), problems);
  fillList(byId("fit-notes"), notes.map((own) => own.message));
}

function planRoom() {
  const { clientWidth: width, clientHeight } = byId("plan");
  return { width, height: wide.matches ? clientHeight : Math.min(440, Math.max(230, innerHeight * 0.5)) };
}

function drawPlanView() {
  if (!layout) return;
  const room = planRoom();
  if (room.width <= 0) return;
  const cuts = cutsOn(board).map((cut) => ({ ...cut, range: rangeOfCut(board, cut) }));
  editor.show(board, drawPlan(byId("plan"), layout.plan, room, { spots: board.spots, selected: editor.selectedOn(board), cuts }));
}

/* ---- the layout by hand */

function drawSteps() {
  const { past, future } = histories[form.mode];
  const isByHand = form.arranged[form.mode] !== null;
  byId("layout-steps").hidden = !isByHand && past.length === 0 && future.length === 0;
  byId("layout-undo").disabled = past.length === 0;
  byId("layout-redo").disabled = future.length === 0;
  byId("layout-reset").disabled = !isByHand;
}

function showArrangement(arrangement, history) {
  form.arranged = { ...form.arranged, [form.mode]: arrangement };
  histories[form.mode] = history;
  edited();
}

function arrange(arrangement) {
  const now = form.arranged[form.mode];
  showArrangement(arrangement && simplest(board.config, arrangement), remember(histories[form.mode], now));
}

function takeStep(step, words) {
  const taken = step(histories[form.mode], form.arranged[form.mode]);
  if (!taken) return;
  showArrangement(taken.arrangement, taken.history);
  editor.say(words);
}
const undoLayout = () => takeStep(stepBack, "Undone.");
const redoLayout = () => takeStep(stepForward, "Redone.");

const editor = createEditor({ onChange: arrange, redraw: drawPlanView });

function drawChecks() {
  const host = byId("checks");
  // a quick update leaves the last checks in place until the new ones replace them
  const isOwn = build.kind === "ready" || (build.kind === "building" && byId("results").dataset.busy !== "true");
  const found = build.kind === "failed"
    ? { problems: build.messages, warnings: [], facts: [], parts: [] }
    : isOwn && checked ? readChecks(checked.summary, checked.plan) : null;
  const log = build.kind === "failed" ? build.log : checked?.summary.check_text;
  const tab = byId("checks-tab");
  if (found?.problems.length || found?.warnings.length) tab.dataset.alert = "true";
  else delete tab.dataset.alert;
  byId("check-details").hidden = !found || !log;
  byId("check-log").textContent = (log ?? "").replace(/^ok, checked in .*$/gm, "ok");
  if (!found) {
    const words = document.createElement("p");
    words.className = "check-loading";
    words.textContent = build.kind === "blocked" ? "The checks run when everything fits." : "Checking…";
    host.replaceChildren(words);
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
  if (found.facts.length > 0) {
    const facts = document.createElement("ul");
    facts.className = "check-facts";
    facts.append(...listItems(found.facts));
    blocks.push(facts);
  }
  if (found.parts.length > 0) {
    const parts = document.createElement("ul");
    parts.className = "check-parts";
    parts.append(...found.parts.map((part) => {
      const item = document.createElement("li");
      const name = document.createElement("span");
      name.className = "check-part-name";
      name.textContent = part.title;
      const size = document.createElement("span");
      size.className = "check-part-dims";
      size.textContent = `${part.size} · ${part.volume}`;
      item.append(name, size);
      return item;
    }));
    blocks.push(parts);
  }
  host.replaceChildren(...blocks);
}

const TOKENS = /(\/\/.*)|("(?:[^"\\]|\\.)*")|\b(\d+(?:\.\d+)?(?:[a-z]+\d*)?)\b|\b(input|let|fn|for|in|struct|test|holds)\b|\b([A-Z][A-Za-z0-9]*)\b/g;
const TOKEN_CLASSES = ["c", "s", "n", "w", "t"];

/** Every piece goes in as text, so a name can never become markup */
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
  byId("code").textContent = "// the code appears when everything fits";
  byId("copy-code").hidden = true;
}

const startPrompt = byId("prompt").textContent;

function drawPrompt() {
  const { problems } = outcome();
  const design = layout?.fits
    ? { kind: "fits", plan: layout.plan, source: fcadSource(layout.plan) }
    : { kind: "blocked", problems };
  setText(byId("prompt"), encodeForm(form) === START_STATE ? startPrompt : promptFor(form, design));
}

function update() {
  const parsed = parseConfig(form);
  layout = parsed.ok ? planLayout(parsed.config) : null;
  board = layout && boardOf(parsed.config, layout.plan);
  inputProblems = parsed.ok ? [] : parsed.problems.map((own) => own.message);
  const bad = new Set(parsed.ok ? [] : parsed.problems.flatMap((own) => own.field ?? []));
  for (const input of document.querySelectorAll("#controls input[id]")) {
    if (bad.has(input.id)) input.setAttribute("aria-invalid", "true");
    else input.removeAttribute("aria-invalid");
  }
  drawSteps();
  if (!board) editor.hide();
  if (layout) {
    drawPlanView();
    drawLegend(byId("legend"), layout.plan, parsed.config.objects);
    byId("plan-margin").textContent = marginText(layout.plan);
    const { length } = measure(form.unit);
    setText(byId("more-note"), `${length(layout.plan.height)} high, ${length(parsed.config.wall)} walls`);
  } else {
    setText(byId("more-note"), "");
  }
  if (["tray-wall", "tray-floor", "tray-clearance", "tray-height"].some((id) => bad.has(id))) byId("more").open = true;
  const unfit = new Set((layout?.problems ?? []).flatMap((own) => own.objects));
  for (const row of byId("objects").children) row.classList.toggle("is-unfit", unfit.has(Number(row.dataset.object)));
  byId("plan-panel").dataset.stale = String(!layout);
  if (!layout?.fits) drawNoCode();
  // the files of the last design go first, whatever comes after
  startBuild();
  drawPrompt();
}

/** After every change that somebody made */
function edited() {
  update();
  showLinkNote("");
  drawStart();
  keepSoon();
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

for (const preset of PRESETS) {
  const button = document.createElement("button");
  button.type = "button";
  button.value = preset.id;
  button.textContent = preset.label;
  button.ariaLabel = preset.name;
  button.addEventListener("click", () => {
    replaceForm(formFor(preset, form));
    edited();
  });
  byId("presets").append(button);
}

byId("undo").addEventListener("click", () => {
  const own = replaced;
  replaced = null;
  replaceForm(own);
  edited();
  byId("presets").firstElementChild.focus();
});

for (const bed of BEDS) {
  byId("bed-id").append(new Option(bed.label, bed.id));
}
byId("bed-id").append(new Option("Custom", CUSTOM_BED_ID));

for (const field of document.querySelectorAll("[data-path]")) {
  field.addEventListener("input", () => {
    setPath(field.dataset.path, field.value);
    drawChoices();
    edited();
  });
}
for (const radio of document.querySelectorAll('#controls input[type="radio"]')) {
  radio.addEventListener("change", () => {
    if (radio.name === "unit") {
      form = inUnit(form, radio.value);
      drawForm();
    } else if (radio.name === "mode") form.mode = radio.value;
    else form.tray.heightMode = radio.value;
    drawChoices();
    edited();
  });
}

byId("skip-empty").addEventListener("change", () => {
  form.skipEmpty = byId("skip-empty").checked;
  edited();
});

byId("controls").addEventListener("submit", (event) => event.preventDefault());
byId("add-object").addEventListener("click", () => {
  form.objects.push(withId(newObject(form.unit)));
  drawObjects();
  edited();
  byId("objects").lastElementChild.querySelector("input").focus();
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

for (const id of ["get-3mf", "get-fcad"]) {
  byId(id).addEventListener("click", (event) => {
    if (byId(id).getAttribute("aria-disabled") === "true") event.preventDefault();
  });
}

byId("retry").addEventListener("click", startBuild);

byId("layout-undo").addEventListener("click", undoLayout);
byId("layout-redo").addEventListener("click", redoLayout);
byId("layout-reset").addEventListener("click", () => {
  arrange(null);
  editor.say("Everything is packed again, and nothing is locked.");
});
addEventListener("keydown", (event) => {
  // a field has its own undo for what somebody typed
  if (!(event.ctrlKey || event.metaKey) || event.altKey || event.target.closest?.("input:not([type=checkbox], [type=radio]), select")) return;
  const key = event.key.toLowerCase();
  const isRedo = (key === "z" && event.shiftKey) || (key === "y" && event.ctrlKey);
  if (!isRedo && key !== "z") return;
  event.preventDefault();
  if (isRedo) redoLayout();
  else undoLayout();
});

copyOnPress(byId("copy-code"), byId("code"));
copyOnPress(byId("copy-prompt"), byId("prompt"));

let copiedTimer = null;
byId("copy-link").addEventListener("click", async () => {
  const words = byId("copy-link").lastElementChild;
  // even the start design goes in full, or the reader would see their own list
  const link = `${location.origin}${location.pathname}#${encodeForm(form)}`;
  clearTimeout(copiedTimer);
  try {
    await navigator.clipboard.writeText(link);
    words.textContent = "Copied";
  } catch {
    prompt("Copy this link", link);
    return;
  }
  copiedTimer = setTimeout(() => { words.textContent = "Copy link"; }, COPIED_MS);
});

connectDock(() => selectView("plan"));

wide.addEventListener("change", drawPlanView);
let drawnRoom = "";
new ResizeObserver(([{ contentRect: { width, height } }]) => {
  // on a narrow window the drawing sets its own height
  const room = wide.matches ? `${width} ${height}` : String(width);
  if (room === drawnRoom) return;
  drawnRoom = room;
  drawPlanView();
}).observe(byId("plan"));
document.fonts.ready.then(drawPlanView);

addEventListener("pagehide", keepNow);
addEventListener("hashchange", () => {
  const asked = readHash(location.hash);
  if (asked.kind === "design") {
    keepNow();
    openLink(asked.form);
    drawAddress();
    showLinkNote("");
    drawStart();
    update();
    return;
  }
  drawAddress();
  if (asked.kind === "broken") showLinkNote("That link is incomplete. Your design has not changed.");
});

function start() {
  const asked = readHash(location.hash);
  const own = loadKept();
  replaced = own.replaced;
  if (own.current) form = withIds(own.current);
  if (asked.kind === "design") openLink(asked.form);
  if (asked.kind === "broken") {
    replaceForm(formFor(PRESETS[0]));
    showLinkNote("This link is incomplete, so you see the default drawer.");
  }
  drawForm();
  drawStart();
  drawAddress();
  selectView("plan");
  update();
}

start();
