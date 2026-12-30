import { lidScrews, openingReach, openingSize, screwName } from "./checks.js";
import { BEDS, FITS, LENGTHS, LID_SCREWS, OPENING_LENGTHS, SHAPES, TABS, mm, parseConfig, newForm } from "./config.js";

const SKILL = "https://raw.githubusercontent.com/praveenperera/feruscad/master/skills/feruscad/SKILL.md";
const STARTER = "https://feruscad.com/tools/project-box/starter.fcad";

/** The .fcad file is in millimeters, so the prompt is too */
const text = (length) => `${mm(length)} mm`;
const size = (...lengths) => `${lengths.map(mm).join(" × ")} mm`;

/** What somebody typed, also when it is no size that works */
const typed = ({ text: own, length }) => (length === null ? `"${own}" (not a number)` : text(length));

/** A box is the starter one while every choice is, whatever unit the page shows and however often a preset was picked */
const choicesOf = (form) => {
  const parsed = parseConfig(form);
  return parsed.ok ? JSON.stringify(parsed.config, (key, value) => (key === "id" && typeof value === "number" ? undefined : value)) : null;
};
const STARTER_CHOICES = choicesOf(newForm());
export const isStarter = (form) => choicesOf(form) === STARTER_CHOICES;

function mountLine({ mount, board }) {
  if (mount.kind === "loose") return "The board lies on the floor of the box, without a mount.";
  if (mount.kind === "supports") {
    return `The board has no holes. Supports ${text(mount.height)} high reach ${text(mount.grip)} under its corners, and the lid holds it down.`;
  }
  const offset = mount.isOffset ? `, offset ${text(mount.atX)} along X and ${text(mount.atY)} along Y from the middle of the board` : ", centered on the board";
  return `Four standoffs ${text(mount.height)} high for ${screwName(mount.screw, text)}. Hole spacing ${size(mount.holeX, mount.holeY)}${offset}. The board is ${text(board.thickness)} thick.`;
}

/** The box that the page built, with the sizes that it had to change */
function planLines(plan) {
  const { board, openings, posts, tabs, footprint, assembledHeight, clearance, headroom, wall, corner, lip, fit, hasVents, bed } = plan;
  return [
    `Board: ${size(board.length, board.width, board.thickness)}, with ${text(clearance)} of clearance per side and ${text(headroom)} of component height from its underside.`,
    `Mount: ${mountLine(plan)}`,
    ...(openings.length === 0 ? ["Openings: none in the walls."] : openings.map((own, i) =>
      `Opening ${i + 1}: ${openingSize(own, size, text)} in the ${own.wall} wall, ${own.at === 0 ? "centered" : `${text(own.at)} from the middle`}, ${openingReach(own, plan, text)}.`)),
    posts ? `Lid: held by screws, ${lidScrews(posts)}.` : `Lid: push-on, ${fit.id.toLowerCase()} fit with a ${text(fit.gap)} gap per side.`,
    `Lid lip: ${text(lip)} deep. Vent slots in the lid: ${hasVents ? "yes" : "no"}.`,
    ...(tabs ? [`Mounting tabs: ${tabs.count}, with ${text(tabs.hole)} holes for ${tabs.screw.id} screws.`] : []),
    `Walls: ${text(wall)} thick, with a ${text(corner)} corner radius.`,
    `Outside: ${size(footprint.x, footprint.y, assembledHeight)} with the lid${tabs ? " and tabs" : ""}.`,
    `Printer bed: ${size(bed, bed)}.`,
  ];
}

const bedOf = (form) => BEDS.find((own) => own.id === form.bed).side;

/** The same from the form alone, for sizes that the page refused */
function formLines(form) {
  const { lengths } = form;
  const all = (...keys) => keys.map((key) => `${LENGTHS[key].label.toLowerCase()} ${typed(lengths[key])}`).join(", ");
  const holes = form.mount === "offset" ? ["holeX", "holeY", "offsetX", "offsetY"] : ["holeX", "holeY"];
  const screw = form.screw === "custom" ? typed(lengths.screw) : form.screw;
  const mount = form.mount === "supports"
    ? `corner supports without holes, ${all("mountHeight", "grip")}`
    : `four standoffs, ${all(...holes, "mountHeight")}, ${screw} screws`;
  const bed = bedOf(form);
  return [
    `Board: ${all("boardLength", "boardWidth", "boardThickness", "clearance", "headroom")}.`,
    `Mount: ${form.hasMount ? mount : "none, the board lies on the floor"}.`,
    ...form.openings.map(({ wall, shape, lengths: own }, i) => {
      const kind = SHAPES.find((one) => one.id === shape);
      return `Opening ${i + 1}: ${kind.name.toLowerCase()} in the ${wall} wall, ${kind.lengths.map((key) => `${OPENING_LENGTHS[key].label.toLowerCase()} ${typed(own[key])}`).join(", ")}.`;
    }),
    form.lid === "screws"
      ? `Lid: held by four countersunk ${LID_SCREWS.find((own) => own.id === form.lidScrew).id} screws, ${form.lidThread === "insert" ? "into heat-set inserts" : "cutting their own thread"}.`
      : `Lid: push-on, ${FITS.find((own) => own.id === form.fit).id.toLowerCase()} fit.`,
    ...(form.tabs === "none" ? [] : [`Mounting tabs: ${TABS.find((own) => own.id === form.tabs).count} for ${form.tabScrew} screws.`]),
    `Walls: ${all("wall", "corner", "lip")}. Vent slots in the lid: ${form.hasVents ? "yes" : "no"}.`,
    `Printer bed: ${bed} × ${bed} mm.`,
  ];
}

const list = (lines) => lines.map((line) => `- ${line}`).join("\n");

/** The bed that the command takes when it gets no printer profile */
const USUAL_BED = 256;

/** The profile of a printer with another bed, and the option that names it. Without them the checks and the plates are for the usual one */
function printerFor(side, name) {
  if (side === USUAL_BED) return { step: "", option: "" };
  const file = `${name}-printer.json`;
  const profile = JSON.stringify({ format: "kit-printer", version: 1, name: `${side} mm printer`, bed_mm: { width: side, depth: side, height: side } }, null, 2);
  return {
    step: `\nSave my printer as ${file} in the same folder. Every command below needs it, so that the checks and the plates match my bed:\n\`\`\`json\n${profile}\n\`\`\``,
    option: ` --printer ${file}`,
  };
}

function steps({ save, about, name, bed }) {
  const { step, option } = printerFor(bed, name);
  return `Steps:
1. Read this skill and follow it: ${SKILL}
If the feruscad command is missing, ask me before you install it.
2. ${save}
${about}${step}
3. Run "feruscad check ${name}.fcad${option}", update any size tests in the file to match my request, and run "feruscad test ${name}.fcad${option}". Fix every error, and fix or explain every warning. Then run "feruscad look ${name}.fcad${option}" and check the picture against my request.
4. Run "feruscad export ${name}.fcad${option} --step ${name}.step". Give me the edited .fcad file, the printable .3mf file and the .step file, with the final sizes and anything you assumed.`;
}

/** The prompt for a box that the page can build, with its source */
export function boxPrompt(plan, source, name) {
  return `Work on my electronics project box for 3D printing with FerusCAD.

My box:
${list(planLines(plan))}

My request (replace this with your own):
- Keep every size above. Check the box and export it.

${steps({
    save: `Save the current model below as ${name}.fcad and edit it:`,
    about: `\`\`\`fcad\n${source.trimEnd()}\n\`\`\`\nIt already has every size above. Keep everything my request does not change.`,
    name,
    bed: Number(mm(plan.bed)),
  })}`;
}

/** The prompt for sizes that do not go together yet, which starts from the default box */
export function unfinishedPrompt(form, problems, name) {
  return `Design an electronics project box for 3D printing with FerusCAD.

My box:
${list(formLines(form))}

These sizes do not go together yet:
${list(problems)}

My request (replace this with your own):
- Suggest the smallest changes that make these sizes work, and ask me before you build the box.

${steps({
    save: `Download this working model, save it as ${name}.fcad and edit it: ${STARTER}`,
    about: "It is a box with a lid for a 70 × 50 mm board, with standoffs, a cable notch and vents. Change it to match my box.",
    name,
    bed: bedOf(form),
  })}`;
}
