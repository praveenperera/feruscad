import { createModelClient, SupersededError } from "../../demos/model-client.js";
import { copyOnPress } from "../copy.js";
import { createViewer } from "./viewer.js";
import { readChecks } from "./checks.js";
import {
  DRILLS, FIELDS, PULLS, entryText, keepLength, lengthText, mm, parseConfig, rangeText, readLength, sizeText, spacingEntry, startForm, typedEntry, units,
} from "./config.js";
import { drawDiagram } from "./diagram.js";
import { fcadSource } from "./fcad.js";
import { fileName, planGuide } from "./guide.js";
import { drawLabel } from "./label.js";
import { agentPrompt } from "./prompt.js";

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


const form = startForm();
const defaultSource = fcadSource(planGuide(parseConfig(form).config));

function setText(node, text) {
  if (node.textContent !== text) node.textContent = text;
}

function choice(group, value, label, name = label) {
  const own = document.createElement("label");
  const input = Object.assign(document.createElement("input"), { type: "radio", name: group, value, ariaLabel: name });
  own.append(input, Object.assign(document.createElement("span"), { textContent: label }));
  return own;
}

/** The button of the drill size, or `custom` when it is none of them */
function drillChoice() {
  const { unit } = form;
  if (form.isDrillCustom) return "custom";
  const { length } = form.drill;
  return DRILLS[unit].find((text) => readLength(text, unit) === length) ?? "custom";
}

function drawPresets() {
  const { unit } = form;
  byId("pulls").replaceChildren(choice("pull", "knob", "Knob", "Knob, 1 hole"),
    ...PULLS[unit].map((size) => choice("pull", size, size, `${size} ${unit}`)), choice("pull", "custom", "Custom"));
  byId("drills").replaceChildren(...DRILLS[unit].map((text) => choice("drill", text, text, `${text} ${unit}`)), choice("drill", "custom", "Custom"));
}

function drawChoices() {
  const pull = form.pull === "knob" || PULLS[form.unit].includes(form.pull) ? form.pull : "custom";
  const chosen = { ...form, pull, drill: drillChoice() };
  for (const radio of document.querySelectorAll('#controls input[type="radio"]')) radio.checked = radio.value === chosen[radio.name];
  byId("custom-spacing").hidden = pull !== "custom";
  byId("custom-drill").hidden = chosen.drill !== "custom";
  byId("stop-fields").hidden = form.corner === "none";
  byId("sleeve-fields").hidden = form.mode === "plain";
  byId("label").checked = form.hasLabel;
  byId("notch").checked = form.hasNotch;
}

function drawTexts() {
  for (const [key, field] of Object.entries(FIELDS)) {
    byId(field.id).value = entryText(key === "spacing" ? spacingEntry(form) : form[key], form.unit);
  }
}

function drawUnit() {
  const { unit } = form;
  for (const words of document.querySelectorAll(".gen-unit i")) words.textContent = unit;
  // a fraction needs the slash, which a phone leaves out of its number keys
  for (const { id, min } of Object.values(FIELDS)) byId(id).inputMode = unit === "mm" && min >= 0 ? "decimal" : "text";
  byId("spacing-note").textContent = `${rangeText(FIELDS.spacing, unit)}. ${unit === "mm" ? "3 in is 76.2 mm." : "Fractions such as 3-1/2 work."}`;
  byId("drill-range").textContent = rangeText(FIELDS.drill, unit);
}

function drawForm() {
  drawPresets();
  drawUnit();
  drawTexts();
  drawChoices();
}

function setUnit(unit) {
  for (const key of Object.keys(FIELDS)) form[key] = keepLength(form[key]);
  form.unit = unit;
  drawForm();
}

/* ---- the build, as one of these states. Only `ready` has files to download
 *   blocked   the sizes have a problem, so there is nothing to build
 *   building  the shape or its checks are on the way
 *   ready     `checked` holds the files of the shape on screen
 *   failed    the shape was refused or could not be built
 */
let build = { kind: "blocked" };
/** The last build that passed, which returns to the 3D view when a newer one does not */
let checked = null;
/** The sizes of the form, or null while `inputProblems` has a reason why there are none */
let plan = null;
let inputProblems = [];
let request = 0;
let buildTimer = null;
let progressTimer = null;

const canBuild = () => plan !== null && plan.placement !== "none";

function setLink(link, file) {
  if (file) {
    link.href = file.url;
    link.download = file.name;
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

  const stale = byId("model-stale");
  stale.hidden = !((build.kind === "blocked" || build.kind === "failed") && checked !== null);
  stale.textContent = build.kind === "failed" ? "Last model that passed its checks" : "Last guide that fits";
  const empty = byId("model-empty");
  empty.hidden = checked !== null || build.kind === "ready" || build.hasPreview === true;
  empty.textContent = {
    blocked: "The 3D view appears when the sizes work.",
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
  if (/too long/.test(text)) return "The guide took too long to build. Try again.";
  return "The guide could not be built. Check your connection, then try again or reload the page.";
}

function filesOf(result, source, own) {
  const file = (content, type, ending) =>
    ({ url: URL.createObjectURL(new Blob([content], { type })), name: `${fileName(own)}.${ending}` });
  return {
    threemf: file(result.threemfBytes, "model/3mf", "3mf"),
    step: result.stepBytes?.length ? file(result.stepBytes, "application/step", "step") : null,
    fcad: file(source, "text/plain;charset=utf-8", "fcad"),
  };
}

function bedMmOf(own) {
  const side = Number(mm(own.bed));
  return [side, side, side];
}

function accept(result, source, viewerHtml, own, bedKey) {
  if (checked) Object.values(checked.files).forEach((file) => file && URL.revokeObjectURL(file.url));
  checked = { source, bedKey, viewerHtml, files: filesOf(result, source, own), summary: result.summary, plan: own };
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

async function runBuild(source, ownPlan, bedMm, bedKey) {
  const own = request;
  let viewerHtml = "";
  try {
    const result = await client.rebuild({
      name: "pull-drill-guide",
      includeStep: true,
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
    if (result.ok) accept(result, source, viewerHtml, ownPlan, bedKey);
    else {
      const { problems } = readChecks(result.summary, ownPlan, form.unit);
      setText(byId("prompt"), agentPrompt(form, ownPlan, null, problems));
      fail(problems, result.summary.check_text);
    }
  } catch (error) {
    if (error instanceof SupersededError || own !== request) return;
    fail([publicError(error)], "");
  }
}

/** Builds the guide that is on screen, or takes back the files of the same one */
function startBuild() {
  stopBuild();
  if (!canBuild()) {
    build = { kind: "blocked" };
    setText(byId("prompt"), agentPrompt(form, plan, null, outcome().problems));
    drawNoCode();
    drawBuild();
    drawChecks();
    return;
  }
  const source = fcadSource(plan);
  const isDefault = form.unit === "mm" && form.pull !== "custom" && !form.isDrillCustom && source === defaultSource;
  setText(byId("prompt"), agentPrompt(form, plan, isDefault ? null : source, []));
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
  const own = plan;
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

/** The headline, from the input, then the bed, then the build */
function outcome() {
  if (!plan) return { word: "Check the sizes", size: "", problems: inputProblems.map((own) => own.message), notes: [] };
  const { width, depth, height, bed, placement, pull, widestSpacing } = plan;
  const { unit } = form;
  const size = `${[width, depth, height].map((own) => sizeText(own, unit)).join(" × ")} ${unit}`;
  const bedName = `${mm(bed)} mm bed`;
  if (placement === "none") {
    const shorter = plan.stop ? " Reduce the side offset or remove a corner stop." :
      pull.kind === "bar" && widestSpacing >= units(FIELDS.spacing.min)
      ? ` With this edge offset, the longest spacing that fits is ${lengthText(widestSpacing, unit)}.`
      : "";
    return {
      word: `Too large for a ${bedName}`,
      size,
      problems: [`The guide is ${lengthText(width, unit)} wide and does not fit a ${mm(bed)} × ${mm(bed)} mm bed, even diagonally.${shorter}`],
      notes: [],
    };
  }
  const notes = plan.label.note ? [plan.label.note] : [];
  if (build.kind === "failed") return { word: "Not ready to print", size, problems: build.messages, notes };
  return { word: `Fits a ${bedName}${placement === "diagonal" ? " diagonally" : ""}`, size, problems: [], notes };
}

function drawFit() {
  const { word, size, problems, notes } = outcome();
  for (const place of ["fit", "dock"]) {
    byId(place).dataset.state = problems.length > 0 ? "blocked" : "fits";
    setText(byId(`${place}-word`), word);
    setText(byId(`${place}-size`), size);
  }
  fillList(byId("fit-problems"), problems);
  fillList(byId("fit-notes"), notes);
}

function drawPlan() {
  const { clientWidth: width } = byId("plan");
  if (!plan || width === 0) return;
  const height = wide.matches ? byId("plan").clientHeight : 520;
  drawDiagram(byId("plan"), plan, form.unit, { width, height });
}

function drawChecks() {
  const host = byId("checks");
  // a quick update leaves the last checks in place until the new ones replace them
  const isOwn = build.kind === "ready" || (build.kind === "building" && byId("results").dataset.busy !== "true");
  const found = build.kind === "failed"
    ? { problems: build.messages, warnings: [], facts: [], measures: [] }
    : isOwn && checked ? readChecks(checked.summary, checked.plan, form.unit) : null;
  const log = build.kind === "failed" ? build.log : checked?.summary.check_text;
  const tab = byId("checks-tab");
  if (found?.problems.length || found?.warnings.length) tab.dataset.alert = "true";
  else delete tab.dataset.alert;
  byId("check-details").hidden = !found || !log;
  byId("check-log").textContent = (log ?? "").replace(/^ok, checked in .*$/gm, "ok");
  if (!found) {
    const words = document.createElement("p");
    words.className = "check-loading";
    words.textContent = build.kind === "blocked" ? "The checks run when the sizes work." : "Checking…";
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
  const list = (className, items) => {
    const own = document.createElement("ul");
    own.className = className;
    own.append(...items);
    return own;
  };
  const blocks = [head];
  if (found.problems.length + found.warnings.length > 0) {
    blocks.push(list("check-issues", [...listItems(found.problems), ...listItems(found.warnings, "is-warn")]));
  }
  if (found.facts.length > 0) blocks.push(list("check-facts", listItems(found.facts)));
  if (found.measures.length > 0) {
    blocks.push(list("check-parts", found.measures.map(({ title, size }) => {
      const item = document.createElement("li");
      item.append(
        Object.assign(document.createElement("span"), { className: "check-part-name", textContent: title }),
        Object.assign(document.createElement("span"), { className: "check-part-dims", textContent: size }),
      );
      return item;
    })));
  }
  host.replaceChildren(...blocks);
}

const TOKENS = /(\/\/.*)|("(?:[^"\\]|\\.)*")|\b(\d+(?:\.\d+)?(?:[a-z]+\d*)?)\b|\b(input|let|fn|for|in|with|if|else|require|test|holds|true|false)\b|\b([A-Z][A-Za-z0-9]*)\b/g;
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
  byId("code").textContent = "// the code appears when the sizes work";
  byId("copy-code").hidden = true;
}

function update() {
  const { unit } = form;
  const parsed = parseConfig(form);
  plan = parsed.ok ? planGuide(parsed.config) : null;
  inputProblems = parsed.ok ? [] : parsed.problems;
  const bad = new Set(inputProblems.map((own) => own.field));
  for (const { id } of Object.values(FIELDS)) {
    if (bad.has(id)) byId(id).setAttribute("aria-invalid", "true");
    else byId(id).removeAttribute("aria-invalid");
  }
  if (["thickness", "lipDepth", "lipThickness"].some((key) => bad.has(FIELDS[key].id))) byId("more").open = true;
  const pitch = spacingEntry(form).length;
  byId("pulls-note").hidden = unit === "mm" || form.pull === "knob" || pitch === null;
  setText(byId("pulls-note"), pitch === units(128) ? "128 mm center to center. An exact 5 in pull measures 127 mm." : `${mm(pitch)} mm center to center`);
  setText(byId("stop-note"), plan?.stop?.left && plan.stop.right
    ? `${lengthText(plan.width - 2 * plan.lipThickness, unit)} between stops. No extra clearance is included.`
    : "Left and right as you face the panel to drill, with the lip at the top.");
  setText(byId("seat-note"), plan?.sleeve
    ? `Seat Ø${mm(plan.diameter)} mm. Add to allow for shrinkage, subtract for a tighter fit.`
    : "Add to allow for shrinkage, subtract for a tighter fit.");
  const sizes = form.pull === "knob" ? "Edge offset" : "Spacing × offset";
  setText(byId("label-note"), plan?.label.note ?? `${sizes} and bit size in mm`);
  drawLabel(byId("imprint"), plan?.label);
  if (plan) {
    drawPlan();
    setText(byId("drill-note"), plan.sleeve ? `Through hole Ø${lengthText(plan.hole, unit)}` : `Hole prints at ${lengthText(plan.hole, unit)} for clearance`);
    setText(byId("more-note"), `${lengthText(plan.thickness, unit)} thick, ${lengthText(plan.lipDepth, unit)} lip`);
  } else {
    setText(byId("drill-note"), "");
    setText(byId("more-note"), "");
  }
  byId("plan-panel").dataset.stale = String(!plan);
  startBuild();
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

const CHOICES = {
  unit: setUnit,
  bed: (value) => { form.bed = value; },
  mode: (value) => { form.mode = value; },
  corner: (value) => { form.corner = value; },
  pull: (value) => {
    if (value === "custom") form.spacing = spacingEntry(form);
    form.pull = value;
  },
  drill: (value) => {
    form.isDrillCustom = value === "custom";
    if (!form.isDrillCustom) form.drill = { kind: "size", length: readLength(value, form.unit) };
  },
};
const CUSTOM_FIELDS = { pull: "spacing", drill: "drill" };

byId("controls").addEventListener("change", ({ target }) => {
  if (target.id === "notch") form.hasNotch = target.checked;
  else if (target.id === "label") form.hasLabel = target.checked;
  else if (target.type === "radio") CHOICES[target.name](target.value);
  else return;
  drawChoices();
  if (target.name === "drill" || target.name === "pull") drawTexts();
  update();
});
byId("controls").addEventListener("submit", (event) => event.preventDefault());
// arrow keys pass over a button on the way to the next one, so only a pointer moves on to the field
byId("controls").addEventListener("click", ({ target, detail }) => {
  if (detail > 0 && target.value === "custom" && target.type === "radio") byId(CUSTOM_FIELDS[target.name]).select();
});
for (const [key, { id }] of Object.entries(FIELDS)) {
  byId(id).addEventListener("input", () => {
    form[key] = typedEntry(byId(id).value, form.unit, FIELDS[key]);
    if (key === "spacing") form.pull = "custom";
    if (key === "drill") form.isDrillCustom = true;
    update();
  });
}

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
  selectView("plan");
  byId("results").scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
});
new IntersectionObserver(([seen]) => { byId("dock").hidden = seen.isIntersecting; }).observe(byId("results"));
// with everything above the window counted as seen, only results further down are not
new IntersectionObserver(([seen]) => {
  byId("dock-arrow").textContent = seen.isIntersecting ? "↑" : "↓";
}, { rootMargin: "100000px 0px 0px 0px" }).observe(byId("results"));

wide.addEventListener("change", drawPlan);
let planRoom = "";
new ResizeObserver(([{ contentRect: { width, height } }]) => {
  // on a narrow window the drawing sets its own height
  const room = wide.matches ? `${width} ${height}` : String(width);
  if (room === planRoom) return;
  planRoom = room;
  drawPlan();
}).observe(byId("plan"));
document.fonts.ready.then(drawPlan);

drawForm();
selectView("plan");
update();
