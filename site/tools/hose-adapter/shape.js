import { LEAST_BORE, LIMITS, RING_HEIGHT, RING_OFFSET, UNITS_PER_MM, lengthText, units } from "./config.js";

export const STEEPEST = 45;
export const MIN_SHOULDER_MM = 0.0001;
const AUTO_SLOPE = 35;
const SHORTEST_AUTO = units(15);

/** The bevels at the mouths, as shares of the wall. They are twice as long as wide */
export const LEAD_IN = 0.35;
export const EDGE_BREAK = 0.15;

/** A stop ridge has flanks of 45 degrees and a flat top */
export const RIDGE = units(2);
export const RIDGE_TOP = units(1.5);

const radians = (degrees) => (degrees * Math.PI) / 180;

function collarOf(end, wall) {
  const { fit, measured, clearance, collar, taper } = end;
  const lead = 2 * LEAD_IN * wall;
  const tangent = Math.tan(radians(taper));
  const tightens = (collar - lead) * tangent;
  const over = fit === "over";
  const mouth = over ? (measured + clearance) / 2 + wall : (measured - clearance) / 2;
  const root = over ? mouth - tightens : mouth + tightens;
  const seat = taper === 0 || clearance > 2 * tightens
    ? { kind: "full", depth: collar }
    : { kind: "contact", depth: lead + clearance / (2 * tangent), pastBevel: clearance / (2 * tangent) };
  return { ...end, mouth, root, seat, outerDiameter: 2 * mouth, innerDiameter: 2 * (mouth - wall) };
}

function canPassCollar({ seat, fit, root }, other) {
  if (seat.kind === "contact") return false;
  return fit === "over" ? root < other.root + RIDGE : other.root < root + RIDGE;
}

/** The shortest transition that leans by at most `degrees` */
function transitionFor(degrees, drop, wall) {
  return drop / Math.tan(radians(degrees)) + wall * Math.tan(radians(degrees / 2));
}
const wholeMm = (length) => units(Math.ceil(length / units(1) - 1e-9));

/** One side of the wall from the mouth of end A up to the mouth of end B, as distance from the axis and height */
function outline(a, b, { aCollar, bCollar, low, high, top }) {
  const aRidge = a.ridge === 0 ? [] : [
    [a.root, aCollar],
    [a.root + a.ridge, aCollar + RIDGE],
    [a.root + a.ridge, aCollar + RIDGE + RIDGE_TOP],
  ];
  const bRidge = b.ridge === 0 ? [] : [
    [b.root + b.ridge, top - bCollar - RIDGE - RIDGE_TOP],
    [b.root + b.ridge, top - bCollar - RIDGE],
    [b.root, top - bCollar],
  ];
  return [
    [a.mouth + a.bevel, 0],
    [a.mouth, 2 * Math.abs(a.bevel)],
    ...aRidge,
    ...(a.tapered && !a.ridge && low - aCollar > MIN_SHOULDER_MM * UNITS_PER_MM ? [[a.root, aCollar]] : []),
    [a.root, low],
    [b.root, high],
    ...(b.tapered && !b.ridge && top - bCollar - high > MIN_SHOULDER_MM * UNITS_PER_MM ? [[b.root, top - bCollar]] : []),
    ...bRidge,
    [b.mouth, top - 2 * Math.abs(b.bevel)],
    [b.mouth + b.bevel, top],
  ];
}

function edgesOf({ fit, mouth, root, hasRidge, taper }, wall) {
  const [lead, small] = [LEAD_IN * wall, EDGE_BREAK * wall];
  const ridge = hasRidge ? RIDGE : 0;
  return fit === "over"
    ? { outer: { mouth, root, bevel: -small, ridge: 0 }, inner: { mouth: mouth - wall, root: root - wall, tapered: taper > 0, bevel: lead, ridge: -ridge } }
    : { outer: { mouth, root, tapered: taper > 0, bevel: -lead, ridge }, inner: { mouth: mouth - wall, root: root - wall, bevel: small, ridge: 0 } };
}

/** The adapter with end A at the bottom. The .fcad file works out the same sizes from its inputs */
export function shapeOf(config) {
  if (config.kind === "rings") return ringSet(config);
  const { wall, hasStops, bed } = config;
  const collars = { a: collarOf(config.a, wall), b: collarOf(config.b, wall) };
  const endOf = (key, other) => {
    const canPass = canPassCollar(collars[key], collars[other]);
    const own = { ...collars[key], canPass, hasRidge: hasStops && canPass };
    return { ...own, ...edgesOf(own, wall) };
  };
  const [a, b] = [endOf("a", "b"), endOf("b", "a")];

  const narrowing = a.root - b.root;
  const drop = Math.abs(narrowing);
  const auto = Math.min(units(LIMITS.transition.max), Math.max(SHORTEST_AUTO, wholeMm(transitionFor(AUTO_SLOPE, drop, wall))));
  const transition = config.transition.kind === "custom" ? config.transition.length : auto;
  // the bends shift along the axis, so that the wall is as thick on the slope as on the collars
  const halfSlope = Math.atan(narrowing / (transition + Math.sqrt(transition ** 2 + drop * (drop - 2 * wall))));
  const shift = wall * Math.tan(halfSlope);
  const slope = (Math.abs(halfSlope) * 360) / Math.PI;

  const ridgeLength = 2 * RIDGE + RIDGE_TOP;
  const foot = a.collar + (a.hasRidge ? ridgeLength : 0);
  const head = foot + transition;
  const height = head + (b.hasRidge ? ridgeLength : 0) + b.collar;
  const levels = { aCollar: a.collar, bCollar: b.collar, top: height };
  const outside = outline(a.outer, b.outer, { ...levels, low: foot + Math.max(0, shift), high: head + Math.min(0, shift) });
  const inside = outline(a.inner, b.inner, { ...levels, low: foot - Math.min(0, shift), high: head - Math.max(0, shift) });
  const bore = 2 * Math.min(...inside.map(([radius]) => radius));
  const width = 2 * Math.max(...outside.map(([radius]) => radius));
  const isSteep = slope > STEEPEST + 1e-6;

  const problems = [];
  if (bore < units(LEAST_BORE)) problems.push({ kind: "bore", bore, fields: ["wall"] });
  if (height > bed) problems.push({ kind: "tall", height, bed, fields: ["a-collar", "b-collar", "transition"] });
  if (width > bed) problems.push({ kind: "wide", width, bed, fields: ["a-measured", "b-measured"] });
  return {
    kind: "adapter", config, a, b, wall, transition, slope, isSteep, foot, head, height, width, bore, bed, outside, inside, problems,
    isTurned: b.mouth > a.mouth,
    gentlest: wholeMm(transitionFor(STEEPEST, drop, wall)),
    volume: volumeOf(outside, inside),
  };
}

export function contactText({ seat }, unit) {
  if (seat.kind === "full") return "No contact within the collar";
  if (seat.pastBevel === 0) return "Contact at the end of the bevel";
  return `Contact about ${lengthText(seat.pastBevel, unit)} past the bevel`;
}

export const BAND = { start: units(1.75), pitch: units(1.7), rise: units(0.5), flat: units(0.4) };
const VARIANTS = ["tighter", "nominal", "looser"];

function ringSet(config) {
  const { wall, bed } = config;
  const a = collarOf(config.a, wall);
  const b = collarOf(config.b, wall);
  const isTurned = b.mouth > a.mouth;
  const rings = [a, b].flatMap((end, row) => VARIANTS.flatMap((variant, column) => {
    const offset = (column - 1) * RING_OFFSET;
    const clearance = end.clearance + offset;
    if (clearance < 0 || clearance > units(LIMITS.clearance.max)) return [];
    const key = row ? "b" : "a";
    const bands = row * VARIANTS.length + column + 1;
    const name = `${key}-${bands}-${variant}`;
    const { mouth, root } = collarOf({ ...end, clearance, collar: RING_HEIGHT }, wall);
    const over = end.fit === "over";
    const mating = over ? mouth - wall : mouth;
    const sign = over ? 1 : -1;
    const back = mating + sign * wall;
    const lead = LEAD_IN * wall;
    const edge = EDGE_BREAK * wall;
    const fitLine = [[mating + sign * lead, 0], [mating, 2 * lead], [over ? root - wall : root, RING_HEIGHT]];
    const backLine = [[back - sign * edge, 0], [back, 2 * edge]];
    for (let i = 0; i < bands; i++) {
      const z = BAND.start + i * BAND.pitch;
      const crest = back + sign * BAND.rise;
      backLine.push([back, z], [crest, z + BAND.rise], [crest, z + BAND.rise + BAND.flat], [back, z + 2 * BAND.rise + BAND.flat]);
    }
    backLine.push([back, RING_HEIGHT]);
    const [outside, inside] = over ? [backLine, fitLine] : [fitLine, backLine];
    return [{
      name, key, bands, variant, offset, clearance, diameter: 2 * mating, outside, inside,
      width: 2 * Math.max(...outside.map(([radius]) => radius)), volume: volumeOf(outside, inside),
      mouthDown: Boolean(row) === isTurned,
    }];
  }));
  return { kind: "rings", a, b, wall, bed, height: RING_HEIGHT, rings, problems: [] };
}

function volumeOf(outside, inside) {
  const turned = (line) => line.slice(1).reduce((sum, [radius, z], at) => {
    const [last, lastZ] = line[at];
    return sum + (Math.PI / 3) * (z - lastZ) * (radius ** 2 + radius * last + last ** 2);
  }, 0);
  return turned(outside) - turned(inside);
}
