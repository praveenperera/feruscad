import { mm } from "./config.js";

const rounded = (value) => String(Math.round(value * 100) / 100);

function readLines(text) {
  return text.split("\n").flatMap((line) => {
    const found = /^(holds|warns|fails|not_clear)\s+([a-z-]+)(?::[^:]+)?:\s*(.*)$/.exec(line.trim());
    return found ? [{ verdict: found[1], kind: found[2], detail: found[3].replace(/\s*\[evidence:[^\]]*\]/g, "") }] : [];
  });
}

/** A check that needs attention, for somebody who prints and does not read logs */
function inWords({ kind, detail }) {
  if (kind === "body-width") return "A spot of the guide is so thin that a slicer may leave it out. Use a thicker lip or plate.";
  if (kind === "bed" || kind === "size") return "The guide does not fit on the printer bed.";
  if (kind === "bodies") return "The guide comes apart into separate pieces. Use a thicker lip or plate.";
  if (kind === "overhang" || kind === "mid-air") return "Part of the guide would need supports.";
  return detail;
}

/** What the checks of a build found: first what is wrong, then what was measured */
export function readChecks(summary, plan) {
  const lines = readLines(summary.check_text ?? "");
  const holds = (kind) => {
    const own = lines.filter((line) => line.kind === kind);
    return own.length > 0 && own.every((line) => line.verdict === "holds");
  };
  const failed = lines.filter((line) => line.verdict === "fails" || line.verdict === "not_clear").map(inWords);
  const problems = failed.length > 0
    ? failed
    : (summary.errors ?? []).filter(Boolean).map((error) => error.split("\n")[0].replace(/^error(?:\[\w+\])?:\s*/, ""));
  const warnings = lines.filter((line) => line.verdict === "warns").map(inWords);
  const bed = `${mm(plan.bed)} × ${mm(plan.bed)} mm bed`;
  const facts = [
    holds("bed") && (plan.placement === "diagonal" ? `Fits a ${bed} when it lies diagonally` : `Fits a ${bed}`),
    holds("contact") && holds("overhang") && holds("mid-air") && "Lies flat on the bed, with no overhangs that need supports",
    holds("bodies") && "One solid piece",
    holds("body-width") && "No wall thinner than 0.5 mm",
    holds("closed") && holds("crossing") && "No gaps or faults in the surface",
  ].filter(Boolean);
  const [part] = summary.parts ?? [];
  const measures = part
    ? [
      { title: "Guide", size: `${part.bounds_mm.map(rounded).join(" × ")} mm` },
      { title: "Volume", size: `${Math.round(part.volume_mm3 / 1000)} cm³ if solid` },
    ]
    : [];
  return { problems, warnings, facts, measures };
}
