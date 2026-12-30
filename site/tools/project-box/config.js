/** Lengths inside of a config and a plan are whole hundredths of a millimeter, so sums stay exact */
export const UNITS_PER_MM = 100;
const MM_PER_INCH = 25.4;

export const units = (mm) => Math.round(mm * UNITS_PER_MM);

const trimmed = (value, digits) => String(Number(value.toFixed(digits)));

/** A length in millimeters for a .fcad literal, such as `41.5` */
export const mm = (length) => trimmed(length / UNITS_PER_MM, 2);

/** How a length reads in the unit that the form shows. `brief` is the rounded one of a label */
export const UNITS = {
  mm: { show: mm, brief: mm, parse: (value) => units(value) },
  in: {
    show: (length) => trimmed(length / UNITS_PER_MM / MM_PER_INCH, 3),
    brief: (length) => trimmed(length / UNITS_PER_MM / MM_PER_INCH, 2),
    parse: (value) => units(value * MM_PER_INCH),
  },
};

/** Every length of the form, with its limits in millimeters */
export const LENGTHS = {
  boardLength: { label: "Board length", min: 20, max: 200 },
  boardWidth: { label: "Board width", min: 20, max: 200 },
  boardThickness: { label: "Board thickness", min: 0.6, max: 3.2 },
  clearance: { label: "Side clearance", min: 0.5, max: 15 },
  headroom: { label: "Component height", min: 5, max: 80 },
  holeX: { label: "Hole spacing X", min: 6, max: 196 },
  holeY: { label: "Hole spacing Y", min: 6, max: 196 },
  offsetX: { label: "Offset X", min: -95, max: 95 },
  offsetY: { label: "Offset Y", min: -95, max: 95 },
  mountHeight: { label: "Height off the floor", min: 2, max: 20 },
  grip: { label: "Corner grip", min: 2, max: 8 },
  screw: { label: "Screw diameter", min: 1.6, max: 4 },
  wall: { label: "Wall thickness", min: 1.6, max: 4 },
  corner: { label: "Corner radius", min: 2, max: 12 },
  lip: { label: "Lid lip depth", min: 2, max: 8 },
};

/** The lengths of one opening. `above` runs from the top of the board to the bottom edge of the opening */
export const OPENING_LENGTHS = {
  width: { label: "Width", min: 4, max: 60 },
  height: { label: "Height", min: 2, max: 60 },
  diameter: { label: "Diameter", min: 2, max: 40 },
  depth: { label: "Depth", min: 3, max: 100 },
  at: { label: "Position", min: -100, max: 100 },
  above: { label: "Height above the board", min: -20, max: 80 },
};

/** `along` is the axis of the board that runs with the wall, `side` the end of the other axis where the wall stands */
export const WALLS = [
  { id: "front", name: "Front", along: "x", side: -1, positive: "to the right" },
  { id: "back", name: "Back", along: "x", side: 1, positive: "to the right" },
  { id: "left", name: "Left", along: "y", side: -1, positive: "toward the back" },
  { id: "right", name: "Right", along: "y", side: 1, positive: "toward the back" },
];

/** What each shape needs to be cut */
export const SHAPES = [
  { id: "slot", name: "Slot", lengths: ["width", "height", "at", "above"] },
  { id: "round", name: "Round hole", lengths: ["diameter", "at", "above"] },
  { id: "notch", name: "Rim notch", lengths: ["width", "depth", "at"] },
];

export const MOST_OPENINGS = 8;

export const MOUNTS = [
  { id: "centered", name: "Centered holes" },
  { id: "offset", name: "Offset holes" },
  { id: "supports", name: "No holes" },
];

export const SCREWS = [
  { id: "M2", size: 2 },
  { id: "M2.5", size: 2.5 },
  { id: "M3", size: 3 },
];
export const CUSTOM_SCREW_ID = "custom";

export const LIDS = [
  { id: "push", name: "Push-on" },
  { id: "screws", name: "Screws" },
];

/** `head` is the widest circle of a countersunk head after ISO 10642, `hole` the usual clearance hole of ISO 273 */
export const LID_SCREWS = [
  { id: "M2.5", size: 2.5, hole: 2.9, head: 5.88 },
  { id: "M3", size: 3, hole: 3.4, head: 6.72 },
];

/** A common brass insert for M2.5 and M3 is 5.7 mm long and melts into a 4 mm hole */
const INSERT = { bore: 4, length: 5.7 };
export const LID_THREADS = [
  { id: "plastic", name: "Into plastic", insert: null },
  { id: "insert", name: "Heat-set insert", insert: INSERT },
];

export const TABS = [
  { id: "none", name: "None", count: 0 },
  { id: "two", name: "2", count: 2 },
  { id: "four", name: "4", count: 4 },
];

export const TAB_SCREWS = [
  { id: "M3", hole: 3.4 },
  { id: "M4", hole: 4.5 },
  { id: "M5", hole: 5.5 },
];

/** `gap` is the room on each side that a printer without a profile gets for the fit */
export const FITS = [
  { id: "Snug", gap: 0.1, about: "The lid stays on by friction" },
  { id: "Sliding", gap: 0.2, about: "The lid lifts off easily" },
  { id: "Loose", gap: 0.3, about: "The lid drops on with some play" },
];

export const BEDS = [
  { id: "256", side: 256 },
  { id: "180", side: 180 },
];

const ENCLOSURE = { wall: 2.4, corner: 5, lip: 3.5 };
const frontNotch = (width, depth, at = 0) => ({ wall: "front", shape: "notch", lengths: { width, depth, at } });

/** Board and hole sizes of the Raspberry Pi boards come from the maker's mechanical drawings */
export const PRESETS = [
  {
    id: "proto-70",
    name: "Protoboard",
    note: "Hole spacing varies by maker. Measure yours from center to center.",
    screw: "M2.5",
    lengths: { boardLength: 70, boardWidth: 50, boardThickness: 1.6, clearance: 2, headroom: 18, holeX: 62, holeY: 42, mountHeight: 4 },
    openings: [frontNotch(10, 8)],
  },
  {
    id: "proto-80",
    name: "Protoboard",
    note: "Hole spacing varies by maker. Measure yours from center to center.",
    screw: "M2.5",
    lengths: { boardLength: 80, boardWidth: 60, boardThickness: 1.6, clearance: 2, headroom: 18, holeX: 72, holeY: 52, mountHeight: 4 },
    openings: [frontNotch(10, 8)],
  },
  {
    id: "sensor-50",
    name: "Sensor",
    note: "Hole spacing varies by maker. Measure yours from center to center.",
    screw: "M2.5",
    lengths: { boardLength: 50, boardWidth: 40, boardThickness: 1.6, clearance: 2, headroom: 15, holeX: 42, holeY: 32, mountHeight: 4 },
    openings: [frontNotch(8, 7)],
  },
  {
    id: "pi-zero",
    name: "Pi Zero",
    note: "The notch is centered on the power port. Move or widen it to reach the USB data port.",
    screw: "M2.5",
    lengths: { boardLength: 65, boardWidth: 30, boardThickness: 1.6, clearance: 2, headroom: 15, holeX: 58, holeY: 23, mountHeight: 4 },
    openings: [frontNotch(12, 20, 21.5)],
  },
  {
    id: "pi-pico",
    name: "Pi Pico",
    note: "For a Pico without header pins. The notch is centered on the USB port.",
    screw: "M2",
    lengths: { boardLength: 21, boardWidth: 51, boardThickness: 1, clearance: 2, headroom: 10, holeX: 11.4, holeY: 47, mountHeight: 4 },
    openings: [frontNotch(12, 16)],
  },
];

const entryOf = (length, unit) => ({ text: UNITS[unit].show(length), length });

function readLength(text, unit) {
  const cleaned = String(text).trim().replace(",", ".").replace(/^\u2212/, "-");
  const value = cleaned === "" ? NaN : Number(cleaned);
  return Number.isFinite(value) ? UNITS[unit].parse(value) : null;
}

const mapEntries = (entries, change) => Object.fromEntries(Object.entries(entries).map(([key, value]) => [key, change(value)]));
const entriesOf = (lengths, unit) => mapEntries(lengths, (value) => entryOf(units(value), unit));

/** Room for the plug of a USB-C cable, with its middle on a port that lies on top of the board */
const PLUG = { width: 13, height: 7, above: -1.9 };
const OPENING_START = { width: 10, height: 7, diameter: 8, depth: 8, at: 0, above: 0 };
const LEAST_ABOVE_FLOOR = 1;

/** An opening of the form. It keeps the lengths of every shape, so a change of shape and back loses nothing */
function openingOf(id, { wall, shape, lengths }, unit) {
  return { id, wall, shape, lengths: entriesOf({ ...OPENING_START, ...lengths }, unit) };
}

const nextId = (openings) => 1 + Math.max(0, ...openings.map((own) => own.id));

/**
 * The form. An entry of `lengths` has the text on screen and the length that it stands for, or null when it is no number.
 * The length outlives a change of unit, so switching back and forth never moves a size
 */
export function newForm() {
  return withPreset({
    unit: "mm",
    lengths: entriesOf({ ...ENCLOSURE, screw: 2.5, offsetX: 0, offsetY: 0, grip: 3 }, "mm"),
    openings: [],
    hasVents: true,
    fit: "Sliding",
    lid: "push",
    lidScrew: "M3",
    lidThread: "plastic",
    tabs: "none",
    tabScrew: "M4",
    bed: "256",
  }, PRESETS[0]);
}

/** Takes the board of a preset, and keeps the box, the lid and the printer */
export function withPreset(form, preset) {
  return {
    ...form,
    screw: preset.screw,
    hasMount: true,
    mount: "centered",
    lengths: { ...form.lengths, ...entriesOf(preset.lengths, form.unit) },
    openings: preset.openings.map((own, i) => openingOf(nextId(form.openings) + i, own, form.unit)),
  };
}

const typed = (lengths, key, text, unit) => ({ ...lengths, [key]: { text, length: readLength(text, unit) } });

export const withText = (form, key, text) => ({ ...form, lengths: typed(form.lengths, key, text, form.unit) });

/** Adds a slot for a USB-C plug, to a wall without openings while there is one */
export function withNewOpening(form) {
  const taken = new Set(form.openings.map((own) => own.wall));
  const wall = ["left", "right", "back", "front"].find((id) => !taken.has(id)) ?? "left";
  const { mountHeight, boardThickness } = form.lengths;
  const top = ((form.hasMount ? mountHeight.length : 0) + boardThickness.length) / UNITS_PER_MM;
  const above = Math.max(PLUG.above, LEAST_ABOVE_FLOOR - top);
  const opening = openingOf(nextId(form.openings), { wall, shape: "slot", lengths: { ...PLUG, above } }, form.unit);
  return { ...form, openings: [...form.openings, opening] };
}

export const withoutOpening = (form, id) => ({ ...form, openings: form.openings.filter((own) => own.id !== id) });

const withOpening = (form, id, change) => ({ ...form, openings: form.openings.map((own) => (own.id === id ? change(own) : own)) });
export const withOpeningChoice = (form, id, choice) => withOpening(form, id, (own) => ({ ...own, ...choice }));
export const withOpeningText = (form, id, key, text) =>
  withOpening(form, id, (own) => ({ ...own, lengths: typed(own.lengths, key, text, form.unit) }));

export function withUnit(form, unit) {
  const inUnit = (lengths) => mapEntries(lengths, (entry) => (entry.length === null ? entry : entryOf(entry.length, unit)));
  return { ...form, unit, lengths: inUnit(form.lengths), openings: form.openings.map((own) => ({ ...own, lengths: inUnit(own.lengths) })) };
}

/** The id of the input for one length of an opening, which the problems name too */
export const openingField = (id, key) => `opening-${id}-${key}`;

/** How a message names an opening. One alone needs no number */
export const openingName = (openings, at) => (openings.length === 1 ? "The opening" : `Opening ${at + 1}`);

const byChoice = (choices, id) => choices.find((own) => own.id === id);
const inUnits = (choice, ...keys) => ({ ...choice, ...Object.fromEntries(keys.map((key) => [key, units(choice[key])])) });

/** Turns the form into a config, or into problems with a field and a message for each */
export function parseConfig(form) {
  const problems = [];
  const { show } = UNITS[form.unit];
  const read = (field, { label, min, max }, { length: own }) => {
    const range = `${show(units(min))} to ${show(units(max))} ${form.unit}`;
    if (own === null) problems.push({ fields: [field], message: `${label} needs a number from ${range}.` });
    else if (own < units(min) || own > units(max)) {
      problems.push({ fields: [field], message: `${label} is ${show(own)} ${form.unit}. Enter ${range}.` });
    }
    return own ?? 0;
  };
  const length = (key) => read(key, LENGTHS[key], form.lengths[key]);
  const screwOf = () => {
    const known = byChoice(SCREWS, form.screw);
    return known ? { name: known.id, size: units(known.size) } : { name: null, size: length("screw") };
  };
  const mountOf = () => {
    if (!form.hasMount) return { kind: "loose" };
    if (form.mount === "supports") return { kind: "supports", height: length("mountHeight"), grip: length("grip") };
    const isOffset = form.mount === "offset";
    return {
      kind: "standoffs",
      isOffset,
      holeX: length("holeX"),
      holeY: length("holeY"),
      atX: isOffset ? length("offsetX") : 0,
      atY: isOffset ? length("offsetY") : 0,
      height: length("mountHeight"),
      screw: screwOf(),
    };
  };
  const openingConfig = ({ id, wall, shape, lengths }, i) => {
    const sizes = byChoice(SHAPES, shape).lengths.map((key) => {
      const { label, ...limits } = OPENING_LENGTHS[key];
      const name = form.openings.length === 1 ? label : `Opening ${i + 1}: ${label.toLowerCase()}`;
      return [key, read(openingField(id, key), { label: name, ...limits }, lengths[key])];
    });
    return { id, wall, shape, ...Object.fromEntries(sizes) };
  };
  const threadOf = ({ id, insert }) => (insert ? { kind: id, ...inUnits(insert, "bore", "length") } : { kind: id });
  const tabs = byChoice(TABS, form.tabs);
  const config = {
    board: { length: length("boardLength"), width: length("boardWidth"), thickness: length("boardThickness") },
    clearance: length("clearance"),
    headroom: length("headroom"),
    mount: mountOf(),
    openings: form.openings.map(openingConfig),
    wall: length("wall"),
    corner: length("corner"),
    lip: length("lip"),
    fit: byChoice(FITS, form.fit),
    lid: form.lid === "screws"
      ? { kind: "screws", screw: inUnits(byChoice(LID_SCREWS, form.lidScrew), "size", "hole", "head"), thread: threadOf(byChoice(LID_THREADS, form.lidThread)) }
      : { kind: "push" },
    tabs: tabs.count > 0 ? { count: tabs.count, screw: inUnits(byChoice(TAB_SCREWS, form.tabScrew), "hole") } : null,
    hasVents: form.hasVents,
    bed: units(byChoice(BEDS, form.bed).side),
  };
  return problems.length > 0 ? { ok: false, problems } : { ok: true, config };
}
