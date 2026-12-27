// formats with a tested subset. Each family has a module of its own, which loads when a file or an output needs it
const byId = id => document.getElementById(id);
const families = [{
  module: "parasolid",
  // the endings of the files that it reads, and the formats that they become
  reads: { xt: ["x_t", "xt"], xb: ["x_b", "xb"] },
  targets: ["step", "glb", "stl"],
  // what it writes from STEP, with the ending that other programs expect
  writes: { xt: "x_t", xb: "x_b" },
}];
const schemas = [["13006", "13006 (names in any language)"], ["12006", "12006 (older, ASCII names)"]];
const reader = source => families.find(f => source in f.reads);
const writer = (source, target) => source === "step" ? families.find(f => target in f.writes) : undefined;
const ending = target => families.find(f => target in f.writes)?.writes[target];

/** The format that the ending of a file name stands for */
export function sourceOf(extension) {
  for (const { reads } of families) {
    const found = Object.keys(reads).find(source => reads[source].includes(extension));
    if (found) return found;
  }
}

/** Whether only an experimental module reads this format */
export const isSource = format => !!reader(format);

/** What such a file can become */
export const pair = source => ({ source, targets: reader(source).targets });

/** The module for a job, or for a look at a file before there is a target */
export const moduleFor = (source, target) => (reader(source) ?? writer(source, target))?.module ?? "wasm";

/** Splits the outputs in two groups, so nobody takes one kind for the other */
export function offer(source) {
  const select = byId("target");
  const chosen = select.value;
  // these files name their own unit
  if (isSource(source)) byId("units").hidden = true;
  const extra = source === "step" ? families.flatMap(f => Object.keys(f.writes)) : [];
  if (!extra.length) return;
  function group(label, options) {
    const made = document.createElement("optgroup");
    made.label = label;
    made.append(...options);
    return made;
  }
  select.replaceChildren(group("Standard formats", [...select.options]),
    group("Experimental (tested subset)", extra.map(t => new Option(t.toUpperCase(), t))));
  // a move of the options can change which one is selected
  select.value = chosen;
}

/** The target of a job, or none if the standard one is right */
export function target(format) {
  const hasSchema = !!ending(format);
  byId("schemas").hidden = !hasSchema;
  return hasSchema ? { format, schema: byId("schema").value } : null;
}

/** The format of the preview. The viewer cannot draw STEP, XT or XB, so the converter sends a GLB */
export const shownAs = format => format === "step" || ending(format) ? "glb" : format;

/** The output name with the ending that other programs expect. No command line makes these files */
export function local(source, { format }, made) {
  if (moduleFor(source, format) === "wasm") return made;
  const end = ending(format);
  return { output: end ? made.output.replace(/\.[^.]*$/, "." + end) : made.output, command: null };
}

/** Shows the limits beside a plan or a report, in the words of the module that made it */
export function note(formats, source, target) {
  const format = moduleFor(source, target) !== "wasm" &&
    formats.find(f => f.source === source && (!target || f.targets.includes(target)));
  byId("experimental-note").hidden = !format;
  if (!format) return;
  byId("experimental-disclaimer").textContent = format.disclaimer;
  byId("experimental-omissions").replaceChildren(...format.omissions.map(item => {
    const line = document.createElement("li");
    line.textContent = item;
    return line;
  }));
}

byId("schema").replaceChildren(...schemas.map(([value, label]) => new Option(label, value)));
