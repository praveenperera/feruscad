import { CLEARANCES, LIMITS, RING_HEIGHT, RING_OFFSET, fieldText, mm, units } from "./config.js";

const STARTER = "https://feruscad.com/tools/hose-adapter/starter.fcad";

export function modelName(shape) {
  const part = shape.kind === "rings" ? "fit-rings" : "hose-adapter";
  return `${part}-${mm(shape.a.measured)}mm-to-${mm(shape.b.measured)}mm`;
}

export function agentPrompt(form, model) {
  const rings = form.mode === "rings";
  const name = model.kind === "live" ? modelName(model.shape) : rings ? "fit-rings" : "hose-adapter";
  const length = (value) => value === "" ? "missing" : `${value} ${form.unit}`;
  const ends = ["a", "b"].map((key) => {
    const end = form[key];
    const preset = CLEARANCES.find(({ id }) => id === end.clearanceId);
    const clearance = preset ? fieldText(units(preset.value), form.unit) : end.clearance;
    const fit = end.fit === "over" ? "over a port of OD" : "inside a hose of ID";
    return `- End ${key.toUpperCase()} fits ${fit} ${length(end.measured)}, with ${length(clearance)} diametral clearance (${preset?.label ?? "custom"}), ${end.taper}° taper per side, ${length(end.collar)} collar.`;
  });
  const dimensions = rings
    ? `Make separate ${mm(RING_HEIGHT)} mm rings matching each collar’s opening, bevel and taper. Test the chosen clearance and ±${mm(RING_OFFSET)} mm, omitting variants outside ${LIMITS.clearance.min}–${LIMITS.clearance.max} mm. For tighter, nominal and looser fits respectively, add 1, 2 and 3 raised bands on End A and 4, 5 and 6 on End B. Put the bands on the non-mating surface.`
    : `Transition ${form.transitionMode === "auto" ? "automatic" : length(form.transition)}. Stop ridges ${form.hasStops ? "on where needed" : "off"}.`;
  const step = model.kind === "live"
    ? `Save the current model below as ${name}.fcad and edit it:\n\n\`\`\`fcad\n${model.source}\`\`\``
    : rings
      ? `Use the full adapter in ${STARTER} as a reference for the collar profiles. Create ${name}.fcad with only the separate test rings described above.`
      : `Download this working model, save it as ${name}.fcad and edit it: ${STARTER}`;
  const correction = model.kind === "blocked" ? `\nResolve these problems before applying my settings: ${model.problems.join(" ")}\n` : "";
  return `Design ${rings ? "fit-test rings for a vacuum hose adapter" : "a vacuum hose adapter"} for 3D printing with FerusCAD.

My request (replace this with your own):
- ${rings ? "Arrange the labeled rings for printing in one 3MF project." : "Keep the airway open all the way through."}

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
