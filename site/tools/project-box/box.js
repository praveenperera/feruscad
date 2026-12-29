import { LENGTHS, units } from "./config.js";

/** These match the constants in the .fcad file */
export const LIP_WALL = units(2);
export const BOARD_THICKNESS = units(1.6);
export const NOTCH_ROUND = units(2);
const STANDOFF_WALL = units(2);
export const PILOT_SHARE = 0.84;
const SPACE_AROUND_STANDOFF = units(0.5);
const EDGE_OF_BOARD = units(0.5);
const BESIDE_NOTCH = units(1);
const LEAST_INNER_CORNER = units(0.5);
const CORNER_STEP = units(0.1);
const BETWEEN_PARTS = units(5);
const ARRANGED_FOR = units(256);

const innerCorner = (corner, wall) => Math.max(corner - wall, LEAST_INNER_CORNER);

/** Whether the board and the standoffs stay clear of the rounded inside corners */
function clearsCorners(corner, { wall, clearance }, room, standoffs) {
  const radius = innerCorner(corner, wall);
  if (clearance < 0.3 * radius + units(0.3)) return false;
  if (!standoffs) return true;
  const { holeX, holeY, radius: post } = standoffs;
  const into = Math.hypot(
    Math.max(radius - (room.x - holeX) / 2, 0),
    Math.max(radius - (room.y - holeY) / 2, 0),
  );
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

function standoffProblems({ holeX, holeY, pilot, radius }, { board }, room, text) {
  const problems = [];
  const leastHole = 2 * radius + SPACE_AROUND_STANDOFF;
  const axis = (key, name, spacing, side, sideName, inside) => {
    const mostOnBoard = Math.floor(side - pilot - 2 * EDGE_OF_BOARD);
    const mostInBox = inside - 2 * (radius + SPACE_AROUND_STANDOFF);
    if (spacing > mostOnBoard) {
      problems.push({
        fields: [key],
        message: mostOnBoard < leastHole
          ? `The ${text(side)} board ${sideName} leaves no room for two standoffs. Use a smaller screw or turn standoffs off.`
          : `Hole spacing ${name} is ${text(spacing)}. On a board ${sideName} of ${text(side)} it can be up to ${text(mostOnBoard)}.`,
      });
    } else if (spacing > mostInBox) {
      const missing = Math.ceil((spacing - mostInBox) / 2);
      problems.push({ fields: [key, "clearance"], message: `The standoffs touch the walls along ${name}. Add ${text(missing)} of side clearance.` });
    } else if (spacing < leastHole) {
      problems.push({ fields: [key], message: `Hole spacing ${name} is ${text(spacing)}, and the standoffs run into each other. Use at least ${text(leastHole)}.` });
    }
  };
  axis("holeX", "X", holeX, board.length, "length", room.x);
  axis("holeY", "Y", holeY, board.width, "width", room.y);
  return problems;
}

function notchProblems(notch, { wall }, corner, outside, text) {
  const problems = [];
  const reach = outside.x / 2 - Math.max(corner, wall + LIP_WALL) - BESIDE_NOTCH;
  const most = Math.floor(2 * reach);
  if (notch.width > most) {
    problems.push({ fields: ["notchWidth"], message: `The cable notch is ${text(notch.width)} wide. The front wall has room for ${text(most)} between its corners.` });
  } else if (Math.abs(notch.at) + notch.width / 2 > reach) {
    const far = text(Math.floor(reach - notch.width / 2));
    problems.push({ fields: ["notchAt"], message: `The cable notch runs into a corner. Move it to within ${far} of the middle.` });
  }
  const deepest = outside.z - wall - units(1);
  if (notch.depth > deepest) {
    problems.push({ fields: ["notchDepth"], message: `The cable notch is ${text(notch.depth)} deep. It can go down ${text(deepest)} before it reaches the floor.` });
  }
  return problems;
}

function bedProblems(outside, bed, text) {
  const largest = Math.max(outside.x, outside.y);
  if (largest <= bed) return [];
  const fields = outside.x > bed ? ["boardLength"] : ["boardWidth"];
  return [{ fields, message: `The box is ${text(largest)} long, ${text(largest - bed)} more than the ${text(bed)} print bed.` }];
}

/**
 * Works out every size of the box and the lid. `text` writes a length in the unit of the reader.
 * The plan has `problems` when the sizes do not go together. The .fcad file refuses the same sizes
 */
export function planBox(config, text) {
  const { board, clearance, headroom, wall, lip, fit, notch, bed } = config;
  const room = { x: board.length + 2 * clearance, y: board.width + 2 * clearance };
  const standoffs = config.standoffs && {
    ...config.standoffs,
    radius: config.standoffs.screw.size / 2 + STANDOFF_WALL,
    pilot: config.standoffs.screw.size * PILOT_SHARE,
  };
  room.z = (standoffs?.height ?? 0) + headroom + lip;
  const outside = { x: room.x + 2 * wall, y: room.y + 2 * wall, z: room.z + wall };
  const corner = fittingCorner(config, room, standoffs);

  const problems = [
    ...(standoffs ? standoffProblems(standoffs, config, room, text) : []),
    ...(notch ? notchProblems(notch, config, corner, outside, text) : []),
    ...bedProblems(outside, bed, text),
  ];
  const isSideBySide = 2 * Math.min(outside.x, outside.y) + BETWEEN_PARTS <= bed;
  const notes = [];
  if (problems.length === 0 && corner < config.corner) {
    notes.push(`Corner radius reduced from ${text(config.corner)} to ${text(corner)} to clear the board and standoffs.`);
  }
  if (problems.length === 0 && bed < ARRANGED_FOR) {
    notes.push(isSideBySide
      ? `The .3mf is arranged for a ${text(ARRANGED_FOR)} bed. Arrange the parts again in your slicer for the ${text(bed)} bed.`
      : `The box and lid do not fit side by side on the ${text(bed)} bed. Print them one at a time.`);
  } else if (problems.length === 0 && !isSideBySide) {
    notes.push("The box and lid do not fit side by side on the bed. The .3mf puts them on two plates.");
  }

  return {
    board, clearance, headroom, wall, corner, lip, notch, bed, standoffs, room, outside, isSideBySide, problems, notes,
    fit: { ...fit, gap: units(fit.gap) },
    innerCorner: innerCorner(corner, wall),
    hasVents: config.hasVents,
    assembledHeight: outside.z + wall,
    boardAt: wall + (standoffs?.height ?? 0),
    fits: problems.length === 0,
  };
}

/** Where the notch ends, measured up from the underside of the board */
export const notchAboveBoard = ({ outside, boardAt, notch }) => outside.z - notch.depth - boardAt;

/** The longest screw that a board of the usual thickness takes before it meets the floor */
export const longestScrew = (standoffHeight) => standoffHeight + BOARD_THICKNESS;

export const VENT_WIDTH = units(2);
const VENT_PITCH = units(5);
const VENT_LENGTH = units(40);
const MOST_VENTS = 12;

/** The slots of the lid, as the .fcad file works them out */
export function ventsOf({ room, fit }) {
  const inside = (side) => side - 2 * (fit.gap + LIP_WALL) - units(4);
  const count = Math.min(Math.floor((inside(room.x) - VENT_WIDTH) / VENT_PITCH) + 1, MOST_VENTS);
  return {
    length: Math.min(inside(room.y), VENT_LENGTH),
    places: Array.from({ length: count }, (_, i) => (i - (count - 1) / 2) * VENT_PITCH),
  };
}
