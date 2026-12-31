import { byId, createGenerator, redrawWithRoom, setText, wide } from "../generator.js";
import { readChecks } from "./checks.js";
import {
  DRILLS, FIELDS, PULLS, entryText, keepLength, lengthText, mm, parseConfig, rangeText, readLength, sizeText, spacingEntry, startForm, typedEntry, units,
} from "./config.js";
import { drawDiagram } from "./diagram.js";
import { fcadSource } from "./fcad.js";
import { fileName, planGuide } from "./guide.js";
import { drawLabel } from "./label.js";
import { agentPrompt } from "./prompt.js";



const form = startForm();
const defaultSource = fcadSource(planGuide(parseConfig(form).config));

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

/* ---- the build */

/** The sizes of the form, or null while `inputProblems` has a reason why there are none */
let plan = null;
let inputProblems = [];

const generator = createGenerator({
  name: "pull-drill-guide",
  drawing: "plan",
  blocked: {
    view: "The 3D view appears when the sizes work.",
    checks: "The checks run when the sizes work.",
    code: "the code appears when the sizes work",
  },
  staleLabel: (kind) => (kind === "failed" ? "Last model that passed its checks" : "Last guide that fits"),
  outcome,
  readChecks: (summary, own) => readChecks(summary, own, form.unit),
  checkOrder: ["facts", "parts"],
  fileName,
  errorText: (message) => (/too long/.test(message)
    ? "The guide took too long to build. Try again."
    : "The guide could not be built. Check your connection, then try again or reload the page."),
  onRefused: (problems, own) => setText(byId("prompt"), agentPrompt(form, own, null, problems)),
  retry: startBuild,
});

/** Builds the guide that is on screen */
function startBuild() {
  if (!plan || plan.placement === "none") {
    setText(byId("prompt"), agentPrompt(form, plan, null, outcome(null).problems));
    generator.start(null);
    return;
  }
  const source = fcadSource(plan);
  const isDefault = form.unit === "mm" && form.pull !== "custom" && !form.isDrillCustom && source === defaultSource;
  setText(byId("prompt"), agentPrompt(form, plan, isDefault ? null : source, []));
  const side = Number(mm(plan.bed));
  generator.start({ plan, source, bedMm: [side, side, side] });
}

/* ---- results */

/** The headline, from the input, then the bed, then the build */
function outcome(failure) {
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
  if (failure) return { word: "Not ready to print", size, problems: failure, notes };
  return { word: `Fits a ${bedName}${placement === "diagonal" ? " diagonally" : ""}`, size, problems: [], notes };
}

function drawPlan() {
  const { clientWidth: width } = byId("plan");
  if (!plan || width === 0) return;
  const height = wide.matches ? byId("plan").clientHeight : 520;
  drawDiagram(byId("plan"), plan, form.unit, { width, height });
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

redrawWithRoom(byId("plan"), drawPlan);

drawForm();
update();
