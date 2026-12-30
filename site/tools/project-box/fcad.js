import { LENGTHS, OPENING_LENGTHS, WALLS, mm, units } from "./config.js";

const len = (length) => `${mm(length)}mm`;

function input(about, name, value, { min, max }) {
  return `/// ${about}\ninput ${name}: Length = ${len(value)} in ${min}mm..=${max}mm`;
}

const isHoles = ({ mount }) => mount.kind === "standoffs";
const isSupports = ({ mount }) => mount.kind === "supports";
const hasHeight = ({ mount }) => mount.kind !== "loose";
const isAboveBoard = ({ shape }) => shape !== "notch";
const readsThickness = (plan) => isSupports(plan) || plan.openings.some(isAboveBoard);

/* ---- the inputs */

const OPENING_WORDS = {
  slot: { width: "Width", height: "Height", at: "Distance from the middle of the wall to the middle", above: "From the top of the board up to the bottom edge" },
  round: { diameter: "Diameter", at: "Distance from the middle of the wall to the middle", above: "From the top of the board up to the bottom edge" },
  notch: { width: "Width", depth: "Depth below the rim", at: "Distance from the middle of the wall to the middle" },
};
const SHAPE_WORDS = { slot: "slot", round: "round hole", notch: "notch in the rim" };

const openingInputs = (opening, i) =>
  Object.entries(OPENING_WORDS[opening.shape]).map(([key, about]) =>
    input(`${about} of opening ${i + 1}, a ${SHAPE_WORDS[opening.shape]} in the ${opening.wall} wall`, `opening_${i + 1}_${key}`, opening[key], OPENING_LENGTHS[key]));

function mountInputs({ mount }) {
  const height = (about) => input(about, "mount_height", mount.height, LENGTHS.mountHeight);
  if (mount.kind === "supports") {
    return [
      height("Height of the corner supports above the floor"),
      input("How far each corner support reaches under the board", "grip", mount.grip, LENGTHS.grip),
    ];
  }
  if (mount.kind === "loose") return [];
  return [
    input("Distance between the mounting holes along x, center to center", "hole_x", mount.holeX, LENGTHS.holeX),
    input("Distance between the mounting holes along y, center to center", "hole_y", mount.holeY, LENGTHS.holeY),
    ...(mount.isOffset ? [
      input("From the middle of the board to the middle of the mounting holes along x", "offset_x", mount.atX, LENGTHS.offsetX),
      input("From the middle of the board to the middle of the mounting holes along y", "offset_y", mount.atY, LENGTHS.offsetY),
    ] : []),
    input("Nominal screw diameter", "screw", mount.screw.size, LENGTHS.screw),
    height("Height of the standoffs above the floor"),
  ];
}

function inputs(plan) {
  const { board, clearance, headroom, wall, corner, fit, lip, openings, posts, tabs } = plan;
  return [
    input("Board length, along x", "board_length", board.length, LENGTHS.boardLength),
    input("Board width, along y", "board_width", board.width, LENGTHS.boardWidth),
    ...(readsThickness(plan) ? [input("Board thickness", "board_thickness", board.thickness, LENGTHS.boardThickness)] : []),
    input("Free space between the board and each wall", "clearance", clearance, LENGTHS.clearance),
    input("From the underside of the board up to the lid lip", "headroom", headroom, LENGTHS.headroom),
    ...mountInputs(plan),
    ...openings.flatMap(openingInputs),
    input("Thickness of the walls, the floor and the lid", "wall", wall, LENGTHS.wall),
    input("Radius of the upright outer edges", "corner", corner, LENGTHS.corner),
    `/// How tightly the lid fits\ninput fit: Fit = .${fit.id}`,
    input("How far the lid lip reaches into the box", "lip", lip, LENGTHS.lip),
    ...(posts ? [
      input("Clearance hole for the lid screws", "lid_hole", posts.screw.hole, { min: 2, max: 5 }),
      input("Widest diameter of the countersunk heads", "lid_head", posts.screw.head, { min: 4, max: 9 }),
      input(posts.isInsert ? "Hole that a heat-set insert melts into" : "Pilot hole of the lid screws, which cut their own thread", "lid_bore", posts.bore, { min: 1.5, max: 6 }),
      input("Depth of the holes for the lid screws below the rim", "lid_bore_depth", posts.depth, { min: 4, max: 20 }),
    ] : []),
    ...(tabs ? [input("Screw hole of the mounting tabs", "tab_hole", tabs.hole, { min: 2, max: 7 })] : []),
  ].join("\n\n");
}

/* ---- the sizes that follow from them */

function sizes(plan) {
  const height = hasHeight(plan) ? "mount_height + " : "";
  return [
    `let room_x = board_length + 2 * clearance
let room_y = board_width + 2 * clearance
let width = room_x + 2 * wall
let depth = room_y + 2 * wall
let height = wall + ${height}headroom + lip`,
    ...(readsThickness(plan) ? [`/// The top of the board above the ground\nlet board_top = wall + ${height}board_thickness`] : []),
    "/// Room for rounding, for sizes that just fit\nlet slack = 0.001mm",
    "/// Radius of the upright inner edges\nlet inner_corner = max(corner - wall, 0.5mm)",
    "/// Thickness of the lid lip\nlet lip_wall = 2mm",
    ...(isHoles(plan) ? [
      "/// Outer radius of a standoff\nlet post = screw / 2 + 2mm",
      "/// Pilot hole diameter. The screw cuts its own thread\nlet pilot = 0.84 * screw",
    ] : []),
    ...(isSupports(plan) ? [
      "/// Space around the board between its corner supports\nlet pocket = 0.3mm",
      "/// Space between the board and the lid that holds it down\nlet hold = 0.2mm",
    ] : []),
    ...(plan.posts ? [
      "/// Radius of the posts for the lid screws\nlet lid_post = lid_bore / 2 + 1.6mm",
      "let lid_inset = max(lid_post, lid_head / 2 + 1.5mm)",
      "/// From the outer walls to the middle of a lid screw\nlet lid_seat = lid_inset + 0.293 * max(corner - lid_inset, 0mm)",
    ] : []),
    ...(plan.tabs ? [
      "/// Width of a mounting tab\nlet tab_width = 2 * tab_hole + 4mm",
      "/// How far a mounting tab stands out from the wall\nlet tab_out = tab_width + 0.5mm",
    ] : []),
  ].join("\n\n");
}

/* ---- the rules */

const isAlongX = (wallId) => WALLS.find((own) => own.id === wallId).along === "x";

/** The expressions for the rectangle that an opening takes up */
function extentOf({ shape }, i) {
  const name = (key) => `opening_${i + 1}_${key}`;
  if (shape === "notch") return { at: name("at"), width: name("width"), low: `height - ${name("depth")}`, high: "height" };
  const [width, high] = shape === "round" ? [name("diameter"), name("diameter")] : [name("width"), name("height")];
  return { at: name("at"), width, low: `board_top + ${name("above")}`, high: `board_top + ${name("above")} + ${high}` };
}

function openingRules(plan) {
  const { openings, posts } = plan;
  if (openings.length === 0) return [];
  const insets = [
    "max(corner, wall + lip_wall)",
    ...(posts ? ["lid_seat + lid_post + printer.gap(fit) + lip_wall"] : []),
    ...(isSupports(plan) ? ["wall + clearance + grip"] : []),
  ];
  const own = openings.flatMap((opening, i) => {
    const { at, width, low, high } = extentOf(opening, i);
    const rule = (condition, problem) => `    require ${condition}, "opening ${i + 1} ${problem}"`;
    return [
      rule(`abs(${at}) + ${width} / 2 <= ${isAlongX(opening.wall) ? "width" : "depth"} / 2 - wall_end - 1mm + slack`, "runs into a corner, a post or a support"),
      rule(`${low} >= wall + 1mm - slack`, "reaches the floor"),
      ...(isAboveBoard(opening) ? [rule(`${high} <= height - lip + slack`, "reaches the lid lip")] : []),
    ];
  });
  const pairs = openings.flatMap((one, i) => openings.slice(i + 1).flatMap((other, k) => {
    if (one.wall !== other.wall) return [];
    const [a, b] = [extentOf(one, i), extentOf(other, i + 1 + k)];
    const between = one.shape === "notch" && other.shape === "notch" ? "2.5mm" : "1mm";
    return [`    require abs(${a.at} - ${b.at}) >= (${a.width} + ${b.width}) / 2 + ${between} - slack || max(${a.low}, ${b.low}) >= min(${a.high}, ${b.high}) + ${between} - slack, "openings ${i + 1} and ${i + 2 + k} overlap"`];
  }));
  return [
    "    // what stands at both ends of a wall, seen from outside",
    `    let wall_end = ${insets.reduce((all, one) => `max(${all}, ${one})`)}`,
    ...own,
    ...pairs,
  ];
}

function rules(plan) {
  const { bed, posts, tabs, mount } = plan;
  const offset = (axis) => (mount.isOffset ? ` + 2 * abs(offset_${axis})` : "");
  const beside = (axis) => `(room_${axis} - hole_${axis}) / 2${mount.isOffset ? ` - abs(offset_${axis})` : ""}`;
  return [
    `    require max(width${tabs ? " + 2 * tab_out" : ""}, depth) <= ${len(bed)} + slack, "the box is larger than the printer bed"`,
    `    require clearance >= 0.3 * inner_corner + 0.3mm - slack, "the board touches the rounded inside corners"`,
    ...(isHoles(plan) ? [
      `    let (beside_x, beside_y) = (${beside("x")}, ${beside("y")})`,
      `    let into_corner = hypot(max(inner_corner - beside_x, 0mm), max(inner_corner - beside_y, 0mm))`,
      `    require hole_x${offset("x")} + pilot + 1mm <= board_length + slack, "the mounting holes are too far apart along x"`,
      `    require hole_y${offset("y")} + pilot + 1mm <= board_width + slack, "the mounting holes are too far apart along y"`,
      `    require min(hole_x, hole_y) >= 2 * post + 0.5mm - slack, "the standoffs touch each other"`,
      `    require min(beside_x, beside_y) >= post + 0.5mm - slack, "the standoffs touch the walls"`,
      `    require into_corner + post + 0.5mm <= max(inner_corner, post + 0.5mm) + slack, "the standoffs touch the rounded inside corners"`,
    ] : []),
    ...(isSupports(plan) ? [`    require 2 * grip + 8mm <= min(board_length, board_width) + slack, "the board supports are too large for this board"`] : []),
    ...(posts ? [
      `    let post_to_board = hypot(max(wall + clearance - lid_seat, 0mm), max(wall + clearance - lid_seat, 0mm))`,
      `    require post_to_board >= lid_post + 0.5mm - slack, "the lid screw posts touch the board"`,
      ...(isHoles(plan) ? [
        `    let post_to_standoff = hypot(max(wall + beside_x - lid_seat, 0mm), max(wall + beside_y - lid_seat, 0mm))`,
        `    require post_to_standoff >= lid_post + post + 0.5mm - slack, "the lid screw posts touch the standoffs"`,
      ] : []),
      `    require wall >= (lid_head - lid_hole) / 2 + 0.6mm - slack, "the lid is too thin for the screw heads"`,
      `    require lid_bore_depth <= height - wall + slack, "the lid screws reach the floor"`,
    ] : []),
    ...(tabs ? [`    require ${tabs.count === 4 ? "2 * tab_width + 1mm" : "tab_width"} <= depth - 2 * corner + slack, "the mounting tabs do not fit on the side walls"`] : []),
    ...openingRules(plan),
  ].join("\n");
}

/* ---- the shape */

const CORNERS = "[(-1, -1), (1, -1), (-1, 1), (1, 1)]";

const POST_ROOM = `
    // the corners of the room stay solid for the lid screws
    let lid_blocks = for (x, y) in ${CORNERS} {
        rounded_rectangle(
            width: 2 * (lid_seat + lid_post),
            height: 2 * (lid_seat + lid_post),
            radius: lid_post,
            at: (x * width / 2, y * depth / 2),
        )?
    }
    let room = room.cut_all(lid_blocks)?
    let lid_screws = for (x, y) in ${CORNERS} { (x * (width / 2 - lid_seat), y * (depth / 2 - lid_seat)) }`;

const STANDOFFS = `
    // the standoffs start inside the floor, so they become one piece with it
    let (x, y) = (hole_x / 2, hole_y / 2)
    let posts = for at in [(-x, -y), (x, -y), (-x, y), (x, y)] {
        let hole = circle(radius: printer.hole(pilot) / 2, at)?
        circle(radius: post, at)?.with_holes([hole])?.extrude(wall / 2 + mount_height, on: level(wall / 2)?)?
    }
    let shell = shell.join_all(posts)?
`;

const OFFSET_STANDOFFS = STANDOFFS
  .replace("let (x, y) = (hole_x / 2, hole_y / 2)", "let (left, right) = (offset_x - hole_x / 2, offset_x + hole_x / 2)\n    let (front, back) = (offset_y - hole_y / 2, offset_y + hole_y / 2)")
  .replace("[(-x, -y), (x, -y), (-x, y), (x, y)]", "[(left, front), (right, front), (left, back), (right, back)]");

const SUPPORTS = `
    // a ledge below each corner of the board, with sides that keep it in place. Both start inside the walls
    let within_walls = rounded_rectangle(width: room_x + wall, height: room_y + wall, radius: inner_corner + wall / 2)?
    let between_supports = rectangle(width: board_length - 2 * grip, height: depth)?
        .join(rectangle(width, height: board_width - 2 * grip)?)?
    let supports = within_walls.cut(between_supports)?
    let sides = supports.cut(rectangle(width: board_length + 2 * pocket, height: board_width + 2 * pocket)?)?
    let shell = shell.join_all([
        supports.extrude(wall / 2 + mount_height, on: level(wall / 2)?)?,
        sides.extrude(board_top - wall / 2, on: level(wall / 2)?)?,
    ])?
`;

const LID_BORES = `
    let shell = for (x, y) in lid_screws with shell = shell {
        shell.drill(at: (x, y, height), way: -Z, radius: printer.hole(lid_bore) / 2, depth: lid_bore_depth)?
    }
`;

function tabShape({ count }) {
  const [head, y] = count === 2
    ? ["for side in [-1, 1]", "0mm"]
    : [`for (side, end) in ${CORNERS}`, "end * tab_y"];
  return `
    // mounting tabs, level with the floor and joined to it through the wall
    let inside_wall = rounded_rectangle(width: width - 2mm, height: depth - 2mm, radius: corner - 1mm)?
${count === 4 ? "    let tab_y = depth / 2 - corner - tab_width / 2\n" : ""}    let tabs = ${head} {
        let hole = circle(radius: printer.hole(tab_hole) / 2, at: (side * (width + tab_width + 1mm) / 2, ${y}))?
        rounded_rectangle(width: 2 * tab_out, height: tab_width, radius: tab_width / 2 - 0.1mm, at: (side * width / 2, ${y}))?
            .cut(inside_wall)?
            .with_holes([hole])?
            .extrude(wall + 0.6mm)?
    }
    let shell = shell.join_all(tabs)?
`;
}

function openingShape({ shape }, i) {
  const name = (key) => `opening_${i + 1}_${key}`;
  if (shape === "notch") {
    return `rounded_rectangle(width: ${name("width")}, height: 2 * ${name("depth")}, radius: 2mm, at: (${name("at")}, height))?`;
  }
  if (shape === "round") {
    return `circle(radius: ${name("diameter")} / 2, at: (${name("at")}, board_top + ${name("above")} + ${name("diameter")} / 2))?`;
  }
  const middle = `(${name("at")}, board_top + ${name("above")} + ${name("height")} / 2)`;
  return `rounded_rectangle(width: ${name("width")}, height: ${name("height")}, radius: 0.8mm, at: ${middle})?`;
}

function openingCuts({ openings }) {
  if (openings.length === 0) return "";
  const cuts = openings.map((own, i) => `        through_${own.wall}(${openingShape(own, i)})?,`).join("\n");
  return `
    // the openings. A notch is open at the rim
    let shell = shell.cut_all([
${cuts}
    ])?
`;
}

const NOTCH_IN_LIP = {
  front: (i) => `(opening_${i}_at, -room_y / 2, height)`,
  back: (i) => `(opening_${i}_at, room_y / 2, height)`,
  left: (i) => `(-room_x / 2, opening_${i}_at, height)`,
  right: (i) => `(room_x / 2, opening_${i}_at, height)`,
};

function lipGaps({ openings }) {
  const gaps = openings.flatMap(({ shape, wall }, i) => {
    if (shape !== "notch") return [];
    const [along, across] = [`opening_${i + 1}_width + 1mm`, "2 * (gap + lip_wall + 1mm)"];
    const [width, depth] = isAlongX(wall) ? [along, across] : [across, along];
    return [`        box(width: ${width}, depth: ${depth}, height: 2 * height, center: ${NOTCH_IN_LIP[wall](i + 1)})?,`];
  });
  if (gaps.length === 0) return "";
  return `
    // the lip stops on both sides of a notch
    let ring = ring.cut_all([
${gaps.join("\n")}
    ])?
`;
}

const HOLD_DOWNS = `
    // the lid reaches down to the corners of the board and holds it in its supports
    let above_board = board_top + hold
    let hold_downs = lip_outline.cut(between_supports)?
        .extrude(height + wall / 2 - above_board, on: level(above_board)?)?
    let lid = lid.join(hold_downs)?
`;

const LID_HOLES = `
    let lid = for (x, y) in lid_screws with lid = lid {
        let head = DrillHead.Countersink(lid_head / 2, 90deg)
        lid.drill(at: (x, y, height + wall), way: -Z, radius: printer.hole(lid_hole) / 2, head)?
    }
`;

function vents(plan) {
  const lengths = [
    `lip_y - 2 * lip_wall - 4mm${plan.posts ? " - 2 * (lid_seat + lid_post - wall)" : ""}`,
    "40mm",
    ...(isSupports(plan) ? ["board_width - 2 * grip - 2mm"] : []),
  ];
  return `
    // vent slots inside the lip
    let count = min(floor((lip_x - 2 * lip_wall - 6mm) / 5mm) + 1, 12)
    let slot = ${lengths.reduce((all, one) => `min(${all}, ${one})`)}
    let slots = for i in 0..count {
        let at = ((i - (count - 1) / 2) * 5mm, 0mm)
        rounded_rectangle(width: 2mm, height: slot, radius: 1mm, at)?.extrude(wall + 2mm, on: level(height - 1mm)?)?
    }
    let lid = lid.cut_all(slots)?
`;
}

const THROUGH = {
  front: "FRONT.moved((0mm, wall + 0.3mm - depth / 2, 0mm))",
  back: "FRONT.moved((0mm, depth / 2 + 1mm, 0mm))",
  left: "SIDE.moved((-width / 2 - 1mm, 0mm, 0mm))",
  right: "SIDE.moved((width / 2 - wall - 0.3mm, 0mm, 0mm))",
};

function throughWalls({ openings }) {
  const used = WALLS.filter(({ id }) => openings.some((own) => own.wall === id));
  return used.map(({ id }) => `
/// What an outline cuts out of the ${id} wall. It ends before the standoffs, which keep 0.5 mm away
fn through_${id}(outline: Loop) -> Result<Solid> {
    outline.extrude(wall + 1.3mm, on: ${THROUGH[id]}?)
}
`).join("");
}

const lidHeight = ({ wall, lip, mount, assembledHeight, boardTop }) =>
  (mount.kind === "supports" ? assembledHeight - boardTop - units(0.2) : wall + lip);

/** The program for a plan without problems */
export function fcadSource(plan) {
  const { board, mount, posts, tabs, hasVents, bed, footprint, outside } = plan;
  const space = `(${len(bed)}, ${len(bed)}, ${len(bed)})`;
  const near = (length) => `between ${mm(length - 2)}mm and ${mm(length + 2)}mm`;
  const mountShape = { standoffs: mount.isOffset ? OFFSET_STANDOFFS : STANDOFFS, supports: SUPPORTS, loose: "" }[mount.kind];
  return `//! Electronics project box with a matching lid for a ${mm(board.length)} x ${mm(board.width)} mm board

${inputs(plan)}

${sizes(plan)}

fn build() -> Result<Design> {
${rules(plan)}

    let outline = rounded_rectangle(width, height: depth, radius: corner)?
    let room = rounded_rectangle(width: room_x, height: room_y, radius: inner_corner)?${posts ? `\n${POST_ROOM}` : ""}
    // a bevel around the bottom. The other end of the beveled block lies above the rim
    let shell = outline.extrude(height)?
        .common(outline.extrude_beveled(height + 2mm, bevel: 0.8mm)?)?
        .cut(room.extrude(height, on: level(wall)?)?)?
${mountShape}${posts ? LID_BORES : ""}${tabs ? tabShape(tabs) : ""}${openingCuts(plan)}
    // the lip is smaller than the inside of the box by the gap of the chosen fit
    let gap = printer.gap(fit)
    let lip_outline = room.offset(-gap)?
    let ring = lip_outline.cut(room.offset(-gap - lip_wall)?)?.extrude(lip + wall / 2, on: level(height - lip)?)?
${lipGaps(plan)}
    let lid = outline.extrude(wall, on: level(height)?)?
        .common(outline.extrude_beveled(wall + 2mm, bevel: 0.8mm, on: level(height - 2mm)?)?)?
        .join(ring)?
${mount.kind === "supports" ? HOLD_DOWNS : ""}${posts ? LID_HOLES : ""}${hasVents ? `
    let lip_x = room_x - 2 * gap
    let lip_y = room_y - 2 * gap${vents(plan)}` : ""}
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
${throughWalls(plan)}
test "box and lid sizes" {
    holds
    part count is 2
    size x of "box" ${near(footprint.x)}
    size y of "box" ${near(footprint.y)}
    size z of "box" ${near(outside.z)}
    size x of "lid" ${near(outside.x)}
    size z of "lid" ${near(lidHeight(plan))}
}
`;
}
