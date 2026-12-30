/** Lengths inside of a config and a plan are whole hundredths of a millimeter, so sums stay exact */
const UNITS_PER_MM = 100;
const MM_PER_INCH = 25.4;

export const units = (mm) => Math.round(mm * UNITS_PER_MM);
const fromInches = (inches) => units(inches * MM_PER_INCH);

/** A length for a file name or a .fcad literal, such as `38.1` */
export const mm = (length) => String(Math.round(length) / UNITS_PER_MM);

const decimals = (value, digits) => String(Number(value.toFixed(digits)));
const inches = (length) => decimals(length / UNITS_PER_MM / MM_PER_INCH, 3);

/** `1-1/2` for a length that is a whole number of 1/64 inch, or null */
function inchFraction(length) {
  const parts = Math.round((length / UNITS_PER_MM / MM_PER_INCH) * 64);
  if (parts === 0 || fromInches(parts / 64) !== Math.round(length)) return null;
  const whole = Math.floor(parts / 64);
  let [top, bottom] = [parts % 64, 64];
  if (top === 0) return String(whole);
  while (top % 2 === 0) [top, bottom] = [top / 2, bottom / 2];
  return whole > 0 ? `${whole}-${top}/${bottom}` : `${top}/${bottom}`;
}

const sizeIn = { mm, in: (length) => inchFraction(length) ?? inches(length) };

/** The number alone, such as `38` or `1.496` */
export const sizeText = (length, unit) => (unit === "mm" ? mm(length) : inches(length));

/** A length as a person reads it, such as `38 mm` or `1-1/2 in` */
export const lengthText = (length, unit) => `${sizeIn[unit](length)} ${unit}`;

/** The start values are round numbers in either unit. A field that nobody edited follows the unit */
export const FIELDS = {
  spacing: { id: "spacing", label: "Hole spacing", min: 24, max: 224, start: { mm: "76.2", in: "3" } },
  offset: { id: "offset", label: "Edge offset", min: 15, max: 120, start: { mm: "38", in: "1-1/2" } },
  drill: { id: "drill", label: "Drill bit", min: 3, max: 10, start: { mm: "5", in: "3/16" } },
  thickness: { id: "thickness", label: "Guide thickness", min: 6, max: 20, start: { mm: "10", in: "0.4" } },
  lipDepth: { id: "lip-depth", label: "Lip depth", min: 6, max: 30, start: { mm: "14", in: "0.55" } },
  lipThickness: { id: "lip-thickness", label: "Lip thickness", min: 3, max: 8, start: { mm: "4", in: "0.16" } },
};

/** `label` is what the button shows, and `name` is what a screen reader says */
export const PULLS = [
  { id: "knob", label: { mm: "Knob", in: "Knob" }, name: { mm: "Knob, 1 hole", in: "Knob, 1 hole" } },
  ...[[64, "2-1/2"], [96, "3-3/4"], [128, "5"], [160, "6-5/16"], [192, "7-9/16"]].map(([size, trade]) => ({
    id: String(size),
    spacing: units(size),
    label: { mm: String(size), in: trade },
    name: { mm: `${size} mm`, in: `${trade} in, ${size} mm pull` },
  })),
  { id: "custom", label: { mm: "Custom", in: "Custom" }, name: { mm: "Custom", in: "Custom" } },
];
const DEFAULT_PULL = "96";

export const DRILLS = { mm: ["4", "4.5", "5", "5.5", "6"], in: ["5/32", "11/64", "3/16", "7/32", "1/4"] };

export const BEDS = [
  { id: "256", side: units(256) },
  { id: "180", side: units(180) },
];

/* An entry is what a field holds:
 *   start  nobody edited it, so it has the start value of the unit
 *   typed  the text as typed
 *   size   an exact length, from a button or from a change of the unit */
export const START = { kind: "start" };

/** Reads `38`, `1.5`, `1-1/2`, `3/16 in` or `38 mm`. Gives null for anything else */
export function readLength(text, unit) {
  const found = /^(?:(\d+)(?:\s+|\s*-\s*))?(\d+)\s*\/\s*(\d+)\s*(mm|in|")?$|^(\d+(?:[.,]\d*)?|[.,]\d+)\s*(mm|in|")?$/i.exec(text.trim());
  if (!found) return null;
  const [, whole, top, bottom, fractionUnit, plain, plainUnit] = found;
  const value = plain === undefined ? Number(whole ?? 0) + Number(top) / Number(bottom) : Number(plain.replace(",", "."));
  if (!Number.isFinite(value)) return null;
  const isMetric = (fractionUnit ?? plainUnit ?? unit).toLowerCase() === "mm";
  return isMetric ? units(value) : fromInches(value);
}

export function entryLength(entry, field, unit) {
  if (entry.kind === "size") return entry.length;
  return readLength(entry.kind === "start" ? field.start[unit] : entry.text, unit);
}

export function entryText(entry, field, unit) {
  if (entry.kind === "start") return field.start[unit];
  return entry.kind === "typed" ? entry.text : sizeIn[unit](entry.length);
}

/** The same length for the other unit. Text that is no length stays as typed */
export function keepLength(entry, unit) {
  if (entry.kind !== "typed") return entry;
  const length = readLength(entry.text, unit);
  return length === null ? entry : { kind: "size", length };
}

/** The range of a field, rounded so that both ends are allowed */
export function rangeText({ min, max }, unit) {
  if (unit === "mm") return `${min} to ${max} mm`;
  const [least, most] = [Math.ceil((min / MM_PER_INCH) * 100) / 100, Math.floor((max / MM_PER_INCH) * 100) / 100];
  return `${least} to ${most} in`;
}

const START_FORM = {
  unit: "mm",
  pull: DEFAULT_PULL,
  spacing: START,
  offset: START,
  drill: START,
  isDrillCustom: false,
  thickness: START,
  lipDepth: START,
  lipThickness: START,
  hasNotch: true,
  bed: BEDS[0].id,
};
export const startForm = () => ({ ...START_FORM });

/**
 * Turns the form into a config with lengths in hundredths of a millimeter.
 * Gives `{ ok: true, config }`, or `{ ok: false, problems }` with a field and a message for each
 */
export function parseConfig(form) {
  const { unit } = form;
  const problems = [];
  const read = (key) => {
    const field = FIELDS[key];
    const length = entryLength(form[key], field, unit);
    if (length === null) {
      problems.push({ field: field.id, message: `${field.label} needs a size, such as ${field.start[unit]} ${unit}.` });
    } else if (length < units(field.min) || length > units(field.max)) {
      problems.push({ field: field.id, message: `${field.label} is ${lengthText(length, unit)}. It can be ${rangeText(field, unit)}.` });
    }
    return length;
  };
  const preset = PULLS.find((own) => own.id === form.pull);
  const pull = preset.id === "knob"
    ? { kind: "knob" }
    : { kind: "bar", spacing: preset.spacing ?? read("spacing") };
  const config = {
    pull,
    offset: read("offset"),
    drill: read("drill"),
    thickness: read("thickness"),
    lipDepth: read("lipDepth"),
    lipThickness: read("lipThickness"),
    hasNotch: form.hasNotch,
    bed: BEDS.find((own) => own.id === form.bed).side,
  };
  return problems.length > 0 ? { ok: false, problems } : { ok: true, config };
}
