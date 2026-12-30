import { lengthText, units } from "./config.js";
import { contactText, STEEPEST } from "./shape.js";

const EVIDENCE = /\s*\[evidence:[^\]]*\]/g;

function readLines(text) {
  return text.split("\n").flatMap((line) => {
    const found = /^(holds|warns|fails|not_clear)\s+([a-z-]+)(?::([^:]+))?:\s*(.*)$/.exec(line.trim().replace(EVIDENCE, ""));
    return found ? [{ verdict: found[1], kind: found[2], detail: found[4] }] : [];
  });
}

/** A check that needs attention, for somebody who prints and does not read logs */
function inWords({ kind, detail }) {
  if (kind === "body-width") return "A wall is too thin to print reliably. Use thicker walls.";
  if (kind === "size" || kind === "bed") return "The adapter is larger than the print area. Use shorter collars or a shorter transition.";
  if (kind === "foot") return "The adapter is tall for its base and may tip over while it prints. Use a brim or shorter collars.";
  if (kind === "overhang" || kind === "mid-air") return "Part of the adapter needs supports. Use a longer transition.";
  return detail;
}

const rounded = (value) => Math.round(value * 10) / 10;

function endRow(name, end, unit) {
  const [own, other] = end.fit === "over" ? ["ID", "OD"] : ["OD", "ID"];
  const size = { ID: lengthText(end.innerDiameter, unit), OD: lengthText(end.outerDiameter, unit) };
  return {
    title: `${name}, ${end.fit === "over" ? "over port" : "inside hose"}`,
    size: `${own} ${size[own]} · ${other} ${size[other]}`,
  };
}

/** What the checks of a build found: first what is wrong, then what was measured */
export function readChecks(summary, shape, unit) {
  const lines = readLines(summary.check_text ?? "");
  const holds = (kind) => {
    const own = lines.filter((line) => line.kind === kind);
    return own.length > 0 && own.every((line) => line.verdict === "holds");
  };
  const failed = lines.filter((line) => line.verdict === "fails" || line.verdict === "not_clear").map(inWords);
  const problems = failed.length > 0 ? failed : (summary.errors ?? []).filter(Boolean).map((error) => error.split("\n")[0].replace(/^error(?:\[\w+\])?:\s*/, ""));
  const warnings = lines.filter((line) => line.verdict === "warns").map(inWords);
  if (shape.kind === "rings") {
    const plates = lines.find((line) => line.kind === "plates" && line.verdict === "holds")?.detail.match(/(\d+ plates?)/)?.[1];
    const facts = [
      plates && `${plates} on a ${lengthText(shape.bed, "mm")} bed`,
      `Each ring is ${lengthText(shape.height, unit)} tall`,
      holds("closed") && holds("bodies") && "Each ring is a single closed solid",
      holds("body-width") && "No wall thinner than 0.5 mm",
    ].filter(Boolean);
    const parts = shape.rings.map(({ key, bands, variant, diameter, clearance }) => ({
      title: `End ${key.toUpperCase()} · ${bands} ${bands === 1 ? "band" : "bands"} · ${variant}`,
      size: `${shape[key].fit === "over" ? "ID" : "OD"} ${lengthText(diameter, unit)} · ${lengthText(clearance, unit)} clearance`,
    }));
    return { problems, warnings, facts, parts };
  }
  const { slope, isSteep, bore, bed, isTurned } = shape;
  if (isSteep) warnings.unshift(`The transition slopes ${rounded(slope)}° from vertical and prints with supports. The limit without supports is ${STEEPEST}°.`);

  const size = summary.parts?.[0]?.bounds_mm.map((side) => units(side));
  const bedSide = lengthText(bed, "mm");
  const facts = [
    ...["a", "b"].filter((key) => shape[key].taper).map((key) =>
      `End ${key.toUpperCase()} · ${shape[key].taper}° taper · ${contactText(shape[key], unit)}`),
    `Minimum bore: ${lengthText(bore, unit)}`,
    !isSteep && `Transition slope: ${rounded(slope)}° from vertical, no supports needed (limit ${STEEPEST}°)`,
    size && holds("size") && holds("bed") && `Size: Ø${lengthText(Math.max(size[0], size[1]), unit)} × ${lengthText(size[2], unit)} tall, fits a ${bedSide} bed`,
    `Prints with End ${isTurned ? "B" : "A"} on the bed`,
    holds("bodies") && holds("closed") && holds("crossing") && "One solid piece with a closed surface",
    holds("body-width") && "No wall thinner than 0.5 mm",
  ].filter(Boolean);
  const volume = summary.parts?.[0]?.volume_mm3;
  const parts = [
    endRow("End A", shape.a, unit),
    endRow("End B", shape.b, unit),
    ...(volume ? [{ title: "Material", size: `${Math.round(volume / 1000)} cm³` }] : []),
  ];
  return { problems, warnings, facts, parts };
}
