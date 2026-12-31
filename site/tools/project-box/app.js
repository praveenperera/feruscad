import { PILOT_SHARE, planBox } from "./box.js";
import { byId, createGenerator, setText, wide } from "../generator.js";
import { lidScrews, openingReach, readChecks } from "./checks.js";
import {
  BEDS, CUSTOM_SCREW_ID, FITS, LIDS, LID_SCREWS, LID_THREADS, MOST_OPENINGS, MOUNTS, PRESETS, SCREWS, TABS, TAB_SCREWS, UNITS,
  mm, newForm, parseConfig, units, withNewOpening, withOpeningChoice, withOpeningText, withPreset, withText, withUnit, withoutOpening,
} from "./config.js";
import { drawDiagram } from "./diagram.js";
import { fcadSource } from "./fcad.js";
import { createOpenings } from "./openings.js";
import { boxPrompt, isStarter, unfinishedPrompt } from "./prompt.js";

const FILE_NAME = "project-box";


/* ---- the form */

let form = newForm();
let presetId = PRESETS[0].id;

const text = (length) => `${UNITS[form.unit].show(length)} ${form.unit}`;
const size = (...lengths) => `${lengths.map(UNITS[form.unit].show).join(" × ")} ${form.unit}`;
const words = { text, size };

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

/* ---- the build */

/** The plan of the form, or null while `inputProblems` has a reason why there is none */
let plan = null;
let inputProblems = [];

/** Such as `project-box-70x50mm`, always in millimeters like the files themselves */
const fileNameOf = ({ board }) => `${FILE_NAME}-${mm(board.length)}x${mm(board.width)}mm`;

const generator = createGenerator({
  name: FILE_NAME,
  drawing: "diagram",
  blocked: {
    view: "The 3D view appears when the sizes fit together.",
    checks: "The checks run when the sizes fit together.",
    code: "the code appears when the sizes fit together",
  },
  staleLabel: (kind) => (kind === "failed" ? "Last box that passed its checks" : "Last box that fits"),
  outcome,
  readChecks: (summary, own) => readChecks(summary, own, words),
  checkOrder: ["parts", "facts"],
  fileName: fileNameOf,
  errorText: (message) => (/too large|too long/.test(message)
    ? "This box took too long to build. Try again, or use smaller sizes."
    : "The model could not be built. Check your connection, then try again or reload the page."),
  onOpen: liftLid,
  retry: startBuild,
});

/** The first page opens with the lid above the box, so the standoffs are in sight. Later pages keep what somebody chose */
function liftLid(view) {
  view.postMessage({ type: "fcad:viewer", action: "explode", percent: 60 }, location.origin);
}

/** Builds the box that is on screen */
function startBuild() {
  const side = plan && Number(mm(plan.bed));
  generator.start(plan?.fits ? { plan, source: fcadSource(plan), bedMm: [side, side, side] } : null);
}

/* ---- results */

/** The headline, from the input, then the plan, then the build */
function outcome(failure) {
  if (!plan) return { word: "Check the sizes", size: "", problems: inputProblems.map((own) => own.message), notes: [] };
  const outside = `${size(plan.footprint.x, plan.footprint.y, plan.assembledHeight)} with lid${plan.tabs ? " and tabs" : ""}`;
  if (!plan.fits) return { word: "Sizes do not fit", size: "", problems: plan.problems.map((own) => own.message), notes: plan.notes };
  return failure
    ? { word: "Not ready to print", size: outside, problems: failure, notes: plan.notes }
    : { word: "Board fits", size: outside, problems: [], notes: plan.notes };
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
  drawPrompt(problems);
  startBuild();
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

let drawnFor = "";
new ResizeObserver(() => {
  const own = `${byId("diagram").clientWidth}/${wide.matches ? byId("diagram-panel").clientHeight : ""}`;
  if (own === drawnFor) return;
  drawnFor = own;
  drawDiagramView();
}).observe(byId("diagram-panel"));
document.fonts.ready.then(drawDiagramView);

drawForm();
update();
