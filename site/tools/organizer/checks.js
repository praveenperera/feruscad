import { measure, units } from "./config.js";
import { partTitle } from "./layout.js";
import { readVerdicts } from "../verdicts.js";

function inWords({ kind, part, detail }, plan) {
  const { bed, unit } = plan;
  const { length, size } = measure(unit);
  const name = part.split("+").map(partTitle).join(" and ");
  const found = /^(-?[\d.]+)mm\b/.exec(detail)?.[1];
  const measured = found && length(units(Number(found)));
  if (kind === "body-width") {
    return `${name} has a spot that is only ${measured ?? "a little"} thick, and a slicer may leave it out. Use thicker walls and dividers.`;
  }
  const room = size(bed.width, bed.depth, bed.height);
  if (kind === "size") return `${name} is ${measured ?? "too large"} along one side, more than the ${room} print area.`;
  if (kind === "bed") return `${name} does not fit on the ${room} bed.`;
  if (kind === "bodies") return `${name} comes apart into separate pieces. Use thicker walls or a thicker floor.`;
  const plates = /uses (\d+) plates.* up to (\d+)/.exec(detail);
  if (plates) return `This takes ${plates[1]} print plates, and one file holds up to ${plates[2]}. Use a larger printer or a smaller drawer.`;
  if (kind === "overlap") return `${name} share material.`;
  return `${name ? `${name}: ` : ""}${detail}`;
}

/** The pocket depths that somebody set, by object */
function depthsInWords({ parts, unit }) {
  const depths = new Map(parts.flatMap((part) => part.pockets)
    .filter((pocket) => pocket.object && pocket.down !== null)
    .map((pocket) => [pocket.object, pocket.down]));
  return [...depths].map(([object, down]) => `${object.name} ${measure(unit).length(down)}`).join(", ");
}

/** What the checks of a build found: first what is wrong, then what was measured */
export function readChecks(summary, plan) {
  const { holds, problems, warnings } = readVerdicts(summary, (line) => inWords(line, plan));
  const isOne = plan.parts.length === 1;
  const thing = plan.mode === "grid" ? "bin" : "tray";
  const each = isOne ? `The ${thing}` : `Each ${thing}`;
  const { bed, unit } = plan;
  const { length, size } = measure(unit);
  const depths = depthsInWords(plan);
  const scoops = plan.parts.reduce((sum, part) => sum + part.scoops.length, 0);
  const facts = [
    holds("size") && holds("bed") && `${each} fits the ${size(bed.width, bed.depth, bed.height)} print area (${bed.label})`,
    holds("bodies") && `${each} is one solid piece`,
    holds("body-width") && `No wall thinner than ${length(units(0.5))}`,
    holds("overhang") && holds("mid-air") && "No steep overhangs (>40°)",
    holds("closed") && holds("crossing") && "No open edges or self-intersecting faces",
    !isOne && holds("overlap") && `The ${thing}s do not overlap`,
    depths && `Pocket depths: ${depths}`,
    scoops > 0 && `${scoops} finger ${scoops === 1 ? "scoop" : "scoops"}`,
  ].filter(Boolean);
  const parts = (summary.parts ?? []).map((part) => ({
    title: partTitle(part.name),
    size: size(...part.bounds_mm.map(units)),
    volume: `${Math.round(part.volume_mm3 / 1000)} cm³`,
  }));
  return { problems, warnings, facts, parts };
}
