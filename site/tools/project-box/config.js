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
  clearance: { label: "Side clearance", min: 0.5, max: 15 },
  headroom: { label: "Component height", min: 5, max: 80 },
  holeX: { label: "Hole spacing X", min: 6, max: 196 },
  holeY: { label: "Hole spacing Y", min: 6, max: 196 },
  standoff: { label: "Standoff height", min: 2, max: 20 },
  screw: { label: "Screw diameter", min: 1.6, max: 4 },
  notchWidth: { label: "Notch width", min: 4, max: 60 },
  notchDepth: { label: "Notch depth", min: 3, max: 100 },
  notchAt: { label: "Notch position", min: -100, max: 100 },
  wall: { label: "Wall thickness", min: 1.6, max: 4 },
  corner: { label: "Corner radius", min: 2, max: 12 },
  lip: { label: "Lid lip depth", min: 2, max: 8 },
};

export const SCREWS = [
  { id: "M2", size: 2 },
  { id: "M2.5", size: 2.5 },
  { id: "M3", size: 3 },
];
export const CUSTOM_SCREW_ID = "custom";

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

/** Board and hole sizes of the Raspberry Pi boards come from the maker's mechanical drawings */
export const PRESETS = [
  {
    id: "proto-70",
    name: "Protoboard",
    note: "Hole spacing varies by maker. Measure yours from center to center.",
    screw: "M2.5",
    lengths: { boardLength: 70, boardWidth: 50, clearance: 2, headroom: 18, holeX: 62, holeY: 42, standoff: 4, notchWidth: 10, notchDepth: 8, notchAt: 0 },
  },
  {
    id: "proto-80",
    name: "Protoboard",
    note: "Hole spacing varies by maker. Measure yours from center to center.",
    screw: "M2.5",
    lengths: { boardLength: 80, boardWidth: 60, clearance: 2, headroom: 18, holeX: 72, holeY: 52, standoff: 4, notchWidth: 10, notchDepth: 8, notchAt: 0 },
  },
  {
    id: "sensor-50",
    name: "Sensor",
    note: "Hole spacing varies by maker. Measure yours from center to center.",
    screw: "M2.5",
    lengths: { boardLength: 50, boardWidth: 40, clearance: 2, headroom: 15, holeX: 42, holeY: 32, standoff: 4, notchWidth: 8, notchDepth: 7, notchAt: 0 },
  },
  {
    id: "pi-zero",
    name: "Pi Zero",
    note: "The notch is centered on the power port. Move or widen it to reach the USB data port.",
    screw: "M2.5",
    lengths: { boardLength: 65, boardWidth: 30, clearance: 2, headroom: 15, holeX: 58, holeY: 23, standoff: 4, notchWidth: 12, notchDepth: 20, notchAt: 21.5 },
  },
  {
    id: "pi-pico",
    name: "Pi Pico",
    note: "For a Pico without header pins. The notch is centered on the USB port.",
    screw: "M2",
    lengths: { boardLength: 21, boardWidth: 51, clearance: 2, headroom: 10, holeX: 11.4, holeY: 47, standoff: 4, notchWidth: 12, notchDepth: 16, notchAt: 0 },
  },
];

const entryOf = (length, unit) => ({ text: UNITS[unit].show(length), length });

function readLength(text, unit) {
  const cleaned = String(text).trim().replace(",", ".");
  const value = cleaned === "" ? NaN : Number(cleaned);
  return Number.isFinite(value) ? UNITS[unit].parse(value) : null;
}

const entriesOf = (lengths, unit) =>
  Object.fromEntries(Object.entries(lengths).map(([key, value]) => [key, entryOf(units(value), unit)]));

/**
 * The form. An entry of `lengths` has the text on screen and the length that it stands for, or null when it is no number.
 * The length outlives a change of unit, so switching back and forth never moves a size
 */
export function newForm() {
  return withPreset({
    unit: "mm",
    lengths: entriesOf({ ...ENCLOSURE, screw: 2.5 }, "mm"),
    hasVents: true,
    fit: "Sliding",
    bed: "256",
  }, PRESETS[0]);
}

/** Takes the board of a preset, and keeps the box, the lid and the printer */
export function withPreset(form, preset) {
  return {
    ...form,
    screw: preset.screw,
    hasStandoffs: true,
    hasNotch: true,
    lengths: { ...form.lengths, ...entriesOf(preset.lengths, form.unit) },
  };
}

export const withText = (form, key, text) =>
  ({ ...form, lengths: { ...form.lengths, [key]: { text, length: readLength(text, form.unit) } } });

export function withUnit(form, unit) {
  const lengths = Object.fromEntries(Object.entries(form.lengths).map(([key, entry]) =>
    [key, entry.length === null ? entry : entryOf(entry.length, unit)]));
  return { ...form, unit, lengths };
}

/** Turns the form into a config, or into problems with a field and a message for each */
export function parseConfig(form) {
  const problems = [];
  const { show } = UNITS[form.unit];
  const length = (key) => {
    const { label, min, max } = LENGTHS[key];
    const own = form.lengths[key].length;
    const range = `${show(units(min))} to ${show(units(max))} ${form.unit}`;
    if (own === null) problems.push({ fields: [key], message: `${label} needs a number from ${range}.` });
    else if (own < units(min) || own > units(max)) {
      problems.push({ fields: [key], message: `${label} is ${show(own)} ${form.unit}. Enter ${range}.` });
    }
    return own ?? 0;
  };
  const screwOf = () => {
    const known = SCREWS.find((screw) => screw.id === form.screw);
    return known ? { name: known.id, size: units(known.size) } : { name: null, size: length("screw") };
  };
  const config = {
    board: { length: length("boardLength"), width: length("boardWidth") },
    clearance: length("clearance"),
    headroom: length("headroom"),
    standoffs: form.hasStandoffs
      ? { holeX: length("holeX"), holeY: length("holeY"), height: length("standoff"), screw: screwOf() }
      : null,
    notch: form.hasNotch
      ? { width: length("notchWidth"), depth: length("notchDepth"), at: length("notchAt") }
      : null,
    wall: length("wall"),
    corner: length("corner"),
    lip: length("lip"),
    fit: FITS.find((fit) => fit.id === form.fit),
    hasVents: form.hasVents,
    bed: units(BEDS.find((bed) => bed.id === form.bed).side),
  };
  return problems.length > 0 ? { ok: false, problems } : { ok: true, config };
}
