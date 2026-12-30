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

export const DRILLS = { mm: ["4", "4.5", "5", "5.5", "6"], in: ["5/32", "11/64", "3/16", "7/32", "1/4"] };

export const BEDS = [
  { id: "256", side: units(256) },
  { id: "180", side: units(180) },
];

/** Reads `38`, `1.5`, `1-1/2`, `3/16 in` or `38 mm`. Gives null for anything else */
export function readLength(text, unit, signed = false) {
  const input = text.trim();
  const sign = signed && /^[+−-]/.test(input) ? input[0] : "";
  const found = /^(?:(\d+)(?:\s+|\s*-\s*))?(\d+)\s*\/\s*(\d+)\s*(mm|in|")?$|^(\d+(?:[.,]\d*)?|[.,]\d+)\s*(mm|in|")?$/i.exec(input.slice(sign.length));
  if (!found) return null;
  const [, whole, top, bottom, fractionUnit, plain, plainUnit] = found;
  const value = plain === undefined ? Number(whole ?? 0) + Number(top) / Number(bottom) : Number(plain.replace(",", "."));
  if (!Number.isFinite(value)) return null;
  const isMetric = (fractionUnit ?? plainUnit ?? unit).toLowerCase() === "mm";
  const magnitude = isMetric ? units(value) : fromInches(value);
  return sign === "-" || sign === "−" ? -magnitude : magnitude;
}

/** The same length for the other unit. Text that is no length stays as typed */
export function keepLength(entry) {
  return entry.length === null ? entry : { kind: "size", length: entry.length };
}

/** The range of a field, rounded so that both ends are allowed */
export function rangeText({ min, max }, unit) {
  if (unit === "mm") return `${min} to ${max} mm`;
  const scale = max < 1 ? 10000 : 100;
  const least = Math.ceil((min / MM_PER_INCH) * scale) / scale;
  const most = Math.floor((max / MM_PER_INCH) * scale) / scale;
  return `${least} to ${most} in`;
}

export const FIELDS = {
  spacing: { id: "spacing", label: "Hole spacing", min: 24, max: 224, start: 76.2 },
  offset: { id: "offset", label: "Edge offset", min: 15, max: 120, start: 38 },
  drill: { id: "drill", label: "Drill bit", min: 3, max: 10, start: 5 },
  thickness: { id: "thickness", label: "Guide thickness", min: 6, max: 20, start: 10 },
  lipDepth: { id: "lip-depth", label: "Lip depth", min: 6, max: 30, start: 14 },
  lipThickness: { id: "lip-thickness", label: "Lip thickness", min: 3, max: 8, start: 4 },
  sideOffset: { id: "side-offset", label: "Side offset", min: 10, max: 120, start: 32 },
  outer: { id: "outer", label: "Sleeve outer diameter", min: 6, max: 18, start: 10 },
  seatFit: { id: "seat-fit", label: "Seat adjustment", min: -0.5, max: 0.5, start: 0.2 },
  seatDepth: { id: "seat-depth", label: "Sleeve length", min: 2, max: 18, start: 5 },
};

export const PULLS = {
  mm: ["64", "96", "128", "160", "192"],
  in: ["2-1/2", "3", "4", "5", "6"],
};

const pitches = new Map(Object.entries(PULLS).flatMap(([unit, sizes]) => sizes.map((size) => [size, readLength(size, unit)])));
export const spacingEntry = (form) => pitches.has(form.pull) ? { kind: "size", length: pitches.get(form.pull) } : form.spacing;

export const typedEntry = (text, unit, field) => ({ kind: "typed", text, length: readLength(text, unit, field?.min < 0) });

export function entryText(entry, unit) {
  if (entry.kind === "typed") return entry.text;
  const text = sizeIn[unit](entry.length);
  if (unit === "mm" || readLength(text, unit, true) === entry.length) return text;
  return decimals(entry.length / UNITS_PER_MM / MM_PER_INCH, 4);
}

export function startForm() {
  return {
    ...Object.fromEntries(Object.entries(FIELDS).map(([key, field]) => [key, { kind: "size", length: units(field.start) }])),
    unit: "mm",
    pull: "96",
    isDrillCustom: false,
    corner: "none",
    mode: "plain",
    hasNotch: true,
    hasLabel: false,
    bed: BEDS[0].id,
  };
}

export const HOLE_CLEARANCE = units(0.3);

export function parseConfig(form) {
  const { unit } = form;
  const problems = [];
  const read = (key) => {
    const field = FIELDS[key];
    const { length } = form[key];
    if (length === null) {
      problems.push({ field: field.id, message: `${field.label} needs a size, such as ${lengthText(units(field.start), unit)}.` });
    } else if (length < units(field.min) || length > units(field.max)) {
      problems.push({ field: field.id, message: `${field.label} is ${lengthText(length, unit)}. It can be ${rangeText(field, unit)}.` });
    }
    return length;
  };
  const pull = form.pull === "knob" ? { kind: "knob" }
    : { kind: "bar", spacing: form.pull === "custom" ? read("spacing") : pitches.get(form.pull) };
  const config = {
    pull,
    offset: read("offset"),
    drill: read("drill"),
    thickness: read("thickness"),
    lipDepth: read("lipDepth"),
    lipThickness: read("lipThickness"),
    hasNotch: form.hasNotch,
    hasLabel: form.hasLabel,
    bed: BEDS.find((own) => own.id === form.bed).side,
    stop: form.corner === "none" ? null : {
      left: form.corner !== "right", right: form.corner !== "left", distance: read("sideOffset"),
    },
    sleeve: form.mode === "plain" ? null : { outer: read("outer"), fit: read("seatFit"), depth: read("seatDepth") },
  };
  if (problems.length) return { ok: false, problems };

  const { drill, sleeve, stop, thickness } = config;
  const hole = drill + HOLE_CLEARANCE;
  const diameter = sleeve ? sleeve.outer + sleeve.fit : hole;
  if (sleeve) {
    if (diameter < hole + units(2)) {
      problems.push({ field: "outer", message: `Use a larger sleeve. The seat needs a 1 mm shoulder around the ${lengthText(hole, unit)} hole.` });
    }
    if (sleeve.depth > thickness - units(2)) {
      problems.push({ field: "seat-depth", message: "Leave at least 2 mm under the sleeve. Shorten the sleeve or increase guide thickness." });
    }
  }
  if (stop && stop.distance < diameter / 2 + units(4)) {
    problems.push({ field: "side-offset", message: "Increase the side offset to leave 4 mm between the hole and the stop." });
  }
  return problems.length ? { ok: false, problems } : { ok: true, config: { ...config, hole, diameter } };
}
