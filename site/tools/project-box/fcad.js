import { LENGTHS, mm } from "./config.js";

const len = (length) => `${mm(length)}mm`;

function input(about, name, value, key) {
  const { min, max } = LENGTHS[key];
  return `/// ${about}\ninput ${name}: Length = ${len(value)} in ${min}mm..=${max}mm`;
}

function inputs({ board, clearance, headroom, standoffs, wall, corner, fit, lip, notch }) {
  return [
    input("Board length, along x", "board_length", board.length, "boardLength"),
    input("Board width, along y", "board_width", board.width, "boardWidth"),
    input("Free space between the board and each wall", "clearance", clearance, "clearance"),
    input("From the underside of the board up to the lid lip", "headroom", headroom, "headroom"),
    ...(standoffs ? [
      input("Distance between the mounting holes along x, center to center", "hole_x", standoffs.holeX, "holeX"),
      input("Distance between the mounting holes along y, center to center", "hole_y", standoffs.holeY, "holeY"),
      input("Nominal screw diameter", "screw", standoffs.screw.size, "screw"),
      input("Height of the standoffs above the floor", "standoff", standoffs.height, "standoff"),
    ] : []),
    ...(notch ? [
      input("Width of the cable notch in the front wall", "notch_width", notch.width, "notchWidth"),
      input("Depth of the cable notch below the rim", "notch_depth", notch.depth, "notchDepth"),
      input("Distance of the cable notch from the middle of the front wall", "notch_at", notch.at, "notchAt"),
    ] : []),
    input("Thickness of the walls, the floor and the lid", "wall", wall, "wall"),
    input("Radius of the upright outer edges", "corner", corner, "corner"),
    `/// How tightly the lid fits\ninput fit: Fit = .${fit.id}`,
    input("How far the lid lip reaches into the box", "lip", lip, "lip"),
  ].join("\n\n");
}

function sizes({ standoffs }) {
  return [
    `let room_x = board_length + 2 * clearance
let room_y = board_width + 2 * clearance
let width = room_x + 2 * wall
let depth = room_y + 2 * wall
let height = wall + ${standoffs ? "standoff + " : ""}headroom + lip`,
    "/// Radius of the upright inner edges\nlet inner_corner = max(corner - wall, 0.5mm)",
    "/// Thickness of the lid lip\nlet lip_wall = 2mm",
    ...(standoffs ? [
      "/// Outer radius of a standoff\nlet post = screw / 2 + 2mm",
      "/// Pilot hole diameter. The screw cuts its own thread\nlet pilot = 0.84 * screw",
    ] : []),
  ].join("\n\n");
}

function rules({ standoffs, notch, bed }) {
  return [
    `    require max(width, depth) <= ${len(bed)}, "the box is larger than the printer bed"`,
    `    require clearance >= 0.3 * inner_corner + 0.3mm, "the board touches the rounded inside corners"`,
    ...(standoffs ? [
      `    let (beside_x, beside_y) = ((room_x - hole_x) / 2, (room_y - hole_y) / 2)`,
      `    let into_corner = hypot(max(inner_corner - beside_x, 0mm), max(inner_corner - beside_y, 0mm))`,
      `    require hole_x + pilot + 1mm <= board_length, "the mounting holes are too far apart along x"`,
      `    require hole_y + pilot + 1mm <= board_width, "the mounting holes are too far apart along y"`,
      `    require min(hole_x, hole_y) >= 2 * post + 0.5mm, "the standoffs touch each other"`,
      `    require min(beside_x, beside_y) >= post + 0.5mm, "the standoffs touch the walls"`,
      `    require into_corner + post + 0.5mm <= max(inner_corner, post + 0.5mm), "the standoffs touch the rounded inside corners"`,
    ] : []),
    ...(notch ? [
      `    require abs(notch_at) + notch_width / 2 <= width / 2 - max(corner, wall + lip_wall) - 1mm, "the notch runs into a corner"`,
      `    require notch_depth <= height - wall - 1mm, "the notch reaches the floor"`,
    ] : []),
  ].join("\n");
}

const POSTS = `
    // the standoffs start inside the floor, so they become one piece with it
    let (x, y) = (hole_x / 2, hole_y / 2)
    let posts = for at in [(-x, -y), (x, -y), (-x, y), (x, y)] {
        let hole = circle(radius: printer.hole(pilot) / 2, at)?
        circle(radius: post, at)?.with_holes([hole])?.extrude(wall / 2 + standoff, on: level(wall / 2)?)?
    }
    let shell = shell.join_all(posts)?
`;

const NOTCH = `
    // a U-shaped cable notch in the front wall, open at the rim
    let opening = rounded_rectangle(width: notch_width, height: 2 * notch_depth, radius: 2mm, at: (notch_at, height))?
    let front = FRONT.moved((0mm, wall + 1mm - depth / 2, 0mm))?
    let shell = shell.cut(opening.extrude(wall + 2mm, on: front)?)?
`;

const LIP_GAP = `
    // the lip stops on both sides of the notch
    let gap_in_lip = box(
        width: notch_width + 1mm,
        depth: 2 * (gap + lip_wall + 1mm),
        height: 2 * height,
        center: (notch_at, -room_y / 2, height),
    )?
    let ring = ring.cut(gap_in_lip)?
`;

const VENTS = `
    // vent slots inside the lip
    let (vents_x, vents_y) = (lip_x - 2 * lip_wall - 4mm, lip_y - 2 * lip_wall - 4mm)
    let count = min(floor((vents_x - 2mm) / 5mm) + 1, 12)
    let slots = for i in 0..count {
        let at = ((i - (count - 1) / 2) * 5mm, 0mm)
        rounded_rectangle(width: 2mm, height: min(vents_y, 40mm), radius: 1mm, at)?
            .extrude(wall + 2mm, on: level(height - 1mm)?)?
    }
    let lid = lid.cut_all(slots)?
`;

/** The program for a plan without problems */
export function fcadSource(plan) {
  const { board, standoffs, notch, hasVents, bed, outside } = plan;
  const space = `(${len(bed)}, ${len(bed)}, ${len(bed)})`;
  const near = (length) => `between ${mm(length - 2)}mm and ${mm(length + 2)}mm`;
  return `//! Electronics project box with a matching lid for a ${mm(board.length)} x ${mm(board.width)} mm board

${inputs(plan)}

${sizes(plan)}

fn build() -> Result<Design> {
${rules(plan)}

    let outline = rounded_rectangle(width, height: depth, radius: corner)?
    let room = rounded_rectangle(width: room_x, height: room_y, radius: inner_corner)?
    let shell = outline.extrude(height)?
        .chamfer(edges().beside(faces().facing(-Z)), size: 0.8mm)?
        .cut(room.extrude(height, on: level(wall)?)?)?
${standoffs ? POSTS : ""}${notch ? NOTCH : ""}
    // the lip is smaller than the inside of the box by the gap of the chosen fit
    let gap = printer.gap(fit)
    let (lip_x, lip_y) = (room_x - 2 * gap, room_y - 2 * gap)
    let lip_corner = max(inner_corner - gap, 0.2mm)
    let inside = rounded_rectangle(
        width: lip_x - 2 * lip_wall,
        height: lip_y - 2 * lip_wall,
        radius: max(lip_corner - lip_wall, 0.5mm),
    )?
    let ring = rounded_rectangle(width: lip_x, height: lip_y, radius: lip_corner)?
        .with_holes([inside])?
        .extrude(lip + wall / 2, on: level(height - lip)?)?
${notch ? LIP_GAP : ""}
    let lid = outline.extrude(wall, on: level(height)?)?
        .chamfer(edges().beside(faces().facing(Z)), size: 0.8mm)?
        .join(ring)?
${hasVents ? VENTS : ""}
    let base = part("box", shell)?
    // modeled in place, printed with its flat side down
    let lid = part("lid", lid, print: turn(180deg, around: X))?
    design(
        parts: [base, lid],
        fits: [fit_of(base, lid, fit, pulled: Z * 1mm)?],
        requirements: [fits_in(base, ${space})?, fits_in(lid, ${space})?],
    )
}

/// The level plane at a height
fn level(z: Length) -> Result<Plane> { plane(at: (0mm, 0mm, z), facing: Z) }

test "box and lid sizes" {
    holds
    part count is 2
    size x of "box" ${near(outside.x)}
    size y of "box" ${near(outside.y)}
    size z of "box" ${near(outside.z)}
    size x of "lid" ${near(outside.x)}
    size z of "lid" ${near(plan.wall + plan.lip)}
}
`;
}
