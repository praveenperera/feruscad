import { LEAST_BORE, LIMITS, TAPERS, mm, units } from "./config.js";
import { BAND, EDGE_BREAK, LEAD_IN, MIN_SHOULDER_MM, RIDGE, RIDGE_TOP, STEEPEST } from "./shape.js";

const len = (length) => `${mm(length)}mm`;
const range = ({ min, max }) => `${min}mm..=${max}mm`;

const PARTS = {
  over: { measured: "outside diameter of the port or hose", side: "slides over a port", mouth: (key) => `(${key}_measured + ${key}_clearance) / 2 + wall`, tightens: "-", outer: "edge_break", inner: "lead_in" },
  inside: { measured: "inside diameter of the hose or port", side: "slides inside a hose", mouth: (key) => `(${key}_measured - ${key}_clearance) / 2`, tightens: "+", outer: "lead_in", inner: "edge_break" },
};

function endInputs(key, end, rings = []) {
  const name = `End ${key.toUpperCase()}`;
  const offsets = rings.filter((ring) => ring.key === key).map((ring) => ring.offset);
  const min = units(LIMITS.clearance.min) - Math.min(0, ...offsets);
  const max = units(LIMITS.clearance.max) - Math.max(0, ...offsets);
  const inputs = `/// ${name}: measured ${PARTS[end.fit].measured}
input ${key}_measured: Length = ${len(end.measured)} in ${range(LIMITS.measured)}

/// ${name}: clearance in diameter
input ${key}_clearance: Length = ${len(end.clearance)} in ${len(min)}..=${len(max)}

/// ${name}: friction taper per side
input ${key}_taper: Angle = ${end.taper}deg in 0deg..=${TAPERS.at(-1)}deg`;
  if (rings.length) return inputs;
  return `${inputs}

/// ${name}: length of the collar
input ${key}_collar: Length = ${len(end.collar)} in ${range(LIMITS.collar)}`;
}

function endRadii(key, end) {
  const { side, mouth, tightens } = PARTS[end.fit];
  return `    // end ${key.toUpperCase()} ${side}
    let ${key}_mouth = ${mouth(key)}
    let ${key}_root = ${key}_mouth ${tightens} (${key}_collar - 2 * lead_in) * tan(${key}_taper)`;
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

function shoulder(edge, radius, z, collar, fromMouth) {
  const point = `(${radius}, ${z})`;
  if (!edge.tapered || edge.ridge) return point;
  const stop = `(${radius}, ${collar})`;
  const pair = fromMouth ? [stop, point] : [point, stop];
  return { points: `if abs(${z} - (${collar})) > ${MIN_SHOULDER_MM}mm { [${pair.join(", ")}] } else { [${point}] }` };
}

function profile({ a, b }) {
  const [aSide, bSide] = [PARTS[a.fit], PARTS[b.fit]];
  const outer = [
    `(a_mouth - ${aSide.outer}, 0mm)`,
    `(a_mouth, 2 * ${aSide.outer})`,
    ...ridgePoints("a", a, "outer"),
    shoulder(a.outer, "a_root", "foot + max(0mm, shift)", "a_collar", true),
    shoulder(b.outer, "b_root", "head + min(0mm, shift)", "top - b_collar", false),
    ...ridgePoints("b", b, "outer"),
    `(b_mouth, top - 2 * ${bSide.outer})`,
    `(b_mouth - ${bSide.outer}, top)`,
  ];
  const inner = [
    `(a_mouth - wall + ${aSide.inner}, 0mm)`,
    `(a_mouth - wall, 2 * ${aSide.inner})`,
    ...ridgePoints("a", a, "inner"),
    shoulder(a.inner, "a_root - wall", "foot - min(0mm, shift)", "a_collar", false),
    shoulder(b.inner, "b_root - wall", "head - max(0mm, shift)", "top - b_collar", true),
    ...ridgePoints("b", b, "inner"),
    `(b_mouth - wall, top - 2 * ${bSide.inner})`,
    `(b_mouth - wall + ${bSide.inner}, top)`,
  ].reverse();
  const points = [...outer, ...inner];
  const grouped = points.some((point) => point.points);
  const rows = grouped ? points.map((point) => point.points ?? `[${point}]`) : points;
  return `[\n${rows.map((row) => `        ${row},`).join("\n")}\n    ]${grouped ? ".flat()" : ""}`;
}

/** The least radius of the bore at an end, with its ridge */
const boreRadius = (key, end) => `min(${key}_mouth, ${key}_root${end.hasRidge && end.fit === "over" ? " - ridge" : ""})`;

/** The program for a shape without problems */
export function fcadSource(shape) {
  if (shape.kind === "rings") return ringSource(shape);
  const { a, b, wall, transition, bed, height } = shape;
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
    let section = polygon(${profile(shape)})?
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

function ringSource(shape) {
  const { rings, a, b, height, wall, bed } = shape;
  const parts = rings.map(({ name, key, bands, offset, mouthDown }) => {
    const clearance = `${key}_clearance` + (offset ? ` ${offset < 0 ? "-" : "+"} ${len(Math.abs(offset))}` : "");
    const x = ["-pitch", "0mm", "pitch"][(bands - 1) % 3];
    const y = key === "a" ? "-pitch / 2" : "pitch / 2";
    return `        ring("${name}", measured: ${key}_measured, clearance: ${clearance}, taper: ${key}_taper, over: ${shape[key].fit === "over"}, bands: ${bands}, at: (${x}, ${y}, 0mm), turn_by: ${mouthDown ? 0 : 180}deg)?,`;
  });
  return `//! Hose fit-test rings. Count the raised bands to identify each clearance.

${endInputs("a", a, rings)}

${endInputs("b", b, rings)}

/// Wall thickness at the mouth
input wall: Length = ${len(wall)} in ${range(LIMITS.wall)}
let height = ${len(height)}
let bed = (${len(bed)}, ${len(bed)}, ${len(bed)})

fn build() -> Result<Design> {
    let pitch = max(a_measured, b_measured) + 2 * wall + 8mm
    let rings = [
${parts.join("\n")}
    ]
    design(parts: rings, requirements: for item in rings { fits_in(item, bed)? })
}

fn ring(name: Text, measured: Length, clearance: Length, taper: Angle, over: Bool, bands: Int, at: Point3, turn_by: Angle) -> Result<Part> {
    let side = if over { 1 } else { -1 }
    let mouth = (measured + side * clearance) / 2
    let lead = ${LEAD_IN} * wall
    let edge = ${EDGE_BREAK} * wall
    let root = mouth - side * (height - 2 * lead) * tan(taper)
    let contact = [(mouth + side * lead, 0mm), (mouth, 2 * lead), (root, height)]
    let back = mouth + side * wall
    let rise = ${len(BAND.rise)}
    let crest = back + side * rise
    let marks = for i in 0..bands {
        let z = ${len(BAND.start)} + i * ${len(BAND.pitch)}
        let top = z + rise + ${len(BAND.flat)}
        [(back, z), (crest, z + rise), (crest, top), (back, top + rise)]
    }
    let rim = [(back - side * edge, 0mm), (back, 2 * edge)].concat(marks.flat()).concat([(back, height)])
    let section = if over { rim.concat(contact.reversed()) } else { contact.concat(rim.reversed()) }
    let body = polygon(section)?.revolve(around: Z, on: FRONT)?
    part(name, body, place: at, print: turn(turn_by, around: X))
}

test "ring height" {
    holds
    size z of design between ${len(height - 1)} and ${len(height + 1)}
}
`;
}
