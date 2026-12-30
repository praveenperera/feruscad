import { isLocked } from "./arrangement.js";
import { BEDS, LIMITS, cleanName, entryLength, entryText, measure, mm, printable, units } from "./config.js";

const SKILL = "https://raw.githubusercontent.com/praveenperera/feruscad/master/skills/feruscad/SKILL.md";
const STARTER = "https://feruscad.com/tools/organizer/starter.fcad";
const FILE = "drawer-organizer.fcad";
const PRINTER_FILE = "drawer-organizer-printer.json";

/** Sizes as typed, and in millimeters too when the form is in inches. The .fcad file has only millimeters */
function sizesOf(form) {
  const { unit } = form;
  const typed = (entry) => printable(entryText(entry, unit)) || "?";
  return (...entries) => {
    const own = `${entries.map(typed).join(" × ")} ${unit}`;
    const lengths = entries.map((entry) => entryLength(entry, unit));
    if (unit === "mm" || lengths.includes(null)) return own;
    return `${own} (${lengths.map(mm).join(" × ")} mm)`;
  };
}

function objectLine(row, index, size) {
  const extras = [
    String(row.pocketDepth).trim() && `pocket ${size(row.pocketDepth)} deep below the rim`,
    row.hasScoop && "finger scoop",
    !row.canTurn && "do not turn it",
  ].filter(Boolean);
  const name = cleanName(row.name, `Object ${index + 1}`);
  return `  - ${printable(row.quantity) || "?"} × ${name}: ${size(row.length, row.width, row.height)}${extras.map((own) => `, ${own}`).join("")}`;
}

function printerLine({ bed }, size) {
  const known = BEDS.find((own) => own.id === bed.id);
  return known
    ? `${known.label}, ${known.width} × ${known.depth} × ${known.height} mm print area`
    : `${size(bed.width, bed.depth, bed.height)} print area`;
}

function resultLine({ parts, height, mode, unit }) {
  const thing = mode === "grid" ? "bin" : "tray";
  return `${parts.length} ${thing}${parts.length === 1 ? "" : "s"}, ${measure(unit).length(height)} high`;
}

function designLines(form, plan) {
  const size = sizesOf(form);
  const { drawer, tray, mode, skipEmpty, objects } = form;
  const layout = mode === "grid"
    ? "separate bins on a 42 mm grid"
    : `exact-fit trays that fill the drawer, ${skipEmpty ? "without the empty ones" : "with the empty ones"}`;
  const height = tray.heightMode === "custom" ? size(tray.height) : "automatic";
  return [
    `- Drawer: ${size(drawer.width, drawer.depth, drawer.height)} inside (width × depth × height)`,
    `- Printer: ${printerLine(form, size)}`,
    `- Layout: ${layout}`,
    `- Walls ${size(tray.wall)}, floor ${size(tray.floor)}, clearance around each object ${size(tray.clearance)}, tray height ${height}`,
    ...(plan ? [`- Result: ${resultLine(plan)}`] : []),
    "- Objects (length × width × height):",
    ...objects.map((row, index) => objectLine(row, index, size)),
  ];
}

/** Longer than any run of backticks inside, so a name cannot end the block */
function fenced(source, language) {
  const longest = Math.max(2, ...(source.match(/`+/g) ?? []).map((run) => run.length));
  const fence = "`".repeat(longest + 1);
  return `${fence}${language}\n${source.trimEnd()}\n${fence}`;
}

/** What somebody locked on the page, for an agent that changes the rest */
function lockLines({ parts }) {
  const counts = new Map();
  for (const pocket of parts.flatMap((part) => part.pockets)) {
    if (pocket.object && isLocked(pocket)) counts.set(pocket.object, (counts.get(pocket.object) ?? 0) + 1);
  }
  if (counts.size === 0) return [];
  const names = [...counts].sort(([a], [b]) => a.index - b.index).map(([object, count]) => `${count} × ${object.name}`);
  return [`- Keep these compartments where they are: ${names.join(", ")}`];
}

const modelStep = (design) => (design.kind === "fits"
  ? `2. Save the current model below as ${FILE} and edit it:\n\n${fenced(design.source, "fcad")}\n`
  : `2. Download this working model, save it as ${FILE} and edit it: ${STARTER}\n`
    + "It is a 250 × 230 mm example and not my design. Change it to the settings above, and solve the problems with me.");

/** The bed as a printer profile. Without one, the command checks and lays out for a 256 mm bed */
function printerProfile({ bed, unit }) {
  const known = BEDS.find((own) => own.id === bed.id);
  if (known) return { name: known.label, bed_mm: { width: known.width, depth: known.depth, height: known.height } };
  const [width, depth, height] = [bed.width, bed.depth, bed.height].map((side) => entryLength(side, unit));
  const [min, max] = [units(LIMITS.bedSide.min), units(LIMITS.bedSide.max)];
  if ([width, depth, height].some((side) => side === null || side < min || side > max)) return null;
  return { name: "Custom printer", bed_mm: { width: Number(mm(width)), depth: Number(mm(depth)), height: Number(mm(height)) } };
}

function printerStep(form) {
  const profile = printerProfile(form);
  if (!profile) return `Ask me for the size of my printer bed, and save it as the printer profile ${PRINTER_FILE} in the same folder.`;
  const text = JSON.stringify({ format: "kit-printer", version: 1, ...profile }, null, 2);
  return `Save my printer as ${PRINTER_FILE} in the same folder. Every command below needs it, so that the checks and the plates match my bed:\n\n${fenced(text, "json")}\n`;
}

/**
 * The prompt for the design on the page. `design` is `{ kind: "fits", plan, source }`,
 * or `{ kind: "blocked", problems }` while there is no model of it
 */
export function promptFor(form, design) {
  const withPrinter = `--printer ${PRINTER_FILE}`;
  const problems = design.kind === "blocked" ? ["", "What does not work yet:", ...design.problems.map((own) => `- ${printable(own)}`)] : [];
  return [
    "Continue my drawer organizer for 3D printing with FerusCAD.",
    "",
    "My current design:",
    ...designLines(form, design.kind === "fits" ? design.plan : null),
    ...(design.kind === "fits" ? lockLines(design.plan) : []),
    ...problems,
    "",
    "My request (replace this with your own):",
    design.kind === "fits" ? "- Check this design, then ask me what to change." : "- Make this design work with the smallest change.",
    "",
    "Steps:",
    `1. Read this skill and follow it: ${SKILL}`,
    "If the feruscad command is missing, ask me before you install it.",
    modelStep(design),
    printerStep(form),
    `3. Run "feruscad check ${FILE} ${withPrinter}", update any size tests in the file to match my request, and run "feruscad test ${FILE} ${withPrinter}". `
      + `Fix every error, and fix or explain every warning. Then run "feruscad look ${FILE} ${withPrinter}" and check the picture against my request.`,
    `4. Run "feruscad export ${FILE} ${withPrinter}". Give me the edited .fcad file and the printable .3mf file, with the final sizes and anything you assumed.`,
  ].join("\n");
}
