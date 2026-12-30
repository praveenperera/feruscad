import { mm, units } from "./config.js";
import { labelFor } from "./label.js";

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

export function planGuide(config) {
  const { pull, offset, diameter, lipThickness, thickness, lipDepth, bed, stop } = config;
  const spacing = pull.kind === "bar" ? pull.spacing : 0;
  const free = Math.max((LEAST_WIDTH - spacing) / 2, diameter / 2 + RIM);
  const left = stop?.left ? stop.distance + lipThickness : free;
  const right = stop?.right ? stop.distance + lipThickness : free;
  const width = left + spacing + right;
  const center = (left - right) / 2;
  const holes = spacing ? [center - spacing / 2, center + spacing / 2] : [center];
  const front = offset + diameter / 2 + RIM;
  const depth = front + lipThickness;
  const maxWidth = Math.max(bed, Math.floor(bed * Math.SQRT2) - depth);
  const margin = (stopped) => stopped ? stop.distance + lipThickness : diameter / 2 + RIM;
  const remaining = maxWidth - margin(stop?.left) - margin(stop?.right);
  return {
    ...config,
    holes,
    width,
    center,
    front,
    depth,
    height: thickness + lipDepth,
    placement: placeOn(bed, width, depth),
    widestSpacing: Math.floor(remaining / units(1)) * units(1),
    label: labelFor(config, width),
  };
}

export function fileName({ pull, offset, stop, sleeve, label }) {
  const kind = pull.kind === "knob" ? "knob" : `${mm(pull.spacing)}mm`;
  const side = !stop ? "" : stop.left && stop.right ? "both" : stop.left ? "left" : "right";
  const corner = stop ? `-${side}-${mm(stop.distance)}mm` : "";
  const seat = sleeve ? `-sleeve-${mm(sleeve.outer)}x${mm(sleeve.depth)}mm` : "";
  return `pull-drill-guide-${kind}-offset-${mm(offset)}mm${corner}${seat}${label.kind === "engraved" ? "-label" : ""}`;
}
