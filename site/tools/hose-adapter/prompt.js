import { CLEARANCES, fieldText, mm, units } from "./config.js";

const STARTER = "https://feruscad.com/tools/hose-adapter/starter.fcad";

export function modelName(shape) {
  const part = shape.kind === "rings" ? "fit-rings" : "hose-adapter";
  return `${part}-${mm(shape.a.measured)}mm-to-${mm(shape.b.measured)}mm`;
}

export function agentPrompt(form, model, problems, useStarter) {
  const rings = form.mode === "rings";
  const live = model && !useStarter;
  const name = live ? modelName(model.shape) : "hose-adapter";
  const length = (value) => value === "" ? "missing" : `${value} ${form.unit}`;
  const ends = ["a", "b"].map((key) => {
    const end = form[key];
    const preset = CLEARANCES.find(({ id }) => id === end.clearanceId);
    const clearance = preset ? fieldText(units(preset.value), form.unit) : end.clearance;
    const fit = end.fit === "over" ? "over a port of OD" : "inside a hose of ID";
    const collar = rings ? "" : `, ${length(end.collar)} collar`;
    return `- End ${key.toUpperCase()} fits ${fit} ${length(end.measured)}, with ${length(clearance)} diametral clearance (${preset?.label ?? "custom"}), ${end.taper}° taper per side${collar}.`;
  });
  const dimensions = rings
    ? "Test the first 12 mm of both collars at the chosen clearances and ±0.1 mm within the 0–1.5 mm range. Keep the band markings."
    : `Transition ${form.transitionMode === "auto" ? "automatic" : length(form.transition)}. Stop ridges ${form.hasStops ? "on where needed" : "off"}.`;
  const step = live
    ? `Save the current model below as ${name}.fcad and edit it:\n\n\`\`\`fcad\n${model.source}\`\`\``
    : `Download this working model, save it as ${name}.fcad and edit it: ${STARTER}`;
  const correction = problems.length ? `\nThe starter is a reference. Resolve these problems before applying my settings: ${problems.join(" ")}\n` : "";
  return `Design ${rings ? "fit-test rings for a vacuum hose adapter" : "a vacuum hose adapter"} for 3D printing with FerusCAD.

My request (replace this with your own):
- ${rings ? "Keep each ring’s fit and identification bands intact." : "Keep the airway open all the way through."}

Current settings:
${ends.join("\n")}
- ${length(form.wall)} wall. ${dimensions}
- My printer bed is ${form.bed} × ${form.bed} mm.
${correction}
Steps:
1. Read this skill and follow it: https://raw.githubusercontent.com/praveenperera/feruscad/master/skills/feruscad/SKILL.md
If the feruscad command is missing, ask me before you install it.
2. ${step}
3. Run "feruscad check ${name}.fcad", update any size tests in the file to match my request, and run "feruscad test ${name}.fcad". Fix every error, and fix or explain every warning. Then run "feruscad look ${name}.fcad" and check the picture against my request.
4. Run "feruscad export ${name}.fcad". Give me the edited .fcad file and the printable .3mf file, with the final sizes and anything you assumed.`;
}
