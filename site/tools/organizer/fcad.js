import { mm, units } from "./config.js";
import { GRID_GAP, GRID_HEIGHT_STEP, GRID_PITCH } from "./layout.js";

const len = (length) => `${mm(length)}mm`;

function inputs({ height, floor, corner, drawer, bed, parts, mode }) {
  const floorMost = Math.max(floor, Math.min(units(4), Math.floor(height / 2)));
  const heightLeast = floorMost + Math.min(units(1), Math.floor((height - floorMost) / 2));
  const heightMost = Math.min(drawer.height, bed.height);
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

function pocketLines(part, { hasDepths }) {
  let shown = null;
  return part.pockets.flatMap((pocket) => {
    const { object, down } = pocket;
    const label = object
      ? `${object.name}, ${mm(object.length)} x ${mm(object.width)} x ${mm(object.height)} mm`
      : "Spare";
    const comment = shown === label ? [] : [`        // ${label}`];
    shown = label;
    return [
      ...comment,
      `        Pocket(left: ${len(pocket.left - part.left)}, front: ${len(pocket.front - part.front)}, `
        + `width: ${len(pocket.width)}, depth: ${len(pocket.depth)}${hasDepths ? `, down: ${down === null ? "height" : len(down)}` : ""}),`,
    ];
  });
}

/** Each notch starts at the middle of its near edge, and goes through the wall from there */
function scoopLines(part) {
  return part.scoops.map(({ along, cut, width, deep }) => {
    const [left, front, through] = along === "x"
      ? [cut.left, cut.front + width / 2, cut.width]
      : [cut.left + width / 2, cut.front, cut.depth];
    return `        Scoop(left: ${len(left - part.left)}, front: ${len(front - part.front)}, along: ${along.toUpperCase()}, `
      + `through: ${len(through)}, width: ${len(width)}, deep: ${len(deep)}),`;
  });
}

function partLines(part, uses) {
  const { left, front, width, depth } = part;
  const own = part.name.replace("-", "_");
  const turn = uses.hasTurns ? `, on_bed: ${part.isTurned ? "90deg" : "0deg"}` : "";
  const scoops = part.scoops.length > 0 ? ["    ], scoops: [", ...scoopLines(part), "    ])?"] : [`    ]${uses.hasScoops ? ", scoops: []" : ""})?`];
  return [
    `    let ${own} = tray("${part.name}", left: ${len(left)}, front: ${len(front)}, width: ${len(width)}, depth: ${len(depth)}${turn}, pockets: [`,
    ...pocketLines(part, uses),
    ...scoops,
  ];
}

function requirement(part, bed) {
  const [width, depth] = part.isTurned ? [bed.depth, bed.width] : [bed.width, bed.depth];
  return `        fits_in(${part.name.replace("-", "_")}, (${len(width)}, ${len(depth)}, ${len(bed.height)}))?,`;
}

/** The program for a plan whose objects all fit */
export function fcadSource(plan) {
  const { drawer, parts, bed, wall, mode } = plan;
  const uses = {
    hasTurns: parts.some((part) => part.isTurned),
    hasDepths: parts.some((part) => part.pockets.some((pocket) => pocket.down !== null)),
    hasScoops: parts.some((part) => part.scoops.length > 0),
  };
  const { hasTurns, hasDepths, hasScoops } = uses;
  const names = parts.map((part) => part.name.replace("-", "_")).join(", ");
  const about = mode === "grid"
    ? `Drawer organizer bins on a ${mm(GRID_PITCH)} mm grid, ${mm(GRID_PITCH - GRID_GAP)} mm wide per unit`
    : "Drawer organizer with compartments sized to its objects";
  const turned = hasTurns ? ". A turned tray lies a quarter turn on the bed" : "";
  return `//! ${about}

${inputs(plan)}

/// The inside of a compartment, from the front left corner of its tray${hasDepths ? ". `down` is its depth below the rim" : ""}
struct Pocket { left: Length, front: Length, width: Length, depth: Length${hasDepths ? ", down: Length" : ""} }
${hasScoops ? `
/// A finger notch \`through\` a wall, and \`deep\` below the rim
struct Scoop { left: Length, front: Length, along: Direction, through: Length, width: Length, deep: Length }
` : ""}
fn build() -> Result<Design> {
    // for a drawer with ${mm(drawer.width)} x ${mm(drawer.depth)} x ${mm(drawer.height)} mm of room inside
${parts.flatMap((part) => partLines(part, uses)).join("\n")}

    // the print area of the ${bed.label}${turned}
    let on_the_bed = [
${parts.map((part) => requirement(part, bed)).join("\n")}
    ]
    design(parts: [${names}], requirements: on_the_bed)
}

fn tray(name: Text, left: Length, front: Length, width: Length, depth: Length, ${hasTurns ? "on_bed: Angle, " : ""}pockets: List<Pocket>${hasScoops ? ", scoops: List<Scoop>" : ""}) -> Result<Part> {
    // the outer corners leave a wall of ${mm(wall)} mm around the inner ones
    let blank = rounded_rectangle(width, height: depth, radius: corner + ${len(wall)}, at: (left + width / 2, front + depth / 2))?.extrude(height)?
${hasDepths ? "" : "    let base = plane(at: (0mm, 0mm, floor), facing: Z)?\n"}    let rooms = for pocket in pockets {
${hasDepths ? "        let base = plane(at: (0mm, 0mm, max(floor, height - pocket.down)), facing: Z)?\n" : ""}        let middle = (left + pocket.left + pocket.width / 2, front + pocket.front + pocket.depth / 2)
        rounded_rectangle(width: pocket.width, height: pocket.depth, radius: corner, at: middle)?.extrude(height, on: base)?
    }
${hasScoops ? `    let notches = for scoop in scoops {
        let deep = min(scoop.deep, (height - floor) * 2 / 3)
        let start = plane(at: (left + scoop.left, front + scoop.front, height), facing: scoop.along)?
        rounded_rectangle(width: scoop.width, height: 2 * deep, radius: 0.9 * min(scoop.width / 2, deep))?.extrude(scoop.through, on: start)?
    }
` : ""}    part(name, blank.cut_all(rooms)?${hasScoops ? ".cut_all(notches)?" : ""}${hasTurns ? ", print: turn(on_bed, around: Z)" : ""})
}

test "fits the drawer" {
    holds
    size x of design at most ${len(drawer.width)}
    size y of design at most ${len(drawer.depth)}
    size z of design at most ${len(drawer.height)}
}
`;
}
