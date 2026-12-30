import { createModelClient, SupersededError } from "../../demos/model-client.js";
import { copyOnPress } from "../copy.js";
import { readChecks } from "./checks.js";
import { BEDS, CUSTOM_BED_ID, DEFAULT_BED_ID, MAX_ROWS, PRESETS, mm, parseConfig } from "./config.js";
import { fcadSource } from "./fcad.js";
import { planLayout } from "./layout.js";
import { drawLegend, drawPlan, marginText, tintOf } from "./plan.js";
import { createViewer } from "./viewer.js";

const BUILD_DELAY_MS = 120;
const PROGRESS_DELAY_MS = 320;
const BUILD_TIMEOUT_MS = 60_000;

const byId = (id) => document.getElementById(id);
const wide = matchMedia("(min-width: 78rem)");
const viewer = createViewer(byId("model-view"));
const client = createModelClient({
  workerUrl: new URL("../../demos/model-worker.js", import.meta.url),
  wasmUrl: new URL("../../demos/feruscad_model.wasm.gz", import.meta.url).href,
  timeoutMs: BUILD_TIMEOUT_MS,
});

/* ---- the form. `form` holds the text as typed, and only `parseConfig` reads it as numbers */

let nextObjectId = 1;
const withId = (row) => ({ ...row, id: nextObjectId++ });

function formFor(preset, bed = { id: DEFAULT_BED_ID, width: 256, depth: 256, height: 256 }) {
  return {
    drawer: { ...preset.drawer },
    tray: { ...preset.tray },
    mode: preset.mode,
    bed: { ...bed },
    objects: preset.objects.map(withId),
  };
}

let form = formFor(PRESETS[0]);

function setPath(path, value) {
  const [group, key] = path.split(".");
  form[group][key] = value;
}

const TURN_ICON = '<svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true"><path d="M14.6 7.2A6 6 0 1 0 15 10M15 3.2v4.2h-4.2"/></svg>';
const REMOVE_ICON = '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="m4 4 8 8M12 4l-8 8"/></svg>';

function numberField(row, key, label, name) {
  const field = document.createElement("label");
  field.className = "obj-size";
  const words = document.createElement("span");
  words.textContent = label;
  const input = document.createElement("input");
  input.type = "number";
  input.inputMode = key === "quantity" ? "numeric" : "decimal";
  input.step = key === "quantity" ? "1" : "any";
  input.min = "1";
  input.id = `object-${row.id}-${key}`;
  input.value = String(row[key]);
  input.setAttribute("aria-label", `${label} of ${name}`);
  input.addEventListener("input", () => {
    row[key] = input.value;
    edited();
  });
  field.append(words, input);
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
  name.maxLength = 32;
  name.value = row.name;
  name.placeholder = `Object ${index + 1}`;
  name.setAttribute("aria-label", `Name of object ${index + 1}`);
  name.addEventListener("input", () => {
    row.name = name.value;
    edited();
  });
  title.append(number, name);

  const turn = document.createElement("label");
  turn.className = "obj-turn";
  turn.title = "Allow 90° rotation";
  const canTurn = document.createElement("input");
  canTurn.type = "checkbox";
  canTurn.checked = row.canTurn;
  canTurn.setAttribute("aria-label", `Allow 90° rotation of ${shownName}`);
  canTurn.addEventListener("change", () => {
    row.canTurn = canTurn.checked;
    edited();
  });
  const turnWord = document.createElement("span");
  turnWord.textContent = "Turn";
  turn.append(turnWord, canTurn);
  turn.insertAdjacentHTML("beforeend", TURN_ICON);

  const remove = document.createElement("button");
  remove.type = "button";
  remove.className = "obj-remove";
  remove.disabled = form.objects.length === 1;
  remove.setAttribute("aria-label", `Remove ${shownName}`);
  remove.innerHTML = REMOVE_ICON;
  remove.addEventListener("click", () => {
    const at = form.objects.indexOf(row);
    form.objects.splice(at, 1);
    drawObjects();
    edited();
    const next = byId("objects").children[Math.min(at, form.objects.length - 1)];
    next?.querySelector(".obj-remove:not(:disabled), input")?.focus();
  });

  item.append(
    title,
    numberField(row, "length", "Length", shownName),
    numberField(row, "width", "Width", shownName),
    numberField(row, "height", "Height", shownName),
    numberField(row, "quantity", "Qty", shownName),
    turn,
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
  byId("mode-exact").hidden = form.mode !== "exact";
  byId("mode-grid").hidden = form.mode !== "grid";
  byId("custom-height").hidden = form.tray.heightMode !== "custom";
  const bed = BEDS.find((own) => own.id === form.bed.id);
  byId("custom-bed").hidden = bed !== undefined;
  byId("bed-size").hidden = bed === undefined;
  byId("bed-size").textContent = bed ? `${bed.width} × ${bed.depth} × ${bed.height} mm` : "";
}

function drawForm() {
  for (const field of document.querySelectorAll("[data-path]")) {
    const [group, key] = field.dataset.path.split(".");
    field.value = String(form[group][key]);
  }
  drawChoices();
  drawObjects();
}

function markPreset(id) {
  for (const button of byId("presets").children) button.setAttribute("aria-pressed", String(button.value === id));
}

/** The edited form that a preset replaced, until the next edit */
let replaced = null;

function offerUndo(own) {
  replaced = own;
  byId("undo").hidden = own === null;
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

function sizeSummary({ parts, mode, height }) {
  const pockets = parts.flatMap((part) => part.pockets);
  const fitted = pockets.filter((pocket) => pocket.object).length;
  const spare = pockets.length - fitted;
  const thing = mode === "grid" ? "bin" : "tray";
  return {
    size: parts.length === 1
      ? `1 ${thing}, ${mm(parts[0].width)} × ${mm(parts[0].depth)} × ${mm(height)} mm`
      : `${parts.length} ${thing}s, ${mm(height)} mm high`,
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
  if (room.width > 0) drawPlan(byId("plan"), layout.plan, room);
}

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

function update() {
  const parsed = parseConfig(form);
  layout = parsed.ok ? planLayout(parsed.config) : null;
  inputProblems = parsed.ok ? [] : parsed.problems.map((own) => own.message);
  const bad = new Set(parsed.ok ? [] : parsed.problems.flatMap((own) => own.field ?? []));
  for (const input of document.querySelectorAll("#controls input[id]")) {
    if (bad.has(input.id)) input.setAttribute("aria-invalid", "true");
    else input.removeAttribute("aria-invalid");
  }
  if (layout) {
    drawPlanView();
    drawLegend(byId("legend"), layout.plan, parsed.config.objects);
    byId("plan-margin").textContent = marginText(layout.plan);
    setText(byId("more-note"), `${mm(layout.plan.height)} mm high, ${mm(parsed.config.wall)} mm walls`);
  } else {
    setText(byId("more-note"), "");
  }
  if (["tray-wall", "tray-floor", "tray-clearance", "tray-height"].some((id) => bad.has(id))) byId("more").open = true;
  const unfit = new Set((layout?.problems ?? []).flatMap((own) => own.objects));
  for (const row of byId("objects").children) row.classList.toggle("is-unfit", unfit.has(Number(row.dataset.object)));
  byId("plan-panel").dataset.stale = String(!layout);
  if (!layout?.fits) drawNoCode();
  startBuild();
}

function edited() {
  offerUndo(null);
  markPreset(null);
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

for (const preset of PRESETS) {
  const button = document.createElement("button");
  button.type = "button";
  button.value = preset.id;
  button.textContent = preset.label;
  button.ariaLabel = preset.name;
  button.addEventListener("click", () => {
    const isEdited = byId("presets").querySelector("[aria-pressed=true]") === null;
    offerUndo(isEdited ? form : replaced);
    form = formFor(preset, form.bed);
    drawForm();
    markPreset(preset.id);
    update();
  });
  byId("presets").append(button);
}

byId("undo").addEventListener("click", () => {
  form = { ...replaced, bed: form.bed };
  drawForm();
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
    // the printer is no part of a preset
    if (field.dataset.path.startsWith("bed.")) update();
    else edited();
  });
}
for (const radio of document.querySelectorAll('#controls input[type="radio"]')) {
  radio.addEventListener("change", () => {
    if (radio.name === "mode") form.mode = radio.value;
    else form.tray.heightMode = radio.value;
    drawChoices();
    edited();
  });
}

byId("controls").addEventListener("submit", (event) => event.preventDefault());
byId("add-object").addEventListener("click", () => {
  form.objects.push(withId({ name: "", length: 60, width: 40, height: 20, quantity: 1, canTurn: true }));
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

copyOnPress(byId("copy-code"), byId("code"));
copyOnPress(byId("copy-prompt"), byId("prompt"));

byId("dock").addEventListener("click", (event) => {
  event.preventDefault();
  selectView("plan");
  byId("results").scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
});
new IntersectionObserver(([seen]) => { byId("dock").hidden = seen.isIntersecting; }).observe(byId("results"));
// with everything above the window counted as seen, only results further down are not
new IntersectionObserver(([seen]) => {
  byId("dock-arrow").textContent = seen.isIntersecting ? "↑" : "↓";
}, { rootMargin: "100000px 0px 0px 0px" }).observe(byId("results"));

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

drawForm();
markPreset(PRESETS[0].id);
selectView("plan");
update();
