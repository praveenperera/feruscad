import { byId, createGenerator, redrawWithRoom, wide } from "../generator.js";
import { readChecks } from "./checks.js";
import { BEDS, CLEARANCES, CUSTOM_CLEARANCE, LEAST_BORE, LIMITS, PRESETS, RING_HEIGHT, RING_OFFSET, TAPERS, fieldText, lengthText, mm, numberText, parseConfig, presetSizes, units } from "./config.js";
import { drawDiagram } from "./diagram.js";
import { fcadSource } from "./fcad.js";
import { agentPrompt, modelName } from "./prompt.js";
import { STEEPEST, contactText, shapeOf } from "./shape.js";

const CUSTOM_PRESET = "custom";
const ENDS = ["a", "b"];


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

/* ---- the build */

/** The shape of the form, or null while `inputProblems` has a reason why there is none */
let shape = null;
let inputProblems = [];

const generator = createGenerator({
  name: "hose-adapter",
  drawing: "diagram",
  blocked: {
    view: "Correct the sizes to see the 3D view.",
    checks: "Correct the sizes to run the checks.",
    code: "correct the sizes to see the code",
  },
  staleLabel: (_, own) => (own.kind === "rings" ? "Last valid rings" : "Last valid adapter"),
  outcome,
  readChecks: (summary, own) => readChecks(summary, own, form.unit),
  checkOrder: ["parts", "facts"],
  fileName: modelName,
  errorText: (message) => {
    const part = form.mode === "rings" ? "The fit-test rings" : "The adapter";
    return /too long/.test(message)
      ? `${part} took too long to build. Try again.`
      : `${part} could not be built. Check your connection, then try again or reload the page.`;
  },
  onRefused: drawBlockedPrompt,
  retry: startBuild,
});

function drawBlockedPrompt(problems) {
  byId("prompt").textContent = agentPrompt(form, { kind: "blocked", problems });
}

/** Builds the shape that is on screen */
function startBuild() {
  if (!shape || shape.problems.length > 0) {
    drawBlockedPrompt(outcome(null).problems);
    generator.start(null);
    return;
  }
  const source = fcadSource(shape);
  const isDefault = source === starterSource && form.unit === defaults.unit && !form.hasStops
    && form.transitionMode === "auto" && ENDS.every((key) => form[key].clearanceId === defaults[key].clearanceId);
  byId("prompt").textContent = agentPrompt(form, isDefault ? { kind: "starter" } : { kind: "live", shape, source });
  const side = Number(mm(shape.bed));
  generator.start({ plan: shape, source, bedMm: [side, side, side] });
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
function outcome(failure) {
  const headline = (word, size, bore, problems, state) => ({ word, size, problems, state, detail: { id: "fit-bore", text: bore } });
  if (!shape) return headline("Check the sizes", "", "", inputProblems);
  const isRings = shape.kind === "rings";
  const size = isRings ? `${shape.rings.length} fit-test rings · ${shown(shape.height)} tall` : `Ø${shown(shape.width)} × ${shown(shape.height)} tall`;
  const bore = isRings ? "" : `Minimum bore ${shown(Math.max(0, shape.bore))}`;
  const [first] = shape.problems;
  if (first) return headline(PROBLEMS[first.kind].word, size, bore, shape.problems.map((own) => PROBLEMS[own.kind].message(own)));
  if (failure) return headline("Not ready to print", size, bore, failure, "blocked");
  return shape.isSteep ? headline("Needs supports", size, bore, [], "warn") : headline("Prints without supports", size, bore, []);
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
  startBuild();
}

/** A change to an end or the transition leaves the preset */
function edited() {
  edits = form;
  markPreset(CUSTOM_PRESET);
  update();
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

redrawWithRoom(byId("diagram"), drawDiagramView);

drawPresetSizes();
drawForm();
markPreset(PRESETS[0].id);
update();
