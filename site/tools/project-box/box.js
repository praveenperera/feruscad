import { LENGTHS, WALLS, openingField, openingName, units } from "./config.js";

/** These match the constants in the .fcad file */
export const LIP_WALL = units(2);
export const NOTCH_ROUND = units(2);
export const SLOT_ROUND = units(0.8);
const STANDOFF_WALL = units(2);
export const PILOT_SHARE = 0.84;
const SPACE_AROUND_STANDOFF = units(0.5);
const EDGE_OF_BOARD = units(0.5);
const LEAST_INNER_CORNER = units(0.5);
const CORNER_STEP = units(0.1);
const CLEARANCE_STEP = units(0.1);
const BETWEEN_PARTS = units(5);

/** An opening ends at least this far from corners, the floor and other openings */
const AROUND_OPENING = units(1);
/** The lid lip needs a piece of its own between two rim notches */
const BETWEEN_NOTCHES = units(2.5);

/** Around the board in its corner supports, and between the board and the lid that holds it down */
const POCKET_GAP = units(0.3);
const HOLD_GAP = units(0.2);
const FREE_BETWEEN_SUPPORTS = units(8);

const BORE_WALL = units(1.6);
const BESIDE_SCREW_HEAD = units(1.5);
const BELOW_SCREW_HEAD = units(0.6);
const DEEPEST_PILOT = units(10);
const BELOW_INSERT = units(2);
const THREAD_SHARE = 1.5;
/** How far a point on the diagonal of a rounded corner moves in to keep its distance from the outline */
const DIAGONAL_SHARE = 0.293;

const MOST_BRIDGE = units(20);
const MOST_ROUND_ROOF = units(8.5);

const innerCorner = (corner, wall) => Math.max(corner - wall, LEAST_INNER_CORNER);

/* ---- the lid screws */

/** The posts in the corners of the box. `seat` is the distance of a screw from both outer walls, `reach` that of the end of its post */
function postsOf({ lid, wall }, corner, roomHeight) {
  if (lid.kind !== "screws") return null;
  const { screw, thread } = lid;
  const isInsert = thread.kind === "insert";
  const bore = isInsert ? thread.bore : screw.size * PILOT_SHARE;
  const depth = isInsert ? thread.length + BELOW_INSERT : Math.min(DEEPEST_PILOT, roomHeight);
  const radius = bore / 2 + BORE_WALL;
  const inset = Math.max(radius, screw.head / 2 + BESIDE_SCREW_HEAD);
  const seat = inset + DIAGONAL_SHARE * Math.max(corner - inset, 0);
  return {
    screw, isInsert, bore, depth, radius, seat,
    reach: seat + radius,
    shortest: wall + (isInsert ? thread.length : THREAD_SHARE * screw.size),
    longest: wall + depth,
  };
}

/** The distance from a post to a point that lies `x` and `y` from the outer walls of a corner */
const fromPost = ({ seat, radius }, x, y) => Math.hypot(Math.max(x - seat, 0), Math.max(y - seat, 0)) - radius;

const roomOf = ({ board }, clearance) => ({ x: board.length + 2 * clearance, y: board.width + 2 * clearance });

/** From the middle of the standoff nearest to a corner to the two inner walls there */
const besideOf = ({ holeX, holeY, atX, atY }, room) => [(room.x - holeX) / 2 - Math.abs(atX), (room.y - holeY) / 2 - Math.abs(atY)];

function clearsPosts(clearance, config, posts, standoffs) {
  const edge = config.wall + clearance;
  if (fromPost(posts, edge, edge) < EDGE_OF_BOARD) return false;
  if (!standoffs) return true;
  const [x, y] = besideOf(standoffs, roomOf(config, clearance));
  return fromPost(posts, config.wall + x, config.wall + y) >= standoffs.radius + SPACE_AROUND_STANDOFF;
}

/** The least clearance from the asked one up that leaves room for the posts, or null when none does */
function fittingClearance(config, posts, standoffs) {
  if (!posts) return config.clearance;
  const most = units(LENGTHS.clearance.max);
  for (let clearance = config.clearance; clearance <= most; clearance = (Math.floor(clearance / CLEARANCE_STEP) + 1) * CLEARANCE_STEP) {
    if (clearsPosts(clearance, config, posts, standoffs)) return clearance;
  }
  return null;
}

/* ---- the corners */

/** Whether the board and the standoffs stay clear of the rounded inside corners */
function clearsCorners(corner, { wall, clearance }, room, standoffs) {
  const radius = innerCorner(corner, wall);
  if (clearance < 0.3 * radius + units(0.3)) return false;
  if (!standoffs) return true;
  const { radius: post } = standoffs;
  const [x, y] = besideOf(standoffs, room);
  const into = Math.hypot(Math.max(radius - x, 0), Math.max(radius - y, 0));
  return into + post + SPACE_AROUND_STANDOFF <= Math.max(radius, post + SPACE_AROUND_STANDOFF);
}

/** The largest radius up to the asked one that keeps the inside corners clear. The smallest one always does */
function fittingCorner(config, room, standoffs) {
  const least = units(LENGTHS.corner.min);
  let corner = config.corner;
  while (corner > least && !clearsCorners(corner, config, room, standoffs)) {
    corner = Math.max(least, (Math.ceil(corner / CORNER_STEP) - 1) * CORNER_STEP);
  }
  return corner;
}

/* ---- the openings */

/** An opening as the rectangle that it takes up. `at` runs along the wall from its middle, `low` and `high` from the ground up */
function placedOpening(opening, name, rim, boardTop) {
  const { shape, at } = opening;
  const width = shape === "round" ? opening.diameter : opening.width;
  if (shape === "notch") return { ...opening, name, at, width, low: rim - opening.depth, high: rim };
  const low = boardTop + opening.above;
  return { ...opening, name, at, width, low, high: low + (shape === "round" ? opening.diameter : opening.height) };
}

const wallOf = (id) => WALLS.find((own) => own.id === id);
const wallName = (id) => `${wallOf(id).name.toLowerCase()} wall`;

/** What an opening must not run into at the ends of its wall: how far in from outside that is, and its name */
function endsOfWalls({ wall, clearance, fit }, corner, posts, mount) {
  const ends = [{ inset: Math.max(corner, wall + LIP_WALL), name: "a corner" }];
  if (posts) ends.push({ inset: posts.reach + units(fit.gap) + LIP_WALL, name: "a lid screw post" });
  if (mount.kind === "supports") ends.push({ inset: wall + clearance + mount.grip, name: "a board support" });
  return ends.reduce((most, own) => (own.inset > most.inset ? own : most));
}

function openingProblems(opening, { outside, wall, lip, end }, text) {
  const { id, name, shape, at, width, low, high } = opening;
  const field = (key) => openingField(id, key);
  const across = field(shape === "round" ? "diameter" : "width");
  const problems = [];
  const most = Math.floor((wallOf(opening.wall).along === "x" ? outside.x : outside.y) - 2 * (end.inset + AROUND_OPENING));
  if (width > most) {
    problems.push({
      fields: [across],
      message: most > 0
        ? `${name} is ${text(width)} wide. The ${wallName(opening.wall)} has room for ${text(most)} between its corners.`
        : `The ${wallName(opening.wall)} has no room for an opening. Move it to another wall.`,
    });
  } else if (Math.abs(at) + width / 2 > most / 2) {
    problems.push({ fields: [field("at")], message: `${name} runs into ${end.name}. Move it to within ${text(Math.floor((most - width) / 2))} of the middle.` });
  }

  const floor = wall + AROUND_OPENING;
  if (shape === "notch") {
    const deepest = outside.z - floor;
    if (opening.depth > deepest) {
      problems.push({ fields: [field("depth")], message: `${name} is ${text(opening.depth)} deep. It can go down ${text(deepest)} before it reaches the floor.` });
    }
  } else if (high - low > outside.z - lip - floor) {
    problems.push({
      fields: [field(shape === "round" ? "diameter" : "height")],
      message: `${name} is ${text(high - low)} high. There is room for ${text(outside.z - lip - floor)} between the floor and the lid lip.`,
    });
  } else if (low < floor) {
    problems.push({ fields: [field("above")], message: `${name} reaches the floor. Raise it by ${text(floor - low)}.` });
  } else if (high > outside.z - lip) {
    problems.push({ fields: [field("above")], message: `${name} reaches the lid lip. Lower it by ${text(high - outside.z + lip)}, or use a rim notch.` });
  }

  return problems;
}

/** Two openings of one wall need material between them, on the side or above */
function pairProblems(openings, text) {
  return openings.flatMap((one, i) => openings.slice(i + 1).flatMap((other) => {
    if (one.wall !== other.wall) return [];
    const between = one.shape === "notch" && other.shape === "notch" ? BETWEEN_NOTCHES : AROUND_OPENING;
    const beside = Math.abs(one.at - other.at) - (one.width + other.width) / 2;
    const above = Math.max(one.low, other.low) - Math.min(one.high, other.high);
    if (beside >= between || above >= between) return [];
    const state = beside < 0 && above < 0 ? "overlap" : `need ${text(between)} of wall between them`;
    return [{
      fields: [openingField(other.id, "at"), openingField(one.id, "at")],
      message: `Openings ${one.name.replace(/\D/g, "")} and ${other.name.replace(/\D/g, "")} ${state}. Move one ${text(Math.ceil(between - beside))} along the ${wallName(one.wall)}.`,
    }];
  }));
}

/* ---- the mount, the lid, the tabs and the bed */

function standoffProblems({ holeX, holeY, atX, atY, pilot, radius }, { board }, room, text) {
  const problems = [];
  const leastHole = 2 * radius + SPACE_AROUND_STANDOFF;
  const axis = ({ spacing: key, offset: offsetKey }, name, spacing, offset, side, sideName, inside) => {
    const mostOnBoard = Math.floor(side - pilot - 2 * EDGE_OF_BOARD);
    const taken = spacing + 2 * Math.abs(offset);
    const mostInBox = inside - 2 * (radius + SPACE_AROUND_STANDOFF);
    if (spacing > mostOnBoard) {
      problems.push({
        fields: [key],
        message: mostOnBoard < leastHole
          ? `The ${text(side)} board ${sideName} leaves no room for two standoffs. Use a smaller screw or turn the board mount off.`
          : `Hole spacing ${name} is ${text(spacing)}. On a board ${sideName} of ${text(side)} it can be up to ${text(mostOnBoard)}.`,
      });
    } else if (taken > mostOnBoard) {
      const most = Math.floor((mostOnBoard - spacing) / 2);
      problems.push({ fields: [offsetKey], message: `Offset ${name} puts holes past the edge of the board. With ${text(spacing)} spacing it can be up to ${text(most)} either way.` });
    } else if (taken > mostInBox) {
      const missing = Math.ceil((taken - mostInBox) / 2);
      problems.push({ fields: [key, "clearance"], message: `The standoffs touch the walls along ${name}. Add ${text(missing)} of side clearance.` });
    } else if (spacing < leastHole) {
      problems.push({ fields: [key], message: `Hole spacing ${name} is ${text(spacing)}, and the standoffs run into each other. Use at least ${text(leastHole)}.` });
    }
  };
  axis({ spacing: "holeX", offset: "offsetX" }, "X", holeX, atX, board.length, "length", room.x);
  axis({ spacing: "holeY", offset: "offsetY" }, "Y", holeY, atY, board.width, "width", room.y);
  return problems;
}

function supportProblems({ grip }, { board }, text) {
  const most = Math.floor((Math.min(board.length, board.width) - FREE_BETWEEN_SUPPORTS) / 2);
  return grip > most
    ? [{ fields: ["grip"], message: `Corner grip is ${text(grip)}. On this board it can be up to ${text(most)}.` }]
    : [];
}

function postProblems(posts, clearance, { wall }, room, text) {
  if (!posts) return [];
  const { screw, depth } = posts;
  const problems = [];
  const leastLid = Math.ceil((screw.head - screw.hole) / 2 / 10) * 10 + BELOW_SCREW_HEAD;
  if (wall < leastLid) {
    problems.push({ fields: ["wall"], message: `The lid is ${text(wall)} thick. The head of an ${screw.id} screw needs ${text(leastLid)}. Use thicker walls${screw.id === "M3" ? " or M2.5 screws" : ""}.` });
  }
  if (clearance === null) {
    problems.push({ fields: ["clearance"], message: "The lid screw posts have no room beside the board. Use a smaller corner radius or a push-on lid." });
  }
  if (depth > room.z) {
    problems.push({ fields: ["headroom"], message: `A heat-set insert needs a bore ${text(depth)} deep. Add ${text(depth - room.z)} of component height.` });
  }
  return problems;
}

/** Flat ears on the left and the right wall. Two sit in the middle, four near the corners */
function tabsOf({ tabs, wall }, corner, outside) {
  if (!tabs) return null;
  const { screw, count } = tabs;
  const width = 2 * screw.hole + units(4);
  const far = outside.y / 2 - corner - width / 2;
  return {
    count, screw, width,
    hole: screw.hole,
    out: width + units(0.5),
    holeOut: width / 2 + units(0.5),
    thick: wall + units(0.6),
    places: count === 2 ? [0] : [-far, far],
  };
}

function tabProblems(tabs, corner, outside, text) {
  if (!tabs) return [];
  const { count, width, screw } = tabs;
  const straight = outside.y - 2 * corner;
  const needed = count === 2 ? width : 2 * width + units(1);
  if (needed <= straight) return [];
  const way = count === 4 ? "Use 2 tabs" : "Use a smaller corner radius";
  return [{
    fields: ["boardWidth"],
    message: `${count === 2 ? "A tab" : "Two tabs"} for ${screw.id} screws need${count === 2 ? "s" : ""} ${text(needed)} on each side wall, and ${text(straight)} is straight. ${way}${screw.id === "M3" ? "" : " or smaller screws"}.`,
  }];
}

function bedProblems(footprint, outside, bed, text) {
  const largest = Math.max(footprint.x, footprint.y);
  if (largest <= bed) return [];
  const isLength = footprint.x > bed;
  const tabs = isLength && footprint.x > outside.x ? " with its tabs" : "";
  return [{
    fields: [isLength ? "boardLength" : "boardWidth"],
    message: `The box is ${text(largest)} long${tabs}, ${text(largest - bed)} more than the ${text(bed)} printer bed.`,
  }];
}

/**
 * Whether the box and the lid share a plate, when each may take a quarter turn like in the exporter.
 * Both fit the bed alone, so their long sides may lie side by side and only the short ones add up
 */
const fitsOnePlate = (box, lid, bed) => Math.min(box.x, box.y) + BETWEEN_PARTS + Math.min(lid.x, lid.y) <= bed;

function openingNotes(openings, text) {
  const wide = openings.filter((own) => own.shape === "slot" && own.width > MOST_BRIDGE);
  const round = openings.filter((own) => own.shape === "round" && own.diameter > MOST_ROUND_ROOF);
  return [
    ...wide.map((own) => `${own.name} is wider than ${text(MOST_BRIDGE)}. Its top edge needs supports.`),
    ...round.map((own) => `${own.name} is a large round hole. Its top edge may print rough without supports.`),
  ];
}

/**
 * Works out every size of the box and the lid. `text` writes a length in the unit of the reader.
 * The plan has `problems` when the sizes do not go together. The .fcad file refuses the same sizes
 */
export function planBox(config, text) {
  const { board, headroom, wall, lip, fit, bed, tabs: tabChoice } = config;
  const mountHeight = config.mount.height ?? 0;
  const mount = config.mount.kind === "standoffs"
    ? { ...config.mount, radius: config.mount.screw.size / 2 + STANDOFF_WALL, pilot: config.mount.screw.size * PILOT_SHARE }
    : config.mount;
  const standoffs = mount.kind === "standoffs" ? mount : null;
  const roomHeight = mountHeight + headroom + lip;

  const corner = fittingCorner(config, roomOf(config, config.clearance), standoffs);
  const posts = postsOf(config, corner, roomHeight);
  const fitting = fittingClearance(config, posts, standoffs);
  const clearance = fitting ?? config.clearance;
  const room = { ...roomOf(config, clearance), z: roomHeight };
  const outside = { x: room.x + 2 * wall, y: room.y + 2 * wall, z: room.z + wall };
  const tabs = tabsOf(config, corner, outside);
  const footprint = { x: outside.x + 2 * (tabs?.out ?? 0), y: outside.y };
  const boardAt = wall + mountHeight;
  const openings = config.openings.map((own, i) =>
    placedOpening(own, openingName(config.openings, i), outside.z, boardAt + board.thickness));
  const end = endsOfWalls({ ...config, clearance }, corner, posts, mount);
  const frame = { outside, wall, lip, end };

  const problems = [
    ...(standoffs ? standoffProblems(standoffs, config, room, text) : []),
    ...(mount.kind === "supports" ? supportProblems(mount, config, text) : []),
    ...postProblems(posts, fitting, config, room, text),
    ...openings.flatMap((own) => openingProblems(own, frame, text)),
    ...pairProblems(openings, text),
    ...tabProblems(tabs, corner, outside, text),
    ...bedProblems(footprint, outside, bed, text),
  ];
  const isSideBySide = fitsOnePlate(footprint, outside, bed);
  const notes = problems.length > 0 ? [] : [
    ...(corner < config.corner ? [`Corner radius reduced from ${text(config.corner)} to ${text(corner)} to clear the board and standoffs.`] : []),
    ...(clearance > config.clearance ? [`Side clearance raised from ${text(config.clearance)} to ${text(clearance)} to make room for the lid screws.`] : []),
    ...openingNotes(openings, text),
    ...(isSideBySide ? [] : ["The box and lid do not fit side by side on the bed. The .3mf puts them on two plates."]),
  ];

  return {
    board, clearance, headroom, wall, corner, lip, bed, mount, openings, posts, tabs, room, outside, footprint, isSideBySide, problems, notes,
    fit: { ...fit, gap: units(fit.gap) },
    innerCorner: innerCorner(corner, wall),
    hasVents: config.hasVents,
    assembledHeight: outside.z + wall,
    boardAt,
    boardTop: boardAt + board.thickness,
    fits: problems.length === 0,
  };
}

/** The corners that carry a board without holes: how far they run in from the inner walls, and where the lid stops above the board */
export function supportsOf({ mount, clearance, boardAt, boardTop }) {
  return { reach: clearance + mount.grip, pocket: POCKET_GAP, from: boardAt, to: boardTop, holdAt: boardTop + HOLD_GAP };
}

/** The longest screw that the board takes before it meets the floor */
export const longestScrew = ({ mount, board }) => mount.height + board.thickness;

const VENT_WIDTH = units(2);
const VENT_PITCH = units(5);
const VENT_LENGTH = units(40);
const MOST_VENTS = 12;
const BESIDE_VENTS = units(2);

/** The slots of the lid, as the .fcad file works them out */
export function ventsOf({ room, fit, wall, posts, mount, board }) {
  const inside = (side) => side - 2 * (fit.gap + LIP_WALL + BESIDE_VENTS);
  const count = Math.min(Math.floor((inside(room.x) - VENT_WIDTH) / VENT_PITCH) + 1, MOST_VENTS);
  const lengths = [inside(room.y) - (posts ? 2 * (posts.reach - wall) : 0), VENT_LENGTH];
  if (mount.kind === "supports") lengths.push(board.width - 2 * mount.grip - BESIDE_VENTS);
  return {
    length: Math.min(...lengths),
    places: Array.from({ length: count }, (_, i) => (i - (count - 1) / 2) * VENT_PITCH),
  };
}
