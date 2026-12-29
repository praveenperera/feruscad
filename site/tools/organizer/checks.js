import { mm } from "./config.js";
import { partTitle } from "./layout.js";

const EVIDENCE = /\s*\[evidence:[^\]]*\]/g;

const rounded = (value) => String(Math.round(value * 100) / 100);

function readLines(text) {
  return text.split("\n").flatMap((line) => {
    const found = /^(holds|warns|fails|not_clear)\s+([a-z-]+)(?::([^:]+))?:\s*(.*)$/.exec(line.trim());
    return found ? [{ verdict: found[1], kind: found[2], part: found[3] ?? "", detail: found[4].replace(EVIDENCE, "") }] : [];
  });
}

/** A check that needs attention, for somebody who prints and does not read logs */
function inWords({ kind, part, detail }, plan) {
  const name = part.split("+").map(partTitle).join(" and ");
  const measured = /^(-?[\d.]+)mm\b/.exec(detail)?.[1];
  if (kind === "body-width") {
    return `${name} has a spot that is only ${measured ? `${rounded(Number(measured))} mm` : "a little"} thick, and a slicer may leave it out. Use thicker walls and dividers.`;
  }
  if (kind === "size") {
    const { bed } = plan;
    return `${name} is ${measured ? `${rounded(Number(measured))} mm` : "too large"} along one side, more than the ${mm(bed.width)} × ${mm(bed.depth)} × ${mm(bed.height)} mm print area.`;
  }
  if (kind === "bed") {
    const { bed } = plan;
    return `${name} does not fit on the ${mm(bed.width)} × ${mm(bed.depth)} × ${mm(bed.height)} mm bed.`;
  }
  if (kind === "bodies") return `${name} comes apart into separate pieces. Use thicker walls or a thicker floor.`;
  const plates = /uses (\d+) plates.* up to (\d+)/.exec(detail);
  if (plates) return `This takes ${plates[1]} print plates, and one file holds up to ${plates[2]}. Use a larger printer or a smaller drawer.`;
  if (kind === "overlap") return `${name} share material.`;
  return `${name ? `${name}: ` : ""}${detail}`;
}

/** What the checks of a build found: first what is wrong, then what was measured */
export function readChecks(summary, plan) {
  const lines = readLines(summary.check_text ?? "");
  const holds = (kind) => {
    const own = lines.filter((line) => line.kind === kind);
    return own.length > 0 && own.every((line) => line.verdict === "holds");
  };
  const failed = lines.filter((line) => line.verdict === "fails" || line.verdict === "not_clear").map((line) => inWords(line, plan));
  const problems = failed.length > 0 ? failed : (summary.errors ?? []).filter(Boolean).map((error) => error.split("\n")[0].replace(/^error(?:\[\w+\])?:\s*/, ""));
  const warnings = lines.filter((line) => line.verdict === "warns").map((line) => inWords(line, plan));
  const isOne = plan.parts.length === 1;
  const thing = plan.mode === "grid" ? "bin" : "tray";
  const each = isOne ? `The ${thing}` : `Each ${thing}`;
  const { bed } = plan;
  const facts = [
    holds("size") && holds("bed") && `${each} fits the ${mm(bed.width)} × ${mm(bed.depth)} × ${mm(bed.height)} mm print area (${bed.label})`,
    holds("bodies") && `${each} is one solid piece`,
    holds("body-width") && "No wall thinner than 0.5 mm",
    holds("overhang") && holds("mid-air") && "No steep overhangs (>40°)",
    holds("closed") && holds("crossing") && "No open edges or self-intersecting faces",
    !isOne && holds("overlap") && `The ${thing}s do not overlap`,
  ].filter(Boolean);
  const parts = (summary.parts ?? []).map((part) => ({
    title: partTitle(part.name),
    size: `${part.bounds_mm.map(rounded).join(" × ")} mm`,
    volume: `${Math.round(part.volume_mm3 / 1000)} cm³`,
  }));
  return { problems, warnings, facts, parts };
}
