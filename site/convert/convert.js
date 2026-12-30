import { destination, protocol } from "./wasm-loader.js";
import { preview } from "./preview.js";

const byId = id => document.getElementById(id);
const text = (id, value) => { byId(id).textContent = value; };
const solidFormats = new Set(["step", "xt", "xb", "iges", "fcstd", "f3d", "f3z", "ipt", "iam", "sldprt", "sldasm", "3mf", "glb", "stl", "obj"]);
const { presetTarget } = document.body.dataset;
const ring = "0 SECTION 2 HEADER 9 $INSUNITS 70 4 0 ENDSEC 0 SECTION 2 ENTITIES " +
  "0 CIRCLE 8 flange 10 0 20 0 40 32 0 CIRCLE 8 bore 10 0 20 0 40 16 " +
  "0 CIRCLE 8 bolts 10 24 20 0 40 3 0 CIRCLE 8 bolts 10 -24 20 0 40 3 " +
  "0 CIRCLE 8 bolts 10 0 20 24 40 3 0 CIRCLE 8 bolts 10 0 20 -24 40 3 0 ENDSEC 0 EOF";
const vectorRing = '<svg xmlns="http://www.w3.org/2000/svg" width="64mm" height="64mm" viewBox="-32 -32 64 64">' +
  '<g id="flange"><circle r="32"/></g><g id="bore"><circle r="16"/></g>' +
  '<g id="bolts"><circle cx="24" r="3"/><circle cx="-24" r="3"/><circle cy="24" r="3"/><circle cy="-24" r="3"/></g></svg>\n';
const samples = {
  drawing: { name: "flange.dxf", content: ring.replaceAll(" ", "\n") + "\n" },
  vector: { name: "flange.svg", content: vectorRing },
};
const pickers = document.querySelectorAll("#choose, [data-sample-kind]");
const urls = [];
let dispose;
let worker;
let formats;
let current;
let phase;
let planSeq = 0;
let refocusPlan = null;

function element(name, content) {
  return Object.assign(document.createElement(name), { textContent: content });
}

function busy() {
  return ["opening", "planning", "converting"].includes(phase);
}

function state(next, message) {
  phase = next;
  text("status", message);
  byId("status").classList.toggle("alert", next === "refused" || next === "recovered");
  const running = busy();
  byId("options").disabled = byId("change").disabled = running;
  byId("cancel").hidden = !running;
  byId("convert").disabled = next !== "planned";
  text("convert", next === "written" ? "Converted" : "Convert");
  for (const picker of pickers) picker.disabled = next !== "idle" && next !== "recovered";
}

function clearResults() {
  dispose?.();
  dispose = null;
  for (const url of urls.splice(0)) URL.revokeObjectURL(url);
  byId("view").replaceChildren();
  byId("result").hidden = byId("plan").hidden = true;
}

function localUrl(bytes, type) {
  const url = URL.createObjectURL(new Blob([bytes], { type }));
  urls.push(url);
  return url;
}

function send(op, data = {}) {
  worker.postMessage({ protocol, op, ...data });
}

function showCommand(command) {
  byId("terminal").hidden = !command;
  text("command", command || "");
  text("copy", "Copy");
}

function sourcePair(file, detected) {
  const extension = file.name.split(".").pop().toLowerCase();
  const aliases = { stp: "step", x_t: "xt", x_b: "xb", igs: "iges" };
  const format = detected ?? aliases[extension] ?? extension;
  return formats.find(pair => pair.source === format);
}

function initialTarget(pair) {
  return pair?.targets.includes(presetTarget) ? presetTarget : pair?.targets[0];
}

function restart(reason, replacement) {
  const command = reason === "crash" && current?.command;
  worker?.terminate();
  refocusPlan = null;
  clearResults();
  current = null;
  formats = null;
  byId("work").hidden = true;
  showCommand(command);
  for (const id of ["name", "items", "transfers", "download"]) byId(id).replaceChildren();
  byId("download").download = "";
  byId("start").hidden = false;
  state("loading", "Loading converter…");
  const next = worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
  function failed() {
    if (next !== worker) return;
    if (phase === "loading") state("refused", "The converter could not load. Reload the page to try again.");
    else restart("crash");
  }
  next.onerror = event => {
    event.preventDefault();
    failed();
  };
  next.onmessageerror = failed;
  next.onmessage = ({ data }) => {
    if (next !== worker) return;
    if (data.protocol !== protocol || data.error) return failed();
    switch (data.op) {
      case "loading":
        text("status", "Loading Inventor and Fusion 360 support…");
        break;
      case "unavailable": {
        refocusPlan = null;
        const command = current?.command || (current?.file
          ? destination(current.file.name, { target: { format: initialTarget(formats.find(pair => pair.source === "ipt")) } }, current.unit).command
          : null);
        showCommand(command);
        const advice = command
          ? "Check your connection and try again, or use the local command below."
          : "Check your connection and try again.";
        state("refused", "Could not load Inventor and Fusion 360 support. " + advice);
        break;
      }
      case "init":
        formats = data.formats;
        if (replacement) {
          open(replacement);
          replacement = null;
        } else if (reason === "crash") {
          const advice = command ? "Try the local command below for large files." : "Try a smaller file.";
          state("recovered", "Conversion stopped or ran out of memory. " + advice);
        } else {
          state("idle", reason === "cancel" ? "Cancelled. Choose another file." : "");
        }
        break;
      case "open":
        opened(data);
        break;
      case "plan":
      case "convert":
        showReport(data);
        break;
    }
  };
  send("init");
}

function open(file, unit = null) {
  if (!file) return;
  refocusPlan = null;
  if (current?.handle) send("close", { handle: current.handle });
  clearResults();
  const previous = current?.file === file ? byId("target").value : null;
  current = { file, unit, previous };
  // inspection itself can fail before a target is available from the inventory
  const format = initialTarget(sourcePair(file));
  if (format) current.command = destination(file.name, { target: { format } }, unit).command;
  byId("file").value = "";
  byId("unit").value = unit || "";
  byId("look").value = "cut";
  byId("repair").checked = false;
  showCommand(null);
  byId("start").hidden = byId("inventory").hidden = byId("repairs").hidden = true;
  byId("work").hidden = false;
  byId("options").hidden = byId("convert").hidden = true;
  text("name", file.name);
  text("scale", "");
  state("opening", "Reading file…");
  send("open", { file, unit });
}

function opened(data) {
  const { inventory, handle } = data;
  if (data.open_limit === "shared_input") {
    current.command = null;
    return state("refused", "This file is larger than the 25 MiB browser limit and the 64 MiB command-line limit. Export a smaller file first.");
  }
  const pair = sourcePair(current.file, inventory?.format ?? data.report?.source?.format);
  const format = pair?.source;
  const unitless = format === "stl" || format === "obj";
  const needsUnit = data.report?.code === "unspecified_units" ||
    (data.open_limit === "browser_input" && unitless && !current.unit);
  byId("options").hidden = !pair && !needsUnit;
  byId("convert").hidden = !pair;
  const labels = { stl: "Binary STL", xt: "Parasolid XT", xb: "Parasolid XB", fcstd: "FCStd", ipt: "Inventor IPT" };
  byId("target").replaceChildren(...(pair?.targets ?? []).map(t =>
    new Option(labels[t] ?? t.toUpperCase(), t)));
  if (pair) byId("target").value = pair.targets.includes(current.previous) ? current.previous : initialTarget(pair);
  byId("unit").setAttribute("aria-invalid", String(needsUnit));
  byId("units").hidden = !needsUnit && !unitless && !["dxf", "svg"].includes(format);
  byId("unit").options[0].textContent = unitless || needsUnit ? "Choose unit" : "From file";
  byId("looks").hidden = byId("target").value !== "svg";
  if (!inventory) {
    current.needsUnit = needsUnit;
    const missingMembers = data.report?.code === "missing_members";
    const triangles = data.open_limit === "browser_triangles";
    current.hideCommand = !missingMembers && !triangles && data.open_limit !== "browser_input";
    if (data.open_limit === "browser_input") {
      const advice = needsUnit ? "Choose the source unit to get the local command."
        : pair ? "Use the local command below." : "Choose a smaller file.";
      current.refusal = "This file exceeds 25 MiB. " + advice;
    } else if (missingMembers) {
      current.refusal = data.message + ". Put all referenced files beside the assembly" +
        (pair ? " and run the local command below." : ".");
    } else if (triangles) {
      current.refusal = "The browser limit is 500,000 triangles. " +
        (pair ? "Try the local command below for larger meshes." : "Export a smaller mesh first.");
    } else if (data.open_limit === "shared") {
      current.refusal = "This file exceeds a limit that also applies to the local converter. Export a smaller file first.";
    } else {
      current.refusal = needsUnit ? "Choose the source unit for this mesh." : data.message;
    }
    if (data.report) showReport(data);
    byId("plan").hidden ||= needsUnit;
    update();
    return;
  }
  current.handle = handle;
  const { definitions, occurrences, items, transfers, unit, millimeters_per_unit: scale } = inventory;
  const solid = solidFormats.has(format);
  const units = !unit ? "Choose a drawing unit" : scale ? `1 source unit = ${scale} mm` : "Geometry in mm";
  const source = ["f3d", "f3z"].includes(format) ? "Fusion 360 " + format.toUpperCase() : format.toUpperCase();
  text("scale", `${source} · ${units}`);
  byId("inventory").hidden = false;
  const repairableFormats = new Set(["step", "xt", "xb", "sldprt", "sldasm"]);
  byId("repairs").hidden = !repairableFormats.has(format) || !transfers.some(t => t.outcome === "fixed");
  const placed = occurrences.known === definitions.known ? "" : `, ${occurrences.known} placements`;
  byId("items-heading").replaceChildren(solid ? "Parts " : "Layers ", element("small", `${definitions.known}${solid ? placed : ""}`));
  const counts = byId("counts");
  counts.replaceChildren();
  counts.closest("table").hidden = ![definitions, occurrences].some(({ incomplete, unknown }) => incomplete || unknown);
  function row(name, { known, incomplete, unknown }) {
    const tr = counts.insertRow();
    for (const value of [name, known, incomplete, unknown]) tr.insertCell().textContent = value;
  }
  row(solid ? "Parts" : "Layers", definitions);
  if (solid) row("Placements", occurrences);
  byId("items").replaceChildren();
  current.names = namesOf(items);
  current.groups = items.map(checklist);
  byId("whole").disabled = !definitions.known;
  byId("available").hidden = !definitions.known ||
    !(definitions.incomplete || definitions.unknown || occurrences.incomplete || occurrences.unknown);
  whole();
}

function groupBy(items, keyOf) {
  const groups = new Map();
  for (const item of items) {
    const key = keyOf(item);
    const list = groups.get(key);
    if (list) list.push(item);
    else groups.set(key, [item]);
  }
  return groups;
}

/** The name of each item, with its ID when another one has the same name */
function namesOf(items) {
  const uses = groupBy(items, ({ name }) => name);
  return new Map(items.map(({ id, name }) => [id, !name ? id : uses.get(name).length > 1 ? `${name} (${id})` : name]));
}

function checklist({ id, name, missing, occurrences }) {
  function checkbox(value, title, style) {
    const label = document.createElement("label");
    label.className = style;
    const input = document.createElement("input");
    input.type = "checkbox";
    input.value = value;
    input.disabled = !!missing;
    input.checked = !missing;
    label.append(input, ...title);
    byId("items").append(label);
    return input;
  }
  const item = checkbox(id, [name || id, name && element("small", id), missing && element("span", missing)].filter(Boolean), missing ? "missing" : "");
  const places = occurrences.length > 1 && !missing
    ? occurrences.map(o => checkbox(o, [o], "place")) : [];
  item.onchange = () => {
    for (const place of places) place.checked = item.checked;
    subset();
  };
  for (const place of places) place.onchange = () => {
    item.checked = places.every(p => p.checked);
    item.indeterminate = !item.checked && places.some(p => p.checked);
    subset();
  };
  return { item, places };
}

function checkAvailable() {
  for (const { item, places } of current.groups) {
    item.checked = !item.disabled;
    item.indeterminate = false;
    for (const place of places) place.checked = true;
  }
}

function whole(refocus = false) {
  checkAvailable();
  current.selection = { kind: "whole" };
  byId("whole").hidden = true;
  update(refocus);
}

function subset() {
  const ids = current.groups.flatMap(({ item, places }) =>
    item.checked ? [item.value] : places.filter(p => p.checked).map(p => p.value));
  current.selection = { kind: "subset", ids };
  byId("whole").hidden = false;
  update();
}

function update(refocus = false) {
  planSeq += 1;
  const format = byId("target").value;
  byId("looks").hidden = format !== "svg";
  const target = format === "svg" ? { format, look: byId("look").value } : { format };
  const { handle, selection, file, unit } = current;
  current.job = { handle, selection, target, allow_repairs: byId("repair").checked };
  const { output, command } = destination(file.name, current.job, unit);
  current.output = output;
  current.command = current.needsUnit || current.hideCommand ? null : format && command;
  showCommand(current.command);
  refocusPlan = refocus && handle ? planSeq : null;
  if (!handle) return state("refused", current.refusal);
  clearResults();
  state("planning", "Checking selection…");
  send("plan", current.job);
}

const kept = new Set(["preserved", "translated"]);
const plainReasons = { target_requires_triangles: "curved faces become small flat triangles" };
const losses = new Set(["unsupported", "missing", "fixed", "invalidated"]);

/** One entry for all items with the same change */
function changesOf(transfers) {
  const same = groupBy(transfers, ({ item, ...change }) => JSON.stringify(change));
  return [...same.values()].map(group => ({ ...group[0], items: group.map(({ item }) => current?.names?.get(item) ?? item) }));
}

function changeEntry({ items, property, origin, outcome, reason, consequence, remedy }) {
  const entry = document.createElement("article");
  const title = element("strong", `${items.join(", ")} · ${property.replaceAll("_", " ")}`);
  title.classList.toggle("loss", losses.has(outcome));
  const how = [outcome, plainReasons[reason] ?? reason.replaceAll("_", " "), origin === "imported" ? null : origin];
  entry.append(title, element("small", how.filter(Boolean).join(" · ")), [consequence, remedy].filter(Boolean).join(" "));
  return entry;
}

function showChanges(transfers) {
  const changes = changesOf(transfers);
  const review = changes.filter(({ outcome }) => !kept.has(outcome));
  const rest = changes.filter(({ outcome }) => kept.has(outcome));
  const list = byId("transfers");
  list.replaceChildren(...review.map(changeEntry));
  if (rest.length > 0) {
    const more = document.createElement("details");
    more.append(element("summary", `${rest.length} kept or translated`), ...rest.map(changeEntry));
    list.append(more);
  }
  return review.length;
}

function restoreItemsFocus() {
  const shouldRefocus = refocusPlan === planSeq;
  refocusPlan = null;
  if (!shouldRefocus) return;
  const active = document.activeElement;
  if (!active || active === document.body || active === byId("whole") || byId("items").contains(active)) {
    byId("items").querySelector("input:enabled")?.focus();
  }
}

function showReport({ op, report, message, artifact, preview: buffer, preview_format, preview_error }) {
  clearResults();
  byId("plan").hidden = false;
  byId("report").href = localUrl(JSON.stringify(report, null, 2), "application/json");
  byId("report").download = "report.json";
  const { status, selection, transfers } = report;
  const refused = status === "refused";
  const written = status === "written";
  text("title", written ? "Conversion report" : "Conversion plan");
  const count = showChanges(transfers);
  if (!refused) text("summary",
    `${selection.kind === "whole" ? "Whole file" : "Selection"} · ${selection.definitions} ${solidFormats.has(report.target?.format) ? "part" : "layer"}${selection.definitions === 1 ? "" : "s"} · ${count || "no"} ${count === 1 ? "change" : "changes"} to review`);
  if (refused) {
    const limitAdvice = current?.command
      ? " Select fewer parts or use the local command below."
      : " Select fewer parts or export a smaller file.";
    const reasons = {
      incomplete_assembly: report.definitions?.available === 0
        ? "None of the items in this file can be converted."
        : "Some parts are missing. Select complete items to export a subset.",
      one_solid_required: "For Inventor IPT, select one solid and only one placement.",
      limit_exceeded: "The browser limit is 500,000 triangles." + limitAdvice,
      unit_required: "Choose a drawing unit to set the file scale.",
      repair_required: 'Review the geometry repairs in the conversion plan, then check "Accept listed geometry repairs" above the Convert button to continue.',
    };
    text("summary", "No output was written.");
    state("refused", reasons[report.code] || message);
    if (op === "plan") restoreItemsFocus();
    return;
  }
  if (!written) {
    state("planned", count > 0 ? "Plan ready. Review what changes, then convert." : "Plan ready. Convert to get your file.");
    if (op === "plan") restoreItemsFocus();
    return;
  }
  state("written", "Converted and checked. Ready to download.");
  const download = byId("download");
  download.href = localUrl(artifact, "application/octet-stream");
  download.download = current.output;
  download.textContent = "Download " + current.output;
  byId("result").hidden = false;
  const format = report.target.format;
  byId("tools").hidden = false;
  byId("view").hidden = false;
  try {
    if (preview_error) throw new Error(preview_error);
    dispose = preview(byId("view"), format, buffer || artifact, localUrl, preview_format);
    text("hint", solidFormats.has(format) ? "Drag to orbit. Scroll to zoom." : "Drag to pan. Scroll to zoom.");
  } catch (error) {
    byId("tools").hidden = byId("view").hidden = true;
    text("hint", "Preview unavailable. " + error.message);
  }
  byId("result").scrollIntoView({ block: "nearest" });
}

byId("convert").onclick = () => {
  refocusPlan = null;
  state("converting", "Converting and verifying output…");
  send("convert", current.job);
};
byId("cancel").onclick = () => restart("cancel");

byId("whole").onclick = () => whole(true);
byId("available").onclick = () => { checkAvailable(); subset(); };
byId("unit").onchange = e => open(current.file, e.target.value || null);
for (const id of ["target", "look", "repair"]) byId(id).onchange = () => update();
byId("copy").onclick = async () => {
  try {
    await navigator.clipboard.writeText(byId("command").textContent);
    text("copy", "Copied");
  } catch {
    window.getSelection().selectAllChildren(byId("command"));
    text("copy", "Copy selection");
  }
};
byId("change").onclick = byId("choose").onclick = () => byId("file").click();
byId("file").onchange = e => open(e.target.files[0]);
const drop = byId("drop");
window.ondragover = e => {
  e.preventDefault();
  drop.classList.toggle("over", e.composedPath().includes(drop));
};
window.ondragleave = () => drop.classList.remove("over");
window.ondrop = e => {
  e.preventDefault();
  drop.classList.remove("over");
  const file = e.dataTransfer.files[0];
  if (!file) return;
  if (busy() || !formats) restart("replace", file);
  else open(file);
};
for (const button of document.querySelectorAll("[data-sample-kind]")) {
  const { name, content } = samples[button.dataset.sampleKind];
  button.onclick = () => open(new File([content], name));
}
restart();
