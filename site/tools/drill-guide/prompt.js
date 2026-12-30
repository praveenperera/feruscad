import { mm, spacingEntry } from "./config.js";
import { fileName } from "./guide.js";

function settings(form, plan) {
  const size = (key) => {
    const entry = key === "spacing" ? spacingEntry(form) : form[key];
    const { length } = entry;
    return length === null ? JSON.stringify(entry.text) : `${mm(length)} mm`;
  };
  const pull = form.pull === "knob" ? "One knob hole" : `Two holes ${size("spacing")} apart`;
  const corner = form.corner === "none" ? "No corner stop" :
    `Corner stop: ${form.corner} (drilling side, lip at top), ${size("sideOffset")} from side to nearest hole center`;
  const sleeve = form.mode === "plain" ? "Plain hole" :
    `Metal sleeve, ${size("outer")} OD, ${size("seatFit")} added to the diameter, ${size("seatDepth")} seat depth`;
  const label = plan?.label.kind === "engraved" ? `"${plan.label.text}" in mm` :
    plan?.label.kind === "skipped" ? "requested but too large to fit" : form.hasLabel ? "on" : "off";
  return `- ${pull}, ${size("offset")} from the edge. Drill bit: ${size("drill")}.
- ${sleeve}. ${corner}.
- Plate: ${size("thickness")} thick. Lip: ${size("lipDepth")} deep, ${size("lipThickness")} thick.
- Center notches: ${form.hasNotch ? "on" : "off"}. Recessed label: ${label}.
- Printer bed: ${form.bed} × ${form.bed} mm. Display units: ${form.unit}.`;
}

export function agentPrompt(form, plan, source, problems) {
  const name = source ? `${fileName(plan)}.fcad` : "pull-drill-guide.fcad";
  const model = source
    ? `Save the current model below as ${name} and edit it:\n\n\`\`\`fcad\n${source}\`\`\``
    : `Download this working model, save it as ${name} and edit it: https://feruscad.com/tools/drill-guide/starter.fcad`;
  const request = problems.length ? `Resolve these issues before building my guide: ${problems.join(" ")}` :
    form.pull === "knob" ? "Add a second hole for a matching pull." : "Add a third hole midway between the two holes for a knob.";
  return `Edit my cabinet drill guide for 3D printing with FerusCAD.

My request (replace this with your own):
${request}

My settings:
${settings(form, plan)}

Steps:
1. Read this skill and follow it: https://raw.githubusercontent.com/praveenperera/feruscad/master/skills/feruscad/SKILL.md
If the feruscad command is missing, ask me before you install it.
2. ${model}
Keep the settings my request does not change.${plan?.label.kind === "engraved" ? " Update or remove the recessed label if the spacing, edge offset or drill size changes." : ""}
3. Run "feruscad check ${name}", update the size tests and run "feruscad test ${name}". Fix every error and fix or explain every warning. Run "feruscad look ${name}" and check the picture against my request.
4. Run "feruscad export ${name}". Give me the edited .fcad file and the printable .3mf file, with the final sizes and anything you assumed.`;
}
