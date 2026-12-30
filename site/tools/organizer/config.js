/** Lengths inside of a config and a plan are whole hundredths of a millimeter, so sums stay exact */
export const UNITS_PER_MM = 100;

export const units = (mm) => Math.round(mm * UNITS_PER_MM);

/** A length for a person or a .fcad literal, such as `41.5` */
export const mm = (length) => String(Math.round(length) / UNITS_PER_MM);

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
  quantity: { min: 1, max: 99 },
};
export const MAX_ROWS = 24;
export const MAX_OBJECTS = 120;
const MAX_NAME_LENGTH = 32;

const object = (name, length, width, height, quantity, canTurn = true) =>
  ({ name, length, width, height, quantity, canTurn });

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

const problem = (field, message) => ({ field, message });

function readNumber(raw) {
  if (typeof raw === "number") return raw;
  const text = String(raw ?? "").trim().replace(",", ".");
  return text === "" ? NaN : Number(text);
}

function readLength(raw, { min, max }, field, label, problems) {
  const value = readNumber(raw);
  if (!Number.isFinite(value)) {
    problems.push(problem(field, `${label} needs a number in millimeters.`));
    return 0;
  }
  if (value < min || value > max) {
    const far = value < min ? `${mm(units(min - value))} mm below` : `${mm(units(value - max))} mm above`;
    problems.push(problem(field, `${label} is ${mm(units(value))} mm, ${far} the ${min} to ${max} mm range.`));
    return 0;
  }
  return units(value);
}

function readQuantity(raw, field, label, problems) {
  const value = readNumber(raw);
  const { min, max } = LIMITS.quantity;
  if (!Number.isInteger(value) || value < min || value > max) {
    problems.push(problem(field, `${label} needs a whole number from ${min} to ${max}.`));
    return 0;
  }
  return value;
}

/** Keeps what prints on one line, so a name can stand in a label and in a comment of the .fcad file */
export function cleanName(raw, fallback) {
  const text = String(raw ?? "").replace(/[^\p{L}\p{M}\p{N}\p{P}\p{S} ]/gu, " ").replace(/\s+/g, " ").trim();
  return [...text].slice(0, MAX_NAME_LENGTH).join("").trim() || fallback;
}

function readBed(raw, problems) {
  const known = BEDS.find((bed) => bed.id === raw.id);
  if (known) {
    return { label: known.label, width: units(known.width), depth: units(known.depth), height: units(known.height) };
  }
  const side = (key, label) => readLength(raw[key], LIMITS.bedSide, `bed-${key}`, label, problems);
  return {
    label: "Custom printer",
    width: side("width", "Bed width"),
    depth: side("depth", "Bed depth"),
    height: side("height", "Print height"),
  };
}

function readObject(raw, index, problems) {
  const name = cleanName(raw.name, `Object ${index + 1}`);
  const at = (key) => `object-${raw.id}-${key}`;
  return {
    id: raw.id,
    index,
    name,
    length: readLength(raw.length, LIMITS.objectSide, at("length"), `${name}: length`, problems),
    width: readLength(raw.width, LIMITS.objectSide, at("width"), `${name}: width`, problems),
    height: readLength(raw.height, LIMITS.objectHeight, at("height"), `${name}: height`, problems),
    quantity: readQuantity(raw.quantity, at("quantity"), `${name}: quantity`, problems),
    canTurn: Boolean(raw.canTurn),
  };
}

/**
 * Turns the text of the form into a config with lengths in hundredths of a millimeter.
 * Gives `{ ok: true, config }`, or `{ ok: false, problems }` with a field and a message for each
 */
export function parseConfig(raw) {
  const problems = [];
  const side = (key, label) => readLength(raw.drawer[key], LIMITS.drawerSide, `drawer-${key}`, label, problems);
  const drawer = {
    width: side("width", "Drawer width"),
    depth: side("depth", "Drawer depth"),
    height: readLength(raw.drawer.height, LIMITS.drawerHeight, "drawer-height", "Drawer height", problems),
  };
  const tray = (key, label) => readLength(raw.tray[key], LIMITS[key], `tray-${key}`, label, problems);
  const wall = tray("wall", "Wall thickness");
  const floor = tray("floor", "Floor thickness");
  const clearance = tray("clearance", "Clearance");
  const height = raw.tray.heightMode === "custom"
    ? { kind: "custom", value: readLength(raw.tray.height, LIMITS.trayHeight, "tray-height", "Tray height", problems) }
    : { kind: "auto" };
  const bed = readBed(raw.bed, problems);
  const objects = raw.objects.map((row, index) => readObject(row, index, problems));
  const count = objects.reduce((sum, row) => sum + row.quantity, 0);

  if (objects.length === 0) problems.push(problem("objects", "Add at least one object."));
  if (count > MAX_OBJECTS) {
    problems.push(problem("objects", `The list has ${count} objects, ${count - MAX_OBJECTS} more than the limit of ${MAX_OBJECTS}.`));
  }
  if (problems.length > 0) return { ok: false, problems };
  return {
    ok: true,
    config: { drawer, wall, floor, clearance, height, bed, objects, mode: raw.mode === "grid" ? "grid" : "exact" },
  };
}
