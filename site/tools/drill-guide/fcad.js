import { FIELDS, HOLE_CLEARANCE, mm } from "./config.js";
import { CORNER_CUT, LEAST_WIDTH, NOTCH, RIM } from "./guide.js";
import { engraving } from "./label.js";

const len = (length) => `${mm(length)}mm`;
const range = ({ min, max }) => `${min}mm..=${max}mm`;

/** The program for a guide that fits its printer bed */
export function fcadSource(plan) {
  const { pull, bed, placement, stop, sleeve, label } = plan;
  const isKnob = pull.kind === "knob";
  const isTurned = placement === "diagonal";
  const title = isKnob ? "Drill guide for a cabinet knob" : "Drill guide for a cabinet pull with two holes";
  const spacing = isKnob ? "" : `/// Between the centers of the two holes
input spacing: Length = ${len(pull.spacing)} in ${range(FIELDS.spacing)}

`;
  const span = isKnob ? "0mm" : "spacing";
  const free = isKnob ? "least_width / 2" : "max((least_width - spacing) / 2, diameter / 2 + rim)";
  const margin = (stopped) => stopped ? "side_offset + lip_thickness" : free;
  const stops = [
    stop?.left && "(width - lip_thickness) / 2",
    stop?.right && "(lip_thickness - width) / 2",
  ].filter(Boolean);
  const seated = sleeve ? `
    let diameter = sleeve_od + seat_fit
    require diameter - hole + epsilon >= 2mm, "leave a 1 mm shoulder around the hole"
    require thickness - sleeve_length + epsilon >= 2mm, "leave 2 mm under the sleeve"` : `
    let diameter = hole`;
  const onBed = isTurned
    ? "require (width + front + lip_thickness) * cos(45deg) <= bed + epsilon"
    : "require max(width, front + lip_thickness) <= bed + epsilon";
  return `//! ${title}
//!
//! The plate prints flat with the lip up.
//! To drill, turn it over and hook the lip over the edge

${spacing}/// From the edge of the drawer or door to the hole centers
input edge_offset: Length = ${len(plan.offset)} in ${range(FIELDS.offset)}

/// Drill bit diameter
input drill: Length = ${len(plan.drill)} in ${range(FIELDS.drill)}

/// Added to the drill bit diameter, since printed holes come out a little small
input clearance: Length = ${len(HOLE_CLEARANCE)} in 0mm..=0.6mm${sleeve ? `

/// Outside diameter of the drill sleeve
input sleeve_od: Length = ${len(sleeve.outer)} in ${range(FIELDS.outer)}

/// Added to the sleeve OD. Positive opens the seat, negative tightens it
input seat_fit: Length = ${len(sleeve.fit)} in ${range(FIELDS.seatFit)}

/// Depth of the seat on the wood side
input sleeve_length: Length = ${len(sleeve.depth)} in ${range(FIELDS.seatDepth)}` : ""}${stop ? `

/// From ${stops.length === 2 ? "each stop (no extra clearance)" : stop.left ? "the left stop" : "the right stop"} to the nearest hole center, viewed from the drilling side
input side_offset: Length = ${len(stop.distance)} in ${range(FIELDS.sideOffset)}` : ""}

/// Thickness of the plate, which is the length of hole that keeps the bit square
input thickness: Length = ${len(plan.thickness)} in ${range(FIELDS.thickness)}

/// How far the lip reaches over the edge
input lip_depth: Length = ${len(plan.lipDepth)} in ${range(FIELDS.lipDepth)}

/// Thickness of the lip
input lip_thickness: Length = ${len(plan.lipThickness)} in ${range(FIELDS.lipThickness)}

/// V-notches on the center line, to line up with a pencil mark
input center_notch: Bool = ${plan.hasNotch}

/// Plastic around each hole
let rim = ${len(RIM)}${stops.length === 2 ? "" : `

/// A shorter guide rocks on the edge
let least_width = ${len(LEAST_WIDTH)}`}

/// Both sides of the printer bed
let bed = ${len(bed)}

/// Tolerance for rounding at dimensional limits
let epsilon = 0.001mm

fn build() -> Result<Design> {
    let hole = drill + clearance${seated}
    let left = ${margin(stop?.left)}
    let right = ${margin(stop?.right)}
    let width = left + ${span} + right${stop ? `
    // The drill enters from below, so left when drilling is positive X in print orientation` : ""}
    let middle = (right - left) / 2
    let front = edge_offset + diameter / 2 + rim
    require edge_offset - diameter / 2 + epsilon >= 4mm, "the holes are too close to the lip"${isKnob ? "" : `
    require spacing - diameter + epsilon >= 4mm, "the holes are too close together"`}${stop ? `
    require side_offset - diameter / 2 + epsilon >= 4mm, "the holes are too close to the stop"` : ""}
    ${onBed}, "the guide does not fit on the printer bed"

    // the edge of the drawer or door meets the lip at y = 0
    let upright = rectangle(width, height: lip_thickness, at: (0mm, lip_thickness / 2))?.extrude(thickness + lip_depth)?
    let body = plate(width, front)?.extrude(thickness)?.join(upright)?${stop ? `
    let body = for x in [${stops.join(", ")}] with body = body {
        let fence = rectangle(width: lip_thickness, height: front - 3mm, at: (x, (5mm - front) / 2))?
        body.join(fence.extrude(thickness + lip_depth)?)?
    }` : ""}
    let body = body.chamfer(edges().beside(faces().facing(-Z)), size: 0.6mm)?
    let end = faces().facing(Z).at((0mm, lip_thickness / 2, thickness + lip_depth))
    let body = body.chamfer(edges().beside(end), size: 0.6mm)?

    let body = for x in [${isKnob ? "middle" : "middle - spacing / 2, middle + spacing / 2"}] with body = body {${sleeve ? `
        let head = DrillHead.Counterbore(radius: diameter / 2, depth: sleeve_length)
        body.drill(at: (x, -edge_offset, thickness), way: -Z, radius: hole / 2, head)?` : `
        // the bit enters through the face on the bed, where a small cone leads it in
        let head = DrillHead.Countersink(radius: hole / 2 + 0.5mm, angle: 60deg)
        body.drill(at: (x, -edge_offset, 0mm), way: Z, radius: hole / 2, head)?`}
    }
    let body = if center_notch { notched(body, front, middle)? } else { body }${label.kind === "engraved" ? `
    let body = engraved(body, width, diameter)?` : ""}
    ${isTurned ? `// lies diagonally on the bed
    ` : ""}design(parts: [part("drill-guide", body${isTurned ? ", print: turn(45deg, around: Z)" : ""})?])
}

/// The plate from its free edge to the back of the lip
fn plate(width: Length, front: Length) -> Result<Loop> {
    let (x, back, corner) = (width / 2, lip_thickness, ${len(CORNER_CUT)})
    polygon([(corner - x, -front), (x - corner, -front), (x, corner - front), (x, back), (-x, back), (-x, corner - front)])
}

/// Cuts a V into the free edge of the plate and another into the end of the lip
fn notched(body: Solid, front: Length, middle: Length) -> Result<Solid> {
    let v = [${notchCorners()}]
    let top = thickness + lip_depth
    let below = plane(at: (0mm, 0mm, -1mm), facing: Z)?
    let behind = FRONT.moved((0mm, lip_thickness + 1mm, 0mm))?
    let in_plate = polygon(for (x, y) in v { (x + middle, y - front) })?.extrude(thickness + 2mm, on: below)?
    let in_lip = polygon(for (x, y) in v { (x + middle, top - y) })?.extrude(lip_thickness + 2mm, on: behind)?
    body.cut_all([in_plate, in_lip])
}
${label.kind === "engraved" ? engraving(plan) : ""}
test "fits the printer bed" {
    holds
    part count is 1
}
`;
}

/** The V reaches 1 mm past the edge, with the same slope */
function notchCorners() {
  const past = 100;
  const half = NOTCH.half * (1 + past / NOTCH.depth);
  return `(${len(-half)}, ${len(-past)}), (${len(half)}, ${len(-past)}), (0mm, ${len(NOTCH.depth)})`;
}
