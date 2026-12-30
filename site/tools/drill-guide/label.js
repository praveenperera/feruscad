import { mm, units } from "./config.js";

const PITCH = 5;
const HEIGHT = 7;
const MIN_GAP = HEIGHT + 4;
const minWidth = (text) => text.length * PITCH + 4;

export function labelFor({ hasLabel, pull, offset, drill, diameter }, width) {
  if (!hasLabel) return { kind: "off" };
  const dimensions = pull.kind === "knob" ? mm(offset) : `${mm(pull.spacing)}×${mm(offset)}`;
  const full = `${dimensions}  ${mm(drill)}`;
  const fits = (text) => units(minWidth(text)) <= width && offset - diameter / 2 >= units(MIN_GAP);
  if (fits(full)) return { kind: "engraved", text: full };
  if (fits(dimensions)) return { kind: "engraved", text: dimensions, note: "Only the guide dimensions fit on the label. The bit size is omitted." };
  return { kind: "skipped", note: "No room for a readable label. The guide will print without one." };
}

const outlines = {
  0: ["00 40 47 07", "11 31 36 16"],
  1: ["10 30 36 46 47 07 06 26 21 11"],
  2: ["00 40 44 14 16 46 47 07 03 33 31 01"],
  3: ["00 40 47 07 06 36 34 14 13 33 31 01"],
  4: ["00 10 13 33 30 40 47 37 34 04"],
  5: ["00 40 41 11 13 43 47 07 06 36 34 04"],
  6: ["00 40 41 11 13 43 47 07", "14 34 36 16"],
  7: ["00 40 47 37 31 01"],
  8: ["00 40 47 07", "11 31 33 13", "14 34 36 16"],
  9: ["00 40 47 07 06 36 34 04", "11 31 33 13"],
  ".": ["16 26 27 17"],
  "×": ["02 12 23 32 42 34 46 36 25 16 06 14"],
};

function glyphs(text) {
  return [...text].flatMap((character, i) => {
    if (character === " ") return [];
    return [outlines[character].map((path) => path.split(" ").map(([x, y]) => [
      (i - (text.length - 1) / 2) * PITCH + Number(x) - 2, Number(y) - HEIGHT / 2,
    ]))];
  });
}

export function drawLabel(svg, label) {
  svg.parentElement.hidden = label?.kind !== "engraved";
  if (svg.parentElement.hidden) return;
  const width = label.text.length * PITCH;
  svg.setAttribute("viewBox", `${-width / 2} ${-HEIGHT / 2} ${width} ${HEIGHT}`);
  svg.setAttribute("aria-label", `${label.text} mm`);
  const paths = glyphs(label.text).flat().map((points) => `M${points.join("L")}Z`);
  svg.querySelector("path").setAttribute("d", paths.join(""));
}

function drillSide(loops) {
  const [outside, ...inside] = loops.map((points) =>
    `polygon([${points.map(([x, y]) => `(${-x}mm, ${-y}mm)`).join(", ")}])?`);
  return inside.length ? `${outside}.with_holes([${inside.join(", ")}])?` : `${outside}.drawing()`;
}

export function engraving({ label: { text }, pull, offset, drill }) {
  const letters = glyphs(text).map(drillSide);
  const dimensions = { edge_offset: offset, drill };
  if (pull.kind === "bar") dimensions.spacing = pull.spacing;
  const guards = Object.entries(dimensions).map(([name, value]) =>
    `    require ${name} == ${mm(value)}mm, "update or remove the recessed label when changing ${name}"`);
  return `
/// ${text} in millimeters, read from the drill entry side
fn engraved(body: Solid, width: Length, diameter: Length) -> Result<Solid> {
${guards.join("\n")}
    require width + epsilon >= ${minWidth(text)}mm, "the label is too wide for the plate"
    require edge_offset - diameter / 2 + epsilon >= ${MIN_GAP}mm, "the label is too close to the holes"
    let letters = [
        ${letters.join(",\n        ")},
    ]
    let words = for i in 1..letters.len() with words = letters[0] { words.join(letters[i])? }
    STANDARD_NOZZLE.check_drawing(words)?
    body.cut(words.extrude(1.2mm)?.moved((0mm, -edge_offset / 2 + diameter / 4, -0.6mm))?)
}
`;
}
