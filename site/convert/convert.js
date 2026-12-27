import { destination, protocol } from "./wasm-loader.js";
import { preview } from "./preview.js";

const byId = id => document.getElementById(id);
const text = (id, value) => { byId(id).textContent = value; };
const urls = [];
let dispose;
let worker;
let formats;
let current;
let phase;

function state(next, message) {
  phase = next;
  text("status", message);
  byId("status").classList.toggle("alert", next === "refused");
  const busy = ["opening", "planning", "converting"].includes(next);
  byId("options").disabled = busy;
  byId("change").disabled = busy;
  byId("cancel").hidden = !current;
  byId("convert").disabled = next !== "planned";
  text("convert", next === "written" ? "Converted" : "Convert");
  byId("choose").disabled = byId("sample").disabled = next !== "idle";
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

function restart(message) {
  worker?.terminate();
  clearResults();
  current = null;
  byId("work").hidden = byId("terminal").hidden = true;
  for (const id of ["name", "items", "transfers", "command", "download"]) byId(id).replaceChildren();
  byId("download").download = "";
  byId("start").hidden = false;
  state("loading", "Loading the local converter…");
  const next = worker = new Worker("./worker.js", { type: "module" });
  function failed(reason) {
    if (next !== worker) return;
    if (phase === "loading") state("refused", reason);
    else restart(reason);
  }
  next.onerror = () => failed("The converter stopped. Try the local command for large files.");
  next.onmessage = ({ data }) => {
    if (next !== worker) return;
    if (data.protocol !== protocol) return failed("Reload to update the converter.");
    if (data.error) return failed(data.error);
    switch (data.op) {
      case "init":
        formats = data.formats;
        state("idle", message || "Inspect the parts and see what will change before you convert.");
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
  if (current?.handle) send("close", { handle: current.handle });
  clearResults();
  current = { file, unit };
  byId("file").value = "";
  byId("unit").value = unit || "";
  byId("look").value = "cut";
  byId("repair").checked = false;
  byId("start").hidden = byId("inventory").hidden = byId("terminal").hidden = true;
  byId("work").hidden = false;
  text("name", file.name);
  text("scale", "");
  state("opening", "Reading the file on this device…");
  send("open", { file, unit });
}

function opened(data) {
  const { inventory, handle } = data;
  const extension = current.file.name.split(".").pop().toLowerCase();
  const format = inventory?.format ?? (extension === "stp" ? "step" : extension);
  const pair = formats.find(pair => pair.source === format);
  byId("target").replaceChildren(...(pair?.targets ?? []).map(t =>
    new Option(t === "stl" ? "Binary STL" : t.toUpperCase(), t)));
  byId("units").hidden = !pair || format === "step";
  byId("looks").hidden = byId("target").value !== "svg";
  if (!inventory) {
    current.refusal = data.tooLarge
      ? "This file exceeds 25 MiB. Use the local command below."
      : data.message;
    if (data.report) showReport(data);
    update();
    return;
  }
  current.handle = handle;
  const { definitions, occurrences, items, transfers, unit, millimeters_per_unit: scale } = inventory;
  const solid = format === "step";
  const units = !unit ? "Choose a drawing unit" : scale ? `1 source unit = ${scale} mm` : "Geometry in mm";
  text("scale", `${format.toUpperCase()} · ${units}`);
  byId("inventory").hidden = false;
  byId("repairs").hidden = !solid || !transfers.some(t => t.outcome === "fixed");
  text("items-heading", solid ? "Parts" : "Layers");
  const counts = byId("counts");
  counts.replaceChildren();
  function row(name, { known, incomplete, unknown }) {
    const tr = counts.insertRow();
    for (const value of [name, known, incomplete, unknown]) tr.insertCell().textContent = value;
  }
  row(solid ? "Parts" : "Layers", definitions);
  if (solid) row("Placements", occurrences);
  byId("items").replaceChildren();
  current.groups = items.map(checklist);
  byId("available").hidden = !items.some(item => item.missing) || !definitions.known;
  whole();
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
    label.append(input, title);
    byId("items").append(label);
    return input;
  }
  const item = checkbox(id, [name, id, missing].filter(Boolean).join(" · "), missing ? "missing" : "");
  const places = occurrences.length > 1 && !missing
    ? occurrences.map(o => checkbox(o, o, "place")) : [];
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

function whole() {
  checkAvailable();
  current.selection = { kind: "whole" };
  update();
}

function subset() {
  const ids = current.groups.flatMap(({ item, places }) =>
    item.checked ? [item.value] : places.filter(p => p.checked).map(p => p.value));
  current.selection = { kind: "subset", ids };
  update();
}

function update() {
  const format = byId("target").value;
  byId("looks").hidden = format !== "svg";
  const target = format === "svg" ? { format, look: byId("look").value } : { format };
  const { handle, selection, file, unit } = current;
  current.job = { handle, selection, target, allow_repairs: byId("repair").checked };
  const { output, command } = destination(file.name, current.job, unit);
  current.output = output;
  byId("terminal").hidden = !command || !format;
  text("command", command);
  text("copy", "Copy");
  if (!handle) return state("refused", current.refusal);
  clearResults();
  state("planning", "Checking the selection…");
  send("plan", current.job);
}

function showReport({ report, message, artifact, preview: svg, preview_error }) {
  clearResults();
  byId("plan").hidden = false;
  byId("report").href = localUrl(JSON.stringify(report, null, 2), "application/json");
  const { status, selection, transfers } = report;
  const refused = status === "refused";
  const written = status === "written";
  text("title", written ? "Conversion report" : "Conversion plan");
  text("summary", refused ? message :
    `${selection.kind === "whole" ? "Whole file" : "Selection"} · ${selection.definitions} selected · ${transfers.length} transfers`);
  const list = byId("transfers");
  list.replaceChildren();
  for (const t of transfers) {
    const entry = document.createElement("article");
    const title = document.createElement("strong");
    const detail = document.createElement("small");
    if (["unsupported", "missing", "fixed", "invalidated"].includes(t.outcome)) title.className = "loss";
    title.textContent = `${t.item} · ${t.property.replaceAll("_", " ")}`;
    detail.textContent = `${t.origin} → ${t.outcome} · ${t.reason.replaceAll("_", " ")}`;
    entry.append(title, detail, [t.consequence, t.remedy].filter(Boolean).join(" "));
    list.append(entry);
  }
  if (refused) {
    const reasons = {
      incomplete_assembly: "Some parts are missing. Select complete items to export a subset.",
      limit_exceeded: "The browser limit is 25 MiB or 500,000 triangles. Select fewer parts or use the local command.",
      unit_required: "Select the unit of one drawing coordinate.",
      repair_required: "Review the repairs below. Accept them to continue.",
    };
    return state("refused", reasons[report.code] || message);
  }
  if (!written) return state("planned", "Review the plan, then convert the file.");
  state("written", "Conversion complete. FerusCAD read the output back successfully.");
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
    dispose = preview(byId("view"), format, svg || artifact, localUrl);
    text("hint", ["glb", "stl"].includes(format) ? "Drag to orbit. Scroll to zoom." : "Drag to pan. Scroll to zoom.");
  } catch (error) {
    byId("tools").hidden = byId("view").hidden = true;
    text("hint", "Preview unavailable. " + error.message);
  }
  byId("result").scrollIntoView({ block: "nearest" });
}

byId("convert").onclick = () => {
  state("converting", "Converting and checking the output…");
  send("convert", current.job);
};
byId("cancel").onclick = () => restart("Cancelled. Choose another file.");
byId("whole").onclick = whole;
byId("available").onclick = () => { checkAvailable(); subset(); };
byId("unit").onchange = e => open(current.file, e.target.value || null);
for (const id of ["target", "look", "repair"]) byId(id).onchange = update;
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
drop.ondragover = e => { e.preventDefault(); drop.classList.add("over"); };
drop.ondragleave = () => drop.classList.remove("over");
drop.ondrop = e => {
  e.preventDefault();
  drop.classList.remove("over");
  if (phase === "idle") open(e.dataTransfer.files[0]);
};
byId("sample").onclick = () => {
  const ring = "0 SECTION 2 HEADER 9 $INSUNITS 70 4 0 ENDSEC 0 SECTION 2 ENTITIES " +
    "0 CIRCLE 8 flange 10 0 20 0 40 32 0 CIRCLE 8 bore 10 0 20 0 40 16 " +
    "0 CIRCLE 8 bolts 10 24 20 0 40 3 0 CIRCLE 8 bolts 10 -24 20 0 40 3 " +
    "0 CIRCLE 8 bolts 10 0 20 24 40 3 0 CIRCLE 8 bolts 10 0 20 -24 40 3 0 ENDSEC 0 EOF";
  open(new File([ring.replaceAll(" ", "\n") + "\n"], "flange.dxf"));
};
restart();
