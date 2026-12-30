import { BOARD_THICKNESS, longestScrew, notchAboveBoard } from "./box.js";
import { units } from "./config.js";

const EVIDENCE = /\s*\[evidence:[^\]]*\]/g;
const PARTS = { box: "The box", lid: "The lid", "box+lid": "The box and lid" };

function readLines(text) {
  return text.split("\n").flatMap((line) => {
    const found = /^(holds|warns|fails|not_clear)\s+([a-z-]+)(?::([^:]+))?:\s*(.*)$/.exec(line.trim());
    return found ? [{ verdict: found[1], kind: found[2], part: (found[3] ?? "").split("/")[0], detail: found[4].replace(EVIDENCE, "") }] : [];
  });
}

const measuredIn = (detail) => {
  const found = /^(-?[\d.]+)mm\b/.exec(detail);
  return found ? units(Number(found[1])) : null;
};

/** A check that needs attention, for somebody who prints and does not read logs */
function inWords({ kind, part, detail }, plan, text) {
  const name = PARTS[part] ?? "The model";
  const measured = measuredIn(detail);
  if (kind === "clearance") return `The gap around the lid is ${measured === null ? "wrong" : text(measured)}, and this fit needs ${text(plan.fit.gap)}.`;
  if (kind === "body-width") return `${name} has a spot that is too thin to print. Use thicker walls.`;
  if (kind === "size" || kind === "bed") return `${name} is larger than the ${text(plan.bed)} printer bed.`;
  if (kind === "bodies") return `${name} comes apart into separate pieces.`;
  if (kind === "overhang" || kind === "mid-air") return `${name} has an overhang that needs supports.`;
  if (kind === "overlap") return "The box and lid overlap when closed.";
  return `${name}: ${detail}`;
}

/** What the plan and the checks of its build found: first what is wrong, then what was measured */
export function readChecks(summary, plan, { text, size }) {
  const lines = readLines(summary.check_text ?? "");
  const holds = (kind) => {
    const own = lines.filter((line) => line.kind === kind);
    return own.length > 0 && own.every((line) => line.verdict === "holds");
  };
  const failed = lines.filter((line) => line.verdict === "fails" || line.verdict === "not_clear").map((line) => inWords(line, plan, text));
  const problems = failed.length > 0 ? failed : (summary.errors ?? []).filter(Boolean).map((error) => error.split("\n")[0].replace(/^error(?:\[\w+\])?:\s*/, ""));
  const warnings = lines.filter((line) => line.verdict === "warns").map((line) => inWords(line, plan, text));

  const { standoffs, notch, room, headroom, lip, fit, bed, isSideBySide } = plan;
  const gap = lines.find((line) => line.kind === "clearance" && line.verdict === "holds");
  const measured = gap && measuredIn(gap.detail);
  const space = `${text(bed)} printer bed`;
  const facts = [
    `Inside: ${size(room.x, room.y, room.z)}`,
    gap && measured !== null && `Lid gap: ${text(fit.gap)} on each side (${fit.id.toLowerCase()} fit), measured ${text(measured)} at the tightest point`,
    `Component height: ${text(headroom)} up to the lid lip, ${text(headroom + lip)} up to the lid`,
    standoffs && `Standoffs: ${text(2 * standoffs.radius)} across, ${text(standoffs.pilot)} pilot hole for ${screwName(standoffs.screw, text)}, ${text(standoffs.radius - standoffs.pilot / 2)} wall`,
    standoffs && `Screw length: up to ${text(longestScrew(standoffs.height))} through a ${text(BOARD_THICKNESS)} board`,
    notch && `Cable notch: ${text(notch.width)} wide, open at the rim, ${notchReach(plan, text)}`,
    holds("overhang") && holds("mid-air") && "Box and lid print without supports",
    holds("size") && holds("bed") && `Box and lid fit the ${space}, ${isSideBySide ? "side by side" : "one at a time"}`,
    holds("bodies") && holds("closed") && holds("crossing") && "Box and lid are each one solid piece with no open edges",
  ].filter(Boolean);
  const parts = (summary.parts ?? []).map((part) => ({
    title: part.name === "box" ? "Box" : "Lid",
    size: size(...part.bounds_mm.map(units)),
    volume: `${Math.round(part.volume_mm3 / 1000)} cm³`,
  }));
  return { problems, warnings, facts, parts };
}

export const screwName = (screw, text) => (screw.name ? `an ${screw.name} screw` : `a ${text(screw.size)} screw`);

/** Tells whether a plug can reach a port on the board */
export function notchReach(plan, text) {
  const above = notchAboveBoard(plan);
  if (above === 0) return "down to the underside of the board";
  return `down to ${text(Math.abs(above))} ${above > 0 ? "above" : "below"} the underside of the board`;
}
