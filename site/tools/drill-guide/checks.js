import { mm, sizeText, units } from "./config.js";
import { readVerdicts } from "../verdicts.js";

function inWords({ kind, detail }) {
  if (kind === "body-width") return "A spot of the guide is so thin that a slicer may leave it out. Use a thicker lip or plate.";
  if (kind === "bed" || kind === "size") return "The guide does not fit on the printer bed.";
  if (kind === "bodies") return "The guide comes apart into separate pieces. Use a thicker lip or plate.";
  if (kind === "overhang" || kind === "mid-air") return "Part of the guide would need supports.";
  return detail;
}

/** What the checks of a build found: first what is wrong, then what was measured */
export function readChecks(summary, plan, unit) {
  const { holds, problems, warnings } = readVerdicts(summary, inWords);
  const bed = `${mm(plan.bed)} × ${mm(plan.bed)} mm bed`;
  const facts = [
    holds("bed") && (plan.placement === "diagonal" ? `Fits a ${bed} when it lies diagonally` : `Fits a ${bed}`),
    holds("contact") && holds("overhang") && holds("mid-air") && "Lies flat on the bed, with no overhangs that need supports",
    holds("bodies") && "One solid piece",
    holds("body-width") && "No wall thinner than 0.5 mm",
    holds("closed") && holds("crossing") && "No gaps or faults in the surface",
  ].filter(Boolean);
  const [part] = summary.parts ?? [];
  const parts = part
    ? [
      { title: "Guide", size: `${part.bounds_mm.map((own) => sizeText(units(own), unit)).join(" × ")} ${unit}` },
      { title: "Volume", size: `${Math.round(part.volume_mm3 / 1000)} cm³ if solid` },
    ]
    : [];
  return { problems, warnings, facts, parts };
}
