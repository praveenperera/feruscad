import { noArrangement } from "./arrangement.js";

/** Lengths inside of a config and a plan are whole hundredths of a millimeter, so sums stay exact */
export const UNITS_PER_MM = 100;

export const units = (mm) => Math.round(mm * UNITS_PER_MM);

/** A length for a person or a .fcad literal, such as `41.5` */
export const mm = (length) => String(Math.round(length) / UNITS_PER_MM);

const MM_PER_INCH = 25.4;
const PER_INCH = UNITS_PER_MM * MM_PER_INCH;
const FINEST_FRACTION = 32;
const fromInches = (value) => Math.round(value * PER_INCH);

/** Tiny lengths, such as a wall, need one more digit of an inch */
const inchStep = (length) => (Math.abs(length) < PER_INCH ? 1000 : 100);
const inches = (length, round = Math.round) => {
  const step = inchStep(length);
  // without the correction, 101.6 mm rounds up to 4.01 in
  return String(round(Number(((length / PER_INCH) * step).toFixed(6))) / step);
};

/** `12 1/2` for a length that is a whole number of 1/32 inch, or null */
function inchFraction(length) {
  const parts = Math.round((length / PER_INCH) * FINEST_FRACTION);
  if (parts <= 0 || fromInches(parts / FINEST_FRACTION) !== length) return null;
  const whole = Math.floor(parts / FINEST_FRACTION);
  let [top, bottom] = [parts % FINEST_FRACTION, FINEST_FRACTION];
  if (top === 0) return String(whole);
  while (top % 2 === 0) [top, bottom] = [top / 2, bottom / 2];
  return whole > 0 ? `${whole} ${top}/${bottom}` : `${top}/${bottom}`;
}

const ENTRY_DIGITS = [3, 4];

/** The fewest decimals that read back as the same length, so a size at the edge of its range stays inside of it */
function exactInches(length) {
  const texts = ENTRY_DIGITS.map((digits) => String(Number((length / PER_INCH).toFixed(digits))));
  return texts.find((text) => fromInches(Number(text)) === length) ?? texts.at(-1);
}

const UNITS = {
  mm: {
    number: mm,
    atLeast: mm,
    entry: mm,
    area: (value) => `${Math.round(value / units(10) ** 2)} cm²`,
    range: ({ min, max }) => `${min} to ${max}`,
    needs: "a number in millimeters",
  },
  in: {
    number: (length) => inches(length),
    atLeast: (length) => inches(length, Math.ceil),
    entry: (length) => inchFraction(length) ?? exactInches(length),
    area: (value) => `${Math.round(value / PER_INCH ** 2)} in²`,
    range: ({ min, max }) => `${inches(units(min), Math.ceil)} to ${inches(units(max), Math.floor)}`,
    needs: "a number in inches, such as 12 1/2",
  },
};
export const isUnit = (unit) => Object.hasOwn(UNITS, unit);

/** Writes lengths for people, in the unit that they chose. `atLeast` never rounds down */
export function measure(unit) {
  const { number, atLeast, area } = UNITS[unit];
  return {
    number,
    area,
    length: (length) => `${number(length)} ${unit}`,
    size: (...sides) => `${sides.map((side) => number(side)).join(" × ")} ${unit}`,
    atLeast: (length) => `${atLeast(length)} ${unit}`,
  };
}

const LENGTH_TEXT = /^(?:(?:(\d{1,6})(?:\s+|\s*-\s*))?(\d{1,6})\s*\/\s*(\d{1,6})|(-?(?:\d{1,6}(?:[.,]\d{0,6})?|[.,]\d{1,6})))\s*(mm|in|")?$/i;

/** Reads `38`, `1.5`, `12 1/2`, `3/16 in` or `38 mm` as a length. Gives null for anything else */
export function readLengthText(text, unit) {
  const found = LENGTH_TEXT.exec(text.trim());
  if (!found) return null;
  const [, whole, top, bottom, plain, ownUnit] = found;
  const value = plain === undefined ? Number(whole ?? 0) + Number(top) / Number(bottom) : Number(plain.replace(",", "."));
  if (!Number.isFinite(value)) return null;
  return (ownUnit ?? unit).toLowerCase() === "mm" ? units(value) : fromInches(value);
}

/* A length in the form is a number of exact millimeters, or the text that somebody typed in the unit of the form.
 * So a value that nobody touched stays exact when the unit changes */

export function entryLength(entry, unit) {
  return typeof entry === "number" ? units(entry) : readLengthText(entry, unit);
}

export const entryText = (entry, unit) => (typeof entry === "number" ? UNITS[unit].entry(units(entry)) : entry);

/** The entry without its unit. Text that is no length stays as typed */
export function exactEntry(entry, unit) {
  const length = entryLength(entry, unit);
  return length === null ? entry : length / UNITS_PER_MM;
}

export const DRAWER_FIELDS = ["width", "depth", "height"];
export const TRAY_FIELDS = ["wall", "floor", "clearance", "height"];
export const OBJECT_FIELDS = ["length", "width", "height", "pocketDepth"];

const mapFields = (group, fields, change) => ({ ...group, ...Object.fromEntries(fields.map((key) => [key, change(group[key])])) });

/** The same sizes for a form in the other unit */
export function inUnit(form, unit) {
  const exact = (entry) => exactEntry(entry, form.unit);
  return {
    ...form,
    unit,
    drawer: mapFields(form.drawer, DRAWER_FIELDS, exact),
    tray: mapFields(form.tray, TRAY_FIELDS, exact),
    bed: mapFields(form.bed, DRAWER_FIELDS, exact),
    objects: form.objects.map((row) => mapFields(row, OBJECT_FIELDS, exact)),
  };
}

export const BEDS = [
  { id: "a1-mini", label: "Bambu Lab A1 Mini", width: 180, depth: 180, height: 180 },
  { id: "ender-3", label: "Creality Ender 3", width: 220, depth: 220, height: 250 },
  { id: "mk4s", label: "Prusa MK4S", width: 250, depth: 210, height: 220 },
  { id: "x1c", label: "Bambu Lab X1C, P1S or A1", width: 256, depth: 256, height: 256 },
  { id: "large-300", label: "Large 300 mm printer", width: 300, depth: 300, height: 300 },
];
export const DEFAULT_BED_ID = "x1c";
export const CUSTOM_BED_ID = "custom";

export const LIMITS = {
  drawerSide: { min: 40, max: 1200 },
  drawerHeight: { min: 10, max: 400 },
  wall: { min: 0.8, max: 6 },
  floor: { min: 0.6, max: 6 },
  clearance: { min: 0.4, max: 20 },
  trayHeight: { min: 5, max: 400 },
  bedSide: { min: 100, max: 1000 },
  objectSide: { min: 1, max: 1200 },
  objectHeight: { min: 1, max: 400 },
  pocketDepth: { min: 1, max: 400 },
  quantity: { min: 1, max: 99 },
};
export const MAX_ROWS = 24;
export const MAX_OBJECTS = 120;
export const MAX_NAME_LENGTH = 32;

/** An empty `pocketDepth` reaches down to the floor of the tray */
const object = (name, length, width, height, quantity) =>
  ({ name, length, width, height, quantity, canTurn: true, pocketDepth: "", hasScoop: false });

const TRAY = { wall: 1.6, floor: 1.6, clearance: 2, heightMode: "auto", height: 40 };

/** `label` is what the button shows, and `name` is what a screen reader says */
export const PRESETS = [
  {
    id: "desk",
    label: "Desk",
    name: "Desk drawer",
    drawer: { width: 250, depth: 230, height: 50 },
    tray: TRAY,
    mode: "exact",
    objects: [
      object("Pens and pencils", 180, 60, 20, 1),
      object("Scissors", 170, 65, 15, 1),
      object("Sticky notes", 76, 76, 25, 2),
      object("Paper clips", 45, 35, 25, 2),
      object("USB drives", 60, 20, 10, 3),
    ],
  },
  {
    id: "hardware",
    label: "Hardware",
    name: "Hardware & tools",
    drawer: { width: 340, depth: 260, height: 60 },
    tray: TRAY,
    mode: "grid",
    objects: [
      object("Screwdrivers", 200, 70, 30, 1),
      object("Tape measure", 75, 70, 40, 1),
      object("Pliers", 160, 55, 25, 1),
      object("Screw boxes", 60, 35, 30, 4),
      object("Drill bits", 110, 30, 15, 2),
      object("Hex keys", 90, 30, 15, 1),
    ],
  },
  {
    id: "batteries",
    label: "Batteries",
    name: "Batteries & cables",
    drawer: { width: 250, depth: 240, height: 45 },
    tray: { ...TRAY, clearance: 1 },
    mode: "exact",
    objects: [
      object("AA battery", 50.5, 14.5, 14.5, 8),
      object("AAA battery", 44.5, 10.5, 10.5, 8),
      object("9V battery", 48.5, 26.5, 17.5, 2),
      object("Cable coil", 80, 80, 25, 2),
      object("Power bank", 140, 70, 16, 1),
    ],
  },
  {
    id: "kitchen",
    label: "Kitchen",
    name: "Kitchen utensils",
    drawer: { width: 460, depth: 330, height: 65 },
    tray: { ...TRAY, wall: 2, clearance: 4 },
    mode: "exact",
    objects: [
      object("Forks", 205, 60, 45, 1),
      object("Knives", 235, 55, 40, 1),
      object("Spoons", 200, 65, 45, 1),
      object("Teaspoons", 145, 55, 40, 1),
      object("Peelers", 175, 70, 30, 1),
      object("Measuring spoons", 150, 60, 35, 1),
      object("Bag clips", 110, 40, 30, 3),
      object("Bottle opener", 130, 45, 20, 1),
    ],
  },
];

/** What a new row holds, in millimeters: round numbers in either unit */
const NEW_SIZES = { mm: [60, 40, 20], in: [63.5, 38.1, 19.05] };
export const newObject = (unit) => object("", ...NEW_SIZES[unit], 1);

const START_BED = { id: DEFAULT_BED_ID, width: 256, depth: 256, height: 256 };

/** The unit, the printer and the empty trays are the choice of a person, and stay when they pick a preset */
export function formFor(preset, { unit = "mm", bed = START_BED, skipEmpty = true } = {}) {
  return {
    unit,
    drawer: { ...preset.drawer },
    tray: { ...preset.tray },
    mode: preset.mode,
    skipEmpty,
    bed: { ...bed },
    objects: preset.objects.map((row) => ({ ...row })),
    arranged: noArrangement(),
  };
}

const problem = (field, message) => ({ field, message });

/** Reads the lengths of one form, and collects what is wrong with them */
function lengthReader(unit, problems) {
  const { length: inWords } = measure(unit);
  const { range, needs } = UNITS[unit];
  return (raw, limits, field, label) => {
    const value = entryLength(raw, unit);
    if (value === null) {
      problems.push(problem(field, `${label} needs ${needs}.`));
      return 0;
    }
    const [min, max] = [units(limits.min), units(limits.max)];
    if (value < min || value > max) {
      const far = value < min ? `${inWords(min - value)} below` : `${inWords(value - max)} above`;
      problems.push(problem(field, `${label} is ${inWords(value)}, ${far} the ${range(limits)} ${unit} range.`));
      return 0;
    }
    return value;
  };
}

/** The whole number that a field holds, or null */
export function readCount(raw) {
  const text = String(raw).trim();
  return /^\d{1,6}$/.test(text) ? Number(text) : null;
}

function readQuantity(raw, field, label, problems) {
  const value = readCount(raw);
  const { min, max } = LIMITS.quantity;
  if (value === null || value < min || value > max) {
    problems.push(problem(field, `${label} needs a whole number from ${min} to ${max}.`));
    return 0;
  }
  return value;
}

/** Keeps what prints on one line, so typed text can stand in a label, a comment of the .fcad file or a prompt */
export const printable = (raw) => String(raw).replace(/[^\p{L}\p{M}\p{N}\p{P}\p{S} ]/gu, " ").replace(/ +/g, " ").trim();

export function cleanName(raw, fallback) {
  return [...printable(raw ?? "")].slice(0, MAX_NAME_LENGTH).join("").trim() || fallback;
}

function readBed(raw, readLength) {
  const known = BEDS.find((bed) => bed.id === raw.id);
  if (known) {
    return { label: known.label, width: units(known.width), depth: units(known.depth), height: units(known.height) };
  }
  const side = (key, label) => readLength(raw[key], LIMITS.bedSide, `bed-${key}`, label);
  return {
    label: "Custom printer",
    width: side("width", "Bed width"),
    depth: side("depth", "Bed depth"),
    height: side("height", "Print height"),
  };
}

const isBlank = (entry) => typeof entry === "string" && entry.trim() === "";

function readObject(raw, index, readLength, problems) {
  const name = cleanName(raw.name, `Object ${index + 1}`);
  const at = (key) => `object-${raw.id}-${key}`;
  return {
    id: raw.id,
    index,
    name,
    length: readLength(raw.length, LIMITS.objectSide, at("length"), `${name}: length`),
    width: readLength(raw.width, LIMITS.objectSide, at("width"), `${name}: width`),
    height: readLength(raw.height, LIMITS.objectHeight, at("height"), `${name}: height`),
    quantity: readQuantity(raw.quantity, at("quantity"), `${name}: quantity`, problems),
    canTurn: raw.canTurn,
    /** Below the rim, or null for a pocket down to the floor */
    pocketDepth: isBlank(raw.pocketDepth) ? null : readLength(raw.pocketDepth, LIMITS.pocketDepth, at("pocketDepth"), `${name}: pocket depth`),
    hasScoop: raw.hasScoop,
  };
}

/**
 * Turns the form into a config with lengths in hundredths of a millimeter.
 * Gives `{ ok: true, config }`, or `{ ok: false, problems }` with a field and a message for each
 */
export function parseConfig(raw) {
  const problems = [];
  const { unit, mode, skipEmpty } = raw;
  const readLength = lengthReader(unit, problems);
  const side = (key, label) => readLength(raw.drawer[key], LIMITS.drawerSide, `drawer-${key}`, label);
  const drawer = {
    width: side("width", "Drawer width"),
    depth: side("depth", "Drawer depth"),
    height: readLength(raw.drawer.height, LIMITS.drawerHeight, "drawer-height", "Drawer height"),
  };
  const tray = (key, label) => readLength(raw.tray[key], LIMITS[key], `tray-${key}`, label);
  const wall = tray("wall", "Wall thickness");
  const floor = tray("floor", "Floor thickness");
  const clearance = tray("clearance", "Clearance");
  const height = raw.tray.heightMode === "custom"
    ? { kind: "custom", value: readLength(raw.tray.height, LIMITS.trayHeight, "tray-height", "Tray height") }
    : { kind: "auto" };
  const bed = readBed(raw.bed, readLength);
  const objects = raw.objects.map((row, index) => readObject(row, index, readLength, problems));
  const count = objects.reduce((sum, row) => sum + row.quantity, 0);

  if (objects.length === 0) problems.push(problem("objects", "Add at least one object."));
  if (count > MAX_OBJECTS) {
    problems.push(problem("objects", `The list has ${count} objects, ${count - MAX_OBJECTS} more than the limit of ${MAX_OBJECTS}.`));
  }
  if (problems.length > 0) return { ok: false, problems };
  return { ok: true, config: { unit, drawer, wall, floor, clearance, height, bed, objects, mode, skipEmpty, arrangement: raw.arranged[mode] } };
}
