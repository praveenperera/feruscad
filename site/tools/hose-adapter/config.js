/** Lengths inside of a config and a shape are hundredths of a millimeter. Whatever a person types is a whole number of them */
export const UNITS_PER_MM = 100;
const MM_PER_INCH = 25.4;

export const units = (mm) => Math.round(mm * UNITS_PER_MM);

/** A length for a .fcad literal or a file name, such as `41.5` */
export const mm = (length) => String(Math.round(length) / UNITS_PER_MM);

/** How each unit reads and writes lengths. Four digits of an inch keep every hundredth of a millimeter */
export const LENGTH_UNITS = {
  mm: { perUnit: 1, word: "millimeters", input: (value) => String(Math.round(value * 100) / 100), shown: (value) => String(Math.round(value * 100) / 100) },
  in: { perUnit: MM_PER_INCH, word: "inches", input: (value) => String(Math.round(value * 1e4) / 1e4), shown: (value) => String(Math.round(value * 1e3) / 1e3) },
};

const inUnit = (length, unit) => length / UNITS_PER_MM / LENGTH_UNITS[unit].perUnit;
export const fieldText = (length, unit) => LENGTH_UNITS[unit].input(inUnit(length, unit));
export const numberText = (length, unit) => LENGTH_UNITS[unit].shown(inUnit(length, unit));
export const lengthText = (length, unit) => `${numberText(length, unit)} ${unit}`;

/** Each in millimeters */
export const LIMITS = {
  measured: { min: 15, max: 150 },
  clearance: { min: 0, max: 1.5 },
  collar: { min: 12, max: 60 },
  wall: { min: 1.2, max: 5 },
  transition: { min: 10, max: 120 },
};
export const LEAST_BORE = 5;
export const TAPERS = Array.from({ length: 11 }, (_, i) => i / 2);
export const RING_HEIGHT = units(12);

export const CLEARANCES = [
  { id: "snug", label: "Snug", value: 0.15 },
  { id: "sliding", label: "Sliding", value: 0.25 },
  { id: "loose", label: "Loose", value: 0.4 },
];
export const CUSTOM_CLEARANCE = "custom";

export const BEDS = [
  { id: "256", side: 256 },
  { id: "180", side: 180 },
];

/** `inches` is each size as it is sold, for the sizes that have such a name */
export const PRESETS = [
  { id: "shop-vac", name: "Shop-Vac", inches: ["2-1/2", "1-1/4"], a: { fit: "over", measured: 63.5 }, b: { fit: "inside", measured: 31.8 } },
  { id: "festool", name: "Festool", a: { fit: "over", measured: 36 }, b: { fit: "inside", measured: 27 } },
  { id: "small-vac", name: "Shop-Vac small", inches: ["1-7/8", "1-1/4"], a: { fit: "over", measured: 47.6 }, b: { fit: "inside", measured: 31.8 } },
  { id: "dust-port", name: "Dust port", inches: ["4", "2-1/2"], a: { fit: "over", measured: 100 }, b: { fit: "inside", measured: 63.5 } },
];

/** The two sizes of a preset, without the unit */
export function presetSizes({ inches, a, b }, unit) {
  if (unit === "in" && inches) return inches;
  return [a, b].map(({ measured }) => (measured / LENGTH_UNITS[unit].perUnit).toFixed(2).replace(/\.?0+$/, ""));
}

const problem = (field, message) => ({ field, message });

function readLength(raw, limit, field, label, unit, problems) {
  const text = String(raw ?? "").trim().replace(",", ".");
  const value = text === "" ? NaN : Number(text);
  if (!Number.isFinite(value)) {
    problems.push(problem(field, `${label} needs a number in ${LENGTH_UNITS[unit].word}.`));
    return 0;
  }
  const length = units(value * LENGTH_UNITS[unit].perUnit);
  const [min, max] = [units(limit.min), units(limit.max)];
  if (length < min || length > max) {
    problems.push(problem(field, `${label} is ${lengthText(length, unit)}. Use ${numberText(min, unit)} to ${lengthText(max, unit)}.`));
    return 0;
  }
  return length;
}

function readEnd(raw, key, unit, problems, rings) {
  const name = `End ${key.toUpperCase()}`;
  const preset = CLEARANCES.find((own) => own.id === raw.clearanceId);
  const taper = TAPERS.find((value) => String(value) === String(raw.taper));
  if (taper === undefined) problems.push(problem(`${key}-taper`, `${name} needs a taper from 0° to 5°.`));
  return {
    taper,
    fit: raw.fit === "inside" ? "inside" : "over",
    measured: readLength(raw.measured, LIMITS.measured, `${key}-measured`, `${name} diameter`, unit, problems),
    clearance: preset
      ? units(preset.value)
      : readLength(raw.clearance, LIMITS.clearance, `${key}-clearance`, `${name} clearance`, unit, problems),
    collar: rings ? RING_HEIGHT : readLength(raw.collar, LIMITS.collar, `${key}-collar`, `${name} collar length`, unit, problems),
  };
}

/**
 * Turns the text of the form into a config with lengths in hundredths of a millimeter.
 * Gives `{ ok: true, config }`, or `{ ok: false, problems }` with a field and a message for each
 */
export function parseConfig(raw) {
  const problems = [];
  const unit = raw.unit === "in" ? "in" : "mm";
  const rings = raw.mode === "rings";
  const a = readEnd(raw.a, "a", unit, problems, rings);
  const b = readEnd(raw.b, "b", unit, problems, rings);
  const wall = readLength(raw.wall, LIMITS.wall, "wall", "Wall thickness", unit, problems);
  const transition = !rings && raw.transitionMode === "custom"
    ? { kind: "custom", length: readLength(raw.transition, LIMITS.transition, "transition", "Transition length", unit, problems) }
    : { kind: "auto" };
  if (problems.length > 0) return { ok: false, problems };
  const common = { a, b, wall, bed: units((BEDS.find((own) => own.id === raw.bed) ?? BEDS[0]).side) };
  const config = rings
    ? { kind: "rings", ...common }
    : { kind: "adapter", ...common, transition, hasStops: Boolean(raw.hasStops) };
  return { ok: true, config };
}
