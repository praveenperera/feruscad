import { mm, units } from "./config.js";

/** Added to the drill bit, so that it turns in a printed hole */
export const HOLE_CLEARANCE = units(0.3);
/** Plastic around each hole */
export const RIM = units(8);
/** A shorter guide rocks on the edge of the drawer */
export const LEAST_WIDTH = units(60);
export const CORNER_CUT = units(3);
export const NOTCH = { half: units(4), depth: units(3) };

/** A rectangle fits a square bed along its sides, or else turned by 45° if it fits at all */
function placeOn(bed, width, depth) {
  if (Math.max(width, depth) <= bed) return "straight";
  return (width + depth) * Math.SQRT1_2 <= bed ? "diagonal" : "none";
}

function widestSpacing(bed, depth, hole) {
  const width = Math.max(bed, Math.floor(bed * Math.SQRT2) - depth);
  return Math.floor((width - hole - 2 * RIM) / units(1)) * units(1);
}

/** All sizes of the guide. The edge of the drawer or door meets the lip at 0, and the holes lie `offset` in front of it */
export function planGuide(config) {
  const { pull, offset, drill, lipThickness, thickness, lipDepth, bed } = config;
  const hole = drill + HOLE_CLEARANCE;
  const holes = pull.kind === "knob" ? [0] : [-pull.spacing / 2, pull.spacing / 2];
  const width = pull.kind === "knob" ? LEAST_WIDTH : Math.max(LEAST_WIDTH, pull.spacing + hole + 2 * RIM);
  const front = offset + hole / 2 + RIM;
  const depth = front + lipThickness;
  return {
    ...config,
    hole,
    holes,
    width,
    front,
    depth,
    height: thickness + lipDepth,
    placement: placeOn(bed, width, depth),
    widestSpacing: widestSpacing(bed, depth, hole),
  };
}

export function fileName({ pull, offset }) {
  const kind = pull.kind === "knob" ? "knob" : `${mm(pull.spacing)}mm`;
  return `pull-drill-guide-${kind}-offset-${mm(offset)}mm`;
}
