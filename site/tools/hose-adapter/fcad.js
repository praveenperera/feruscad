import { LEAST_BORE, LIMITS, mm, units } from "./config.js";
import { EDGE_BREAK, LEAD_IN, RIDGE, RIDGE_TOP, STEEPEST } from "./shape.js";

const len = (length) => `${mm(length)}mm`;
const range = ({ min, max }) => `${min}mm..=${max}mm`;

const PARTS = {
  over: { measured: "outside diameter of the port or hose", side: "slides over a port", mouth: (key) => `(${key}_measured + ${key}_clearance) / 2 + wall`, tightens: "-", outer: "edge_break", inner: "lead_in" },
  inside: { measured: "inside diameter of the hose or port", side: "slides inside a hose", mouth: (key) => `(${key}_measured - ${key}_clearance) / 2`, tightens: "+", outer: "lead_in", inner: "edge_break" },
};

function endInputs(key, end) {
  const name = `End ${key.toUpperCase()}`;
  return `/// ${name}: measured ${PARTS[end.fit].measured}
input ${key}_measured: Length = ${len(end.measured)} in ${range(LIMITS.measured)}

/// ${name}: clearance in diameter
input ${key}_clearance: Length = ${len(end.clearance)} in ${range(LIMITS.clearance)}

/// ${name}: length of the collar
input ${key}_collar: Length = ${len(end.collar)} in ${range(LIMITS.collar)}`;
}

function endRadii(key, end) {
  const { side, mouth, tightens } = PARTS[end.fit];
  return `    // end ${key.toUpperCase()} ${side}
    let ${key}_mouth = ${mouth(key)}
    let ${key}_root = ${key}_mouth ${tightens} (${key}_collar - 2 * lead_in) * tan(taper)`;
}

/** The corners of a stop ridge, listed from its lower to its upper end */
function ridgePoints(key, end, side) {
  const isOuter = end.fit === "inside";
  if (!end.hasRidge || isOuter !== (side === "outer")) return [];
  const root = isOuter ? `${key}_root` : `${key}_root - wall`;
  const crest = isOuter ? `${root} + ridge` : `${root} - ridge`;
  return key === "a"
    ? [`(${root}, a_collar)`, `(${crest}, a_collar + ridge)`, `(${crest}, a_collar + ridge + ridge_top)`]
    : [`(${crest}, b_stop - ridge - ridge_top)`, `(${crest}, b_stop - ridge)`, `(${root}, b_stop)`];
}

function profile({ a, b }) {
  const [aSide, bSide] = [PARTS[a.fit], PARTS[b.fit]];
  const outer = [
    `(a_mouth - ${aSide.outer}, 0mm)`,
    `(a_mouth, 2 * ${aSide.outer})`,
    ...ridgePoints("a", a, "outer"),
    "(a_root, foot + max(0mm, shift))",
    "(b_root, head + min(0mm, shift))",
    ...ridgePoints("b", b, "outer"),
    `(b_mouth, top - 2 * ${bSide.outer})`,
    `(b_mouth - ${bSide.outer}, top)`,
  ];
  const inner = [
    `(a_mouth - wall + ${aSide.inner}, 0mm)`,
    `(a_mouth - wall, 2 * ${aSide.inner})`,
    ...ridgePoints("a", a, "inner"),
    "(a_root - wall, foot - min(0mm, shift))",
    "(b_root - wall, head - max(0mm, shift))",
    ...ridgePoints("b", b, "inner"),
    `(b_mouth - wall, top - 2 * ${bSide.inner})`,
    `(b_mouth - wall + ${bSide.inner}, top)`,
  ].reverse();
  return [...outer, ...inner].map((point) => `        ${point},`).join("\n");
}

/** The least radius of the bore at an end, with its ridge */
const boreRadius = (key, end) => `min(${key}_mouth, ${key}_root${end.hasRidge && end.fit === "over" ? " - ridge" : ""})`;

/** The program for a shape without problems */
export function fcadSource(shape) {
  const { a, b, wall, transition, taper, bed, height } = shape;
  const hasRidge = a.hasRidge || b.hasRidge;
  const ridgeLines = hasRidge ? `
/// The ridge that stops the hose: how far it stands out, and its flat top
let ridge = ${len(RIDGE)}
let ridge_top = ${len(RIDGE_TOP)}
` : "";
  const ridgeRoom = " + 2 * ridge + ridge_top";
  return `//! Vacuum hose adapter from ${mm(a.measured)} mm to ${mm(b.measured)} mm

${endInputs("a", a)}

${endInputs("b", b)}

/// Wall thickness
input wall: Length = ${len(wall)} in ${range(LIMITS.wall)}

/// Height of the slope between the ends
input transition: Length = ${len(transition)} in ${range(LIMITS.transition)}

/// Friction taper on each side: a collar gets tighter from its mouth to the slope
input taper: Angle = ${taper}deg in 0deg..=1.5deg

/// The print area
let bed = (${len(bed)}, ${len(bed)}, ${len(bed)})

/// The bevels at the mouths, twice as long as wide
let lead_in = ${LEAD_IN} * wall
let edge_break = ${EDGE_BREAK} * wall
${ridgeLines}
fn build() -> Result<Design> {
    // these are outside radii. The bore is smaller by the wall
${endRadii("a", a)}
${endRadii("b", b)}
    let bore = 2 * (min(${boreRadius("a", a)}, ${boreRadius("b", b)}) - wall)
    require bore >= ${LEAST_BORE}mm, "the bore is under ${LEAST_BORE} mm wide"

    // the bends shift along the axis, so that the wall is as thick on the slope as on the collars
    let narrowing = a_root - b_root
    let drop = abs(narrowing)
    let half_slope = atan(narrowing / (transition + (transition.squared() + drop * (drop - 2 * wall)).sqrt()))
    let shift = wall * tan(half_slope)
    let slope = 2 * abs(half_slope)

    let foot = a_collar${a.hasRidge ? ridgeRoom : ""}
    let head = foot + transition
    let top = head + b_collar${b.hasRidge ? ridgeRoom : ""}
    require top <= bed.z, "the adapter is taller than the print area"
${b.hasRidge ? "    let b_stop = top - b_collar\n" : ""}
    // the wall as distance from the axis and height, up on the outside and down on the inside
    let section = polygon([
${profile(shape)}
    ])?
    let body = section.revolve(around: Z, on: FRONT)?

    // the wider end stands on the bed
    let adapter = part(
        "hose-adapter",
        body,
        print: turn(if b_mouth > a_mouth { 180deg } else { 0deg }, around: X),
        supports: if slope > ${STEEPEST}deg { .Everywhere } else { .Off },
        brim: if top > 4 * max(a_mouth, b_mouth) { .Width(8mm) } else { .Auto },
    )?
    design(parts: [adapter], requirements: [fits_in(adapter, bed)?])
}

test "size" {
    holds
    size z of design between ${len(height - units(0.01))} and ${len(height + units(0.01))}
}
`;
}
