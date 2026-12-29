import { mm, units } from "./config.js";
import { GRID_GAP, GRID_HEIGHT_STEP, GRID_PITCH, LARGEST_PART } from "./layout.js";

const len = (length) => `${mm(length)}mm`;

function inputs({ height, floor, corner, drawer, bed, parts, mode }) {
  const floorMost = Math.max(floor, Math.min(units(4), Math.floor(height / 2)));
  const heightLeast = floorMost + Math.min(units(1), Math.floor((height - floorMost) / 2));
  const heightMost = Math.min(drawer.height, bed.height, LARGEST_PART);
  const narrowest = Math.min(...parts.flatMap((part) => part.pockets.flatMap((own) => [own.width, own.depth])));
  const cornerMost = Math.max(corner, Math.min(units(6), Math.floor(narrowest / 2) - units(0.5)));
  const steps = mode === "grid" ? `, in steps of ${mm(GRID_HEIGHT_STEP)} mm` : "";
  return `/// Overall height${steps}
input height: Length = ${len(height)} in ${len(heightLeast)}..=${len(heightMost)}

/// Floor under every compartment
input floor: Length = ${len(floor)} in 0.6mm..=${len(floorMost)}

/// Inside corners. A larger radius leaves less room for square objects
input corner: Length = ${len(corner)} in 0.2mm..=${len(cornerMost)}`;
}

function pocketLines(part) {
  let shown = null;
  return part.pockets.flatMap((pocket) => {
    const { object } = pocket;
    const label = object
      ? `${object.name}, ${mm(object.length)} x ${mm(object.width)} x ${mm(object.height)} mm`
      : "Spare";
    const comment = shown === label ? [] : [`        // ${label}`];
    shown = label;
    return [
      ...comment,
      `        Pocket(left: ${len(pocket.left - part.left)}, front: ${len(pocket.front - part.front)}, `
        + `width: ${len(pocket.width)}, depth: ${len(pocket.depth)}),`,
    ];
  });
}

function partLines(part, hasTurns) {
  const { left, front, width, depth } = part;
  const own = part.name.replace("-", "_");
  const turn = hasTurns ? `, on_bed: ${part.isTurned ? "90deg" : "0deg"}` : "";
  const place = part.plate ? `, plate: ${part.plate.number}, on_plate: (${len(part.plate.left)}, ${len(part.plate.front)})` : "";
  return [
    `    let ${own} = tray("${part.name}", left: ${len(left)}, front: ${len(front)}, width: ${len(width)}, depth: ${len(depth)}${turn}${place}, pockets: [`,
    ...pocketLines(part),
    "    ])?",
  ];
}

function requirement(part, bed) {
  const [width, depth] = part.isTurned ? [bed.depth, bed.width] : [bed.width, bed.depth];
  return `        fits_in(${part.name.replace("-", "_")}, (${len(width)}, ${len(depth)}, ${len(bed.height)}))?,`;
}

/** The program for a plan whose objects all fit */
export function fcadSource(plan) {
  const { drawer, parts, bed, wall, mode } = plan;
  const hasTurns = parts.some((part) => part.isTurned);
  const names = parts.map((part) => part.name.replace("-", "_")).join(", ");
  const about = mode === "grid"
    ? `Drawer organizer bins on a ${mm(GRID_PITCH)} mm grid, ${mm(GRID_PITCH - GRID_GAP)} mm wide per unit`
    : "Drawer organizer with compartments sized to its objects";
  const hasPlates = parts.some((part) => part.plate);
  const turned = hasTurns ? ". A turned tray lies a quarter turn on the bed" : "";
  return `//! ${about}

${inputs(plan)}

/// The inside of a compartment, from the front left corner of its tray
struct Pocket { left: Length, front: Length, width: Length, depth: Length }

fn build() -> Result<Design> {
    // for a drawer with ${mm(drawer.width)} x ${mm(drawer.depth)} x ${mm(drawer.height)} mm of room inside
${parts.flatMap((part) => partLines(part, hasTurns)).join("\n")}

    // the print area of the ${bed.label}${turned}
    let on_the_bed = [
${parts.map((part) => requirement(part, bed)).join("\n")}
    ]
    design(parts: [${names}], requirements: on_the_bed)
}

fn tray(name: Text, left: Length, front: Length, width: Length, depth: Length, ${hasTurns ? "on_bed: Angle, " : ""}${hasPlates ? "plate: Int, on_plate: Point2, " : ""}pockets: List<Pocket>) -> Result<Part> {
    // the outer corners leave a wall of ${mm(wall)} mm around the inner ones
    let blank = rounded_rectangle(width, height: depth, radius: corner + ${len(wall)}, at: (left + width / 2, front + depth / 2))?.extrude(height)?
    let base = plane(at: (0mm, 0mm, floor), facing: Z)?
    let rooms = for pocket in pockets {
        let middle = (left + pocket.left + pocket.width / 2, front + pocket.front + pocket.depth / 2)
        rounded_rectangle(width: pocket.width, height: pocket.depth, radius: corner, at: middle)?.extrude(height, on: base)?
    }
${hasPlates ? `    // on_plate is where the front left corner of the tray prints, from the middle of the bed
${hasTurns ? "    let corner_on_bed = if on_bed == 90deg { (-front - depth, left) } else { (left, front) }\n" : ""}` : ""}    part(name, blank.cut_all(rooms)?${hasTurns ? ", print: turn(on_bed, around: Z)" : ""}${hasPlates ? `, plate: plate, spot: (on_plate.x - ${hasTurns ? "corner_on_bed.x" : "left"}, on_plate.y - ${hasTurns ? "corner_on_bed.y" : "front"})` : ""})
}

test "fits the drawer" {
    holds
    size x of design at most ${len(drawer.width)}
    size y of design at most ${len(drawer.depth)}
    size z of design at most ${len(drawer.height)}
}
`;
}
