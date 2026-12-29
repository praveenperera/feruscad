import { LEAST_BORE, LIMITS, units } from "./config.js";

export const STEEPEST = 45;
const AUTO_SLOPE = 35;
const SHORTEST_AUTO = units(15);

/** The bevels at the mouths, as shares of the wall. They are twice as long as wide */
export const LEAD_IN = 0.35;
export const EDGE_BREAK = 0.15;

/** A stop ridge has flanks of 45 degrees and a flat top */
export const RIDGE = units(2);
export const RIDGE_TOP = units(1.5);

const radians = (degrees) => (degrees * Math.PI) / 180;

function radiiOf({ fit, measured, clearance, collar }, wall, taper) {
  const tightens = (collar - 2 * LEAD_IN * wall) * Math.tan(radians(taper));
  if (fit === "over") {
    const mouth = (measured + clearance) / 2 + wall;
    return { mouth, root: mouth - tightens };
  }
  const mouth = (measured - clearance) / 2;
  return { mouth, root: mouth + tightens };
}

/** Whether the slope next to a collar leaves the hose or port room to slide on */
const slidesOn = (fit, own, other) => (fit === "over" ? own.root < other.root + RIDGE : other.root < own.root + RIDGE);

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
    [a.root, low],
    [b.root, high],
    ...bRidge,
    [b.mouth, top - 2 * Math.abs(b.bevel)],
    [b.mouth + b.bevel, top],
  ];
}

function edgesOf({ fit, mouth, root, hasRidge }, wall) {
  const [lead, small] = [LEAD_IN * wall, EDGE_BREAK * wall];
  const ridge = hasRidge ? RIDGE : 0;
  return fit === "over"
    ? { outer: { mouth, root, bevel: -small, ridge: 0 }, inner: { mouth: mouth - wall, root: root - wall, bevel: lead, ridge: -ridge } }
    : { outer: { mouth, root, bevel: -lead, ridge }, inner: { mouth: mouth - wall, root: root - wall, bevel: small, ridge: 0 } };
}

/** The adapter with end A at the bottom. The .fcad file works out the same sizes from its inputs */
export function shapeOf(config) {
  const { wall, taper, hasStops, bed } = config;
  const radii = { a: radiiOf(config.a, wall, taper), b: radiiOf(config.b, wall, taper) };
  const endOf = (key, other) => {
    const { mouth, root } = radii[key];
    const canPass = slidesOn(config[key].fit, radii[key], radii[other]);
    const own = { ...config[key], mouth, root, canPass, hasRidge: hasStops && canPass };
    return { ...own, ...edgesOf(own, wall), outerDiameter: 2 * mouth, innerDiameter: 2 * (mouth - wall) };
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
    config, a, b, wall, taper, transition, slope, isSteep, foot, head, height, width, bore, bed, outside, inside, problems,
    isTurned: b.mouth > a.mouth,
    gentlest: wholeMm(transitionFor(STEEPEST, drop, wall)),
    volume: volumeOf(outside, inside),
  };
}

function volumeOf(outside, inside) {
  const turned = (line) => line.slice(1).reduce((sum, [radius, z], at) => {
    const [last, lastZ] = line[at];
    return sum + (Math.PI / 3) * (z - lastZ) * (radius ** 2 + radius * last + last ** 2);
  }, 0);
  return turned(outside) - turned(inside);
}
