"use strict";

const PARTS = {
  "phone-stand": {
    about: "Backrest tilts from 45° to 75° on an M6 hinge. The split front lip leaves a charging slot 3–5 mm above the desk (wired portrait charging needs a desk-edge overhang).",
    promptLabel: "Sample prompt",
    prompt: "Make a 76 mm wide desk stand for my phone. Give it an adjustable backrest, a split front lip and space for a charging cable. Use an M6 bolt for the hinge.",
    guide: {
      filament: "PETG can flex slightly when you tighten the hinge. PLA works for lighter desk use with gentle clamping tension.",
      orientation: "Base: put the flat underside on the bed, with the stops up. Arm: put the flat face that touches the phone on the bed (turned 180° around X).",
      constraints: "Fit a 0.5 mm friction washer on each side of the arm and an M6 bolt with flat washers and locknut (hardware separate). The charging slot sits at deck height (3–5 mm above the desk), so wired portrait charging needs a desk-edge overhang (or charge in landscape or wirelessly). Check bolt-hole bridging, clear loose strands before assembly, and avoid overtightening the hinge; holding torque has not been physically tested.",
    },
    inputs: [
      { name: "width", label: "Width", doc: "Overall width", kind: "length", defaultValue: 76, min: 65, max: 95, step: 1, unit: "mm" },
      { name: "angle", label: "Backrest angle", doc: "Backrest angle above the desk", kind: "angle", defaultValue: 60, min: 45, max: 75, step: 1, unit: "deg" },
      { name: "thickness", label: "Plate thickness", doc: "Base and backrest thickness", kind: "length", defaultValue: 4, min: 3, max: 5, step: 0.5, unit: "mm" },
      { name: "lip", label: "Lip height", doc: "Phone stop above the deck", kind: "length", defaultValue: 13, min: 10, max: 18, step: 1, unit: "mm" },
    ],
  },
  "sensor-enclosure": {
    about: "Two-part PCB enclosure with a flush snap-fit lid (0.3 mm seated clearance), four M2.5 posts, and a front USB-C cutout.",
    promptLabel: "Sample prompt",
    prompt: "Design a two-part snap-fit enclosure for a small PCB (36–100 mm wide, 26–70 mm deep, 18–40 mm interior height) with 2 mm walls, four M2.5 self-tapping mounting posts, a front USB-C cutout, and a flush snap lid with 0.3 mm seated clearance and cantilevered hooks that latch into side windows.",
    guide: {
      filament: "PETG is a good fit because the cantilevered lid hooks must flex inward during insertion, removal, and repeated use. PLA is stiffer and more prone to cracking or permanent set over repeated cycles.",
      orientation: "Base: put the bottom flat on the bed. The top edge of the USB-C cutout prints as a short bridge. Lid: turn it upside down (180° around X) so both snap arms print upward without supports.",
      constraints: "Leaves 0.3 mm seated lid clearance; snap-hook flex during insertion, removal, and repeated cycles depends on filament and print settings, so run a small fit test before a full print.",
    },
    inputs: [
      { name: "board_x", label: "Board width", doc: "Board width (X)", kind: "length", defaultValue: 50, min: 36, max: 100, step: 1, unit: "mm" },
      { name: "board_y", label: "Board depth", doc: "Board depth (Y)", kind: "length", defaultValue: 30, min: 26, max: 70, step: 1, unit: "mm" },
      { name: "room", label: "Interior height", doc: "Interior height from floor to lid", kind: "length", defaultValue: 20, min: 18, max: 40, step: 1, unit: "mm" },
    ],
  },
  "planetary-gearbox": {
    about: "With the outer ring fixed, four turns of the center gear turn the carrier once.",
    promptLabel: "Sample prompt",
    prompt: "Build a 4 to 1 planetary gearbox with three planets on a carrier. Show the planets turning as they travel around the sun. Let me adjust the tooth size, gear thickness and backlash.",
    guide: {
      filament: "PLA holds fine tooth detail and works well when turned by hand. Use PETG or a wear-resistant blend for more heat or load.",
      orientation: "Carrier: print with the pins up. Ring, sun, and planets: lay all five gears flat on the bed with the bores vertical. There are no overhangs.",
      constraints: "Use an external support to hold the ring concentric (4 mm above the desk) and center the sun shaft. Check tooth edges and bores for stringing, keep gears upright, and run light loads since PLA softens under friction.",
    },
    slowRebuild: true,
    inputs: [
      { name: "module", label: "Gear module", doc: "Tooth size", kind: "length", defaultValue: 1.6, min: 1.5, max: 2, step: 0.1, unit: "mm" },
      { name: "thickness", label: "Gear thickness", doc: "Gear face width", kind: "length", defaultValue: 8, min: 6, max: 12, step: 1, unit: "mm" },
      { name: "backlash", label: "Backlash", doc: "Backlash at the pitch circle", kind: "length", defaultValue: 0.3, min: 0.25, max: 0.4, step: 0.05, unit: "mm" },
    ],
  },
  "drawer-organizer": {
    about: "Size the tray to your drawer and choose up to twelve equal compartments with rounded inside corners.",
    promptLabel: "Sample prompt",
    prompt: "Make a drawer tray 140 mm wide, 100 mm deep and 40 mm high with three columns and two rows. Round the corners and let me change the dimensions and wall thickness.",
    guide: {
      filament: "PLA shrinks little as it cools, which helps the wide base stay flat. Use PETG if the drawer gets warm.",
      orientation: "Print with the floor flat on the bed and the compartments open at the top. There are no overhangs.",
      constraints: "Leave clearance around the tray and check your usable build volume. Keep the first layer clean and even to limit corner lift on wide trays.",
    },
    inputs: [
      { name: "width", label: "Width", doc: "Overall width", kind: "length", defaultValue: 140, min: 80, max: 220, step: 1, unit: "mm" },
      { name: "depth", label: "Depth", doc: "Overall depth", kind: "length", defaultValue: 100, min: 80, max: 220, step: 1, unit: "mm" },
      { name: "height", label: "Height", doc: "Overall height", kind: "length", defaultValue: 40, min: 25, max: 65, step: 1, unit: "mm" },
      { name: "cols", label: "Columns", doc: "Compartments across", kind: "int", defaultValue: 3, min: 1, max: 4, step: 1, unit: "" },
      { name: "rows", label: "Rows", doc: "Compartments front to back", kind: "int", defaultValue: 2, min: 1, max: 3, step: 1, unit: "" },
      { name: "wall", label: "Wall thickness", doc: "Floor, sides and dividers", kind: "length", defaultValue: 2.4, min: 2, max: 4, step: 0.2, unit: "mm" },
    ],
  },
  "cable-organizer": {
    about: "Keep charging and desk cables separated in rounded snap-in channels sized to your cable diameter.",
    promptLabel: "Sample prompt",
    prompt: "Make a flat-bottomed desk cable organizer for five 5.5 mm charging cables with rounded channels, narrowed top retention jaws, chamfered lead-in slots, and controls for cable size, count, clip depth, and base thickness.",
    guide: {
      filament: "PETG is recommended over PLA so the retention jaws can flex slightly as cables snap in without cracking.",
      orientation: "Print flat on the base with the cable slots facing up.",
      constraints: "Match the cable diameter to your cord jacket so the narrowed jaws hold firmly without pinching. Mount on a clean, flat surface with double-sided tape.",
    },
    inputs: [
      { name: "cable_dia", label: "Cable diameter", kind: "length", defaultValue: 5.5, min: 4, max: 10, step: 0.5, unit: "mm" },
      { name: "count", label: "Cable slots", kind: "int", defaultValue: 5, min: 3, max: 8, step: 1, unit: "" },
      { name: "depth", label: "Clip depth", kind: "length", defaultValue: 22, min: 18, max: 30, step: 1, unit: "mm" },
      { name: "base", label: "Base thickness", kind: "length", defaultValue: 4, min: 3, max: 6, step: 0.5, unit: "mm" },
    ],
  },
  "battery-tray": {
    about: "Pick AAA, AA, C, or 18650 cells and choose the grid size for a compact upright battery organizer.",
    promptLabel: "Sample prompt",
    prompt: "Make an upright organizer tray for AA batteries in a 4 by 2 grid with rounded corners and beveled pocket openings. Let me switch between AAA, AA, C, and 18650 cells and adjust the columns, rows, and wall thickness.",
    guide: {
      filament: "PLA prints cleanly for rigid indoor drawer storage. Use PETG if the tray will sit in a warm garage or vehicle.",
      orientation: "Print flat on the base with the battery cells open at the top.",
      constraints: "Pocket clearance is sized for standard cell sleeves; thick rewraps or oversized cells may need a looser print profile. Store lithium cells with intact insulation.",
    },
    inputs: [
      { name: "battery", label: "Battery size", kind: "choice", defaultValue: "AA", choices: ["AAA", "AA", "C", "Li18650"], choiceLabels: { Li18650: "18650" } },
      { name: "cols", label: "Columns", kind: "int", defaultValue: 4, min: 2, max: 6, step: 1, unit: "" },
      { name: "rows", label: "Rows", kind: "int", defaultValue: 2, min: 1, max: 4, step: 1, unit: "" },
      { name: "wall", label: "Wall and floor thickness", kind: "length", defaultValue: 2.4, min: 2, max: 4, step: 0.2, unit: "mm" },
    ],
  },
  "plant-pot": {
    about: "A two-part planter pot with a ring of drainage holes and a matching raised saucer tray.",
    promptLabel: "Sample prompt",
    prompt: "Design a 95 mm diameter, 85 mm tall plant pot with a center and outer ring of drainage holes, plus a matching drainage saucer with raised internal ribs so water drains freely. Let me adjust the pot diameter, height, drainage hole size, and wall thickness.",
    guide: {
      filament: "PETG is recommended for water resistance and continuous contact with damp soil.",
      orientation: "Pot: Print upright flat on its bottom with the rim at the top. Tray: Print upright flat on its bottom with the raised ribs facing up.",
      assembly: "Set the pot onto the four raised ribs inside the drainage tray so the centering stops hold it in place.",
      constraints: "Use 3 to 4 wall loops and a solid, sealed bottom layer in your slicer for watertight walls.",
    },
    inputs: [
      { name: "diameter", label: "Pot diameter", kind: "length", defaultValue: 95, min: 70, max: 130, step: 5, unit: "mm" },
      { name: "height", label: "Pot height", kind: "length", defaultValue: 85, min: 60, max: 120, step: 5, unit: "mm" },
      { name: "drainage", label: "Drainage hole", kind: "length", defaultValue: 10, min: 6, max: 14, step: 1, unit: "mm" },
      { name: "wall", label: "Wall thickness", kind: "length", defaultValue: 3, min: 2.4, max: 4.4, step: 0.2, unit: "mm" },
    ],
  },
  "wall-bracket": {
    about: "Countersunk M4 holes stay 10 mm from the edges as you change the bracket width.",
    promptLabel: "Sample prompt",
    prompt: "Make a gusseted L-shaped wall bracket with parametric width (40–100 mm), reach (45–80 mm), and height (55–100 mm). Use 5 mm plates, a 6 mm center gusset with a 4 mm inside fillet, and pairs of countersunk M4 screw holes kept 10 mm from the side edges. Orient it flat on the backplate for support-free printing.",
    guide: {
      filament: "Use PETG or ASA with extra walls for constant loads, because they creep less than PLA. PLA works for light indoor shelving.",
      orientation: "Put the backplate flat on the bed (turned -90° around X) so the gusset prints without supports. This puts layer lines perpendicular to the arm root, which is the weak direction under vertical arm loads. For high arm loads, print it on its side with supports.",
      constraints: "Use at least four walls. Avoid PLA near heat sources, and check the fit of the screw holes on your printer before you install the bracket.",
    },
    inputs: [
      { name: "width", label: "Width", doc: "Bracket width along the wall", kind: "length", defaultValue: 44, min: 40, max: 100, step: 1, unit: "mm" },
      { name: "reach", label: "Reach", doc: "Arm depth from the wall", kind: "length", defaultValue: 55, min: 45, max: 80, step: 1, unit: "mm" },
      { name: "height", label: "Height", doc: "Backplate height along the wall", kind: "length", defaultValue: 65, min: 55, max: 100, step: 1, unit: "mm" },
    ],
  },
  "barrel-hinge": {
    about: "Prints in place without supports as one interlocked part with 0.35 mm internal cone clearance.",
    promptLabel: "Sample prompt",
    prompt: "Build a support-free print-in-place barrel hinge with parametric leaf reach (28–60 mm), five 9.2 mm knuckles capturing internal cones with at least 0.35 mm body gap and first-layer clearance, and countersunk M4 mounting holes on both leaves.",
    guide: {
      filament: "PLA gives crisp internal clearances, so the hinge breaks free easily. PETG is tougher and works outdoors, but stringing can tighten the 0.35 mm internal cone clearance.",
      orientation: "Print it flat and open, as one piece, with the 45° chamfers under the barrel facing down. It needs no supports.",
      constraints: "A first layer that spreads (elephant's foot) can fuse the 0.5 mm gap between knuckles. Turn on elephant's-foot compensation in your slicer, and tune retraction so the internal cones break free cleanly.",
    },
    inputs: [
      { name: "reach", label: "Leaf reach", doc: "Distance from the hinge axis to each leaf edge", kind: "length", defaultValue: 32, min: 28, max: 60, step: 1, unit: "mm" },
    ],
  },
  "spur-gears": {
    about: "An 18-tooth pinion meshed with a 24–60-tooth wheel on a two-pin base; pin spacing updates with the tooth count.",
    promptLabel: "Sample prompt",
    prompt: "Create a meshing 18-tooth involute pinion and parametric wheel (24–60 teeth, module 2 mm, 0.2 mm backlash, 5–15 mm thickness, 8 mm bore) mounted on a two-pin base frame with chamfered pins, lightening cutouts in the wheel, and verified 360° counter-rotating gear mesh and drop-in assembly order.",
    guide: {
      filament: "PLA gives crisp teeth and low friction for light loads. Use PETG or a wear-resistant blend for heat or a working drive.",
      orientation: "Print the frame, pinion, and wheel flat on one plate. There are no overhangs.",
      constraints: "Side loads shear the vertical pins across their layer lines, so use at least four walls. Slower outer walls give more accurate teeth. If your printer runs tight, test the fit of one pin and bore first.",
    },
    inputs: [
      { name: "teeth", label: "Wheel teeth", doc: "Teeth on the larger gear", kind: "int", defaultValue: 36, min: 24, max: 60, step: 1, unit: "" },
      { name: "thickness", label: "Gear thickness", doc: "Gear thickness", kind: "length", defaultValue: 8, min: 5, max: 15, step: 1, unit: "mm" },
    ],
  },
};

/* ---- tabs, with the arrow keys as well */
function select(tab) {
  if (!tab) return;
  for (const other of tab.closest("[role=tablist]").querySelectorAll("[role=tab]")) {
    const on = other === tab;
    other.setAttribute("aria-selected", String(on));
    other.tabIndex = on ? 0 : -1;
    if (!other.dataset.demo) document.getElementById(other.getAttribute("aria-controls")).hidden = !on;
  }
  if (tab.dataset.demo) {
    show(tab);
  } else {
    document.dispatchEvent(new CustomEvent("feruscad:tab-change", { detail: { id: tab.id } }));
  }
}

for (const list of document.querySelectorAll("[role=tablist]")) {
  const tabs = [...list.querySelectorAll("[role=tab]")];
  list.addEventListener("click", (event) => {
    const tab = event.target.closest("[role=tab]");
    if (tab) select(tab);
  });
  list.addEventListener("keydown", (event) => {
    const at = tabs.indexOf(document.activeElement);
    const next = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: tabs.length - 1 }[event.key];
    if (at < 0 || next === undefined) return;
    event.preventDefault();
    const tab = tabs[(next + tabs.length) % tabs.length];
    tab.focus();
    select(tab);
  });
}

for (const button of document.querySelectorAll("[data-open]")) {
  button.addEventListener("click", () => {
    const tab = document.getElementById(button.dataset.open);
    select(tab);
    tab.focus({ preventScroll: true });
  });
}

/* ---- copy */
for (const button of document.querySelectorAll(".copy")) {
  let resetTimer;
  button.setAttribute("aria-live", "polite");
  button.addEventListener("click", async () => {
    const code = button.parentElement.querySelector("code");
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = "Copied";
    } catch {
      // without the right to write, the text is at least selected
      getSelection().selectAllChildren(code);
      button.textContent = "Selected";
    }
    clearTimeout(resetTimer);
    resetTimer = setTimeout(() => { button.textContent = "Copy"; }, 1600);
  });
}

/* ---- colors for .fcad and for the answer of `check`. Everything goes in as text, never as HTML */
const TOKENS = [
  ["c", /\/\/.*/y],
  ["s", /"(?:[^"\\]|\\.)*"/y],
  ["n", /\b\d+(?:\.\d+)?(?:[a-z]+\d*)?\b/y],
  ["w", /\b(?:input|let|fn|for|in|with|if|else|match|enum|struct|return|true|false)\b/y],
  ["t", /\b[A-Z][A-Za-z0-9]*\b/y],
  ["", /[A-Za-z_]\w*|\s+|./y],
];

function span(kind, text) {
  if (!kind) return document.createTextNode(text);
  const node = document.createElement("span");
  node.className = kind;
  node.textContent = text;
  return node;
}

function colored(source) {
  const out = document.createDocumentFragment();
  for (let at = 0; at < source.length;) {
    for (const [kind, pattern] of TOKENS) {
      pattern.lastIndex = at;
      const found = pattern.exec(source);
      if (!found) continue;
      out.append(span(kind, found[0]));
      at = pattern.lastIndex;
      break;
    }
  }
  return out;
}

function answered(text) {
  const out = document.createDocumentFragment();
  for (const line of text.trimEnd().split("\n")) {
    const word = /^(holds|warns|ok|refused|error)\b/.exec(line)?.[0] ?? "";
    out.append(span(word, word), line.slice(word.length) + "\n");
  }
  return out;
}

function fmtCheckNumber(raw) {
  const num = Number(raw);
  if (!Number.isFinite(num)) return String(raw);
  if (Math.abs(num - Math.round(num)) < 0.005) return String(Math.round(num));
  if (Math.abs(num * 10 - Math.round(num * 10)) < 0.005) return num.toFixed(1);
  return num.toFixed(2).replace(/0$/, "");
}

function cleanCheckLine(line) {
  return line
    .replace(/\s*\[evidence:[^\]]*\]/gi, "")
    .replace(/^(?:refused|fails|error(?:\[\w+\])?|warns|warning):\s*/i, "")
    .replace(/^(?:refused|fails|warns)\s+/i, "")
    .trim();
}

function parseCheckSummary(text) {
  const lines = String(text || "").split("\n").map((l) => l.trim()).filter(Boolean);
  const parts = [];
  const problems = [];
  const warnings = [];
  const notes = [];
  const failedKinds = new Set();
  const closed = [];
  const crossing = [];
  const bodies = [];
  const hollows = [];
  const overhangs = [];
  const midAir = [];
  const bed = [];
  const clearances = [];
  const bodyGaps = [];
  const firstLayers = [];
  const motions = [];
  const assemblyOrders = [];
  let overlapZero = false;
  let platesCount = null;
  let bedDims = "";
  let holdsLineCount = 0;
  let declaredHoldTotal = null;

  for (const line of lines) {
    const partMatch = /^part\s+([^:]+):\s+size\s+\(([^,]+)mm,\s*([^,]+)mm,\s*([^)]+)mm\)/.exec(line);
    if (partMatch) {
      parts.push({
        name: partMatch[1].trim(),
        x: fmtCheckNumber(partMatch[2]),
        y: fmtCheckNumber(partMatch[3]),
        z: fmtCheckNumber(partMatch[4]),
      });
      continue;
    }

    if (/^(?:refused|fails|error)\b/i.test(line)) {
      const kindMatch = /^(?:refused|fails)\s+([a-z-]+):/i.exec(line);
      if (kindMatch) failedKinds.add(kindMatch[1].toLowerCase());
      const cleaned = cleanCheckLine(line);
      if (cleaned) problems.push(cleaned);
      continue;
    }

    if (/^(?:warns|warning)\b/i.test(line)) {
      const kindMatch = /^warns\s+([a-z-]+):/i.exec(line);
      if (kindMatch) failedKinds.add(kindMatch[1].toLowerCase());
      const cleaned = cleanCheckLine(line);
      if (cleaned) warnings.push(cleaned);
      continue;
    }

    const noteMatch = /^note\s+([^:]+):\s*(.+)$/.exec(line);
    if (noteMatch && !/^nobody\b/i.test(noteMatch[1].trim())) {
      const textNote = cleanCheckLine(noteMatch[2]);
      if (textNote) notes.push(`${noteMatch[1].trim()}: ${textNote}`);
      continue;
    }

    const totalMatch = /^(\d+)\s+hold$/.exec(line);
    if (totalMatch) {
      declaredHoldTotal = Number(totalMatch[1]);
      continue;
    }

    const holdsMatch = /^holds\s+([^:]+):(?:\s*(.*))$/.exec(line);
    if (!holdsMatch) continue;
    holdsLineCount += 1;
    const key = holdsMatch[1].trim();
    const rest = (holdsMatch[2] || "").trim();

    if (key === "plates") {
      const pm = /take\s+(\d+)\s+plate/i.exec(rest);
      if (pm) platesCount = Number(pm[1]);
      continue;
    }

    const colonIdx = rest.indexOf(":");
    const subKey = colonIdx >= 0 ? key : key;
    const detail = colonIdx >= 0 ? rest.slice(colonIdx + 1).trim() : rest;

    if (subKey === "closed") {
      closed.push(/^0\b/.test(detail));
    } else if (subKey === "crossing") {
      crossing.push(/^0\b/.test(detail));
    } else if (subKey === "bodies") {
      const bm = /^(\d+)\b/.exec(detail);
      if (bm) bodies.push(Number(bm[1]));
    } else if (subKey === "hollows") {
      hollows.push(/^0\b/.test(detail));
    } else if (subKey === "overlap") {
      if (/^0mm3\b/i.test(detail) || /no two pieces share material/i.test(detail)) {
        overlapZero = true;
      }
    } else if (subKey === "clearance") {
      const cm = /^([0-9.]+)mm\b/i.exec(detail);
      if (cm) clearances.push(Number(cm[1]));
    } else if (subKey === "body-gap") {
      const gm = /^([0-9.]+)mm\b/i.exec(detail);
      if (gm) bodyGaps.push(Number(gm[1]));
    } else if (subKey === "first-layer") {
      const fm = /^([0-9.]+)mm\b/i.exec(detail);
      if (fm) firstLayers.push(Number(fm[1]));
    } else if (subKey === "motion") {
      const mm = /^([0-9.]+)mm\b/i.exec(detail);
      if (mm) motions.push(Number(mm[1]));
    } else if (subKey === "assembly-order") {
      const am = /(\d+)\s+step/i.exec(detail);
      if (am) assemblyOrders.push(Number(am[1]));
    } else if (subKey === "overhang") {
      if (/^0mm2\b/i.test(detail)) {
        overhangs.push("none");
      } else if (/prints without supports/i.test(detail)) {
        overhangs.push("small");
      } else {
        overhangs.push("other");
      }
    } else if (subKey === "mid-air") {
      midAir.push(/^0\b/.test(detail));
    } else if (subKey === "bed") {
      bed.push(/^0mm\b/i.test(detail));
      if (!bedDims) {
        const bdm = /bed\s+([0-9.]+)\s*x\s*([0-9.]+)\s*mm,\s*([0-9.]+)\s*mm\s+high/i.exec(detail);
        if (bdm) bedDims = `${fmtCheckNumber(bdm[1])} × ${fmtCheckNumber(bdm[2])} × ${fmtCheckNumber(bdm[3])} mm`;
      }
    }
  }

  const facts = [];
  if (bodies.length > 0 && !failedKinds.has("bodies")) {
    if (bodies.length === 1 && bodies[0] === 1) {
      facts.push("One solid piece");
    } else if (bodies.length === 1 && bodies[0] > 1) {
      facts.push(`${bodies[0]} separate interlocked bodies`);
    } else if (bodies.every((n) => n === 1)) {
      facts.push(`${bodies.length} separate solid parts`);
    }
  }
  if (closed.length > 0 && closed.every(Boolean) && !failedKinds.has("closed")) {
    facts.push("No open edges or flat triangles");
  }
  if (crossing.length > 0 && crossing.every(Boolean) && !failedKinds.has("crossing")) {
    facts.push("No self-intersecting faces");
  }
  if (hollows.length > 0 && hollows.every(Boolean) && !failedKinds.has("hollows")) {
    facts.push("No sealed internal voids");
  }
  if (overlapZero && !failedKinds.has("overlap")) {
    facts.push("Parts do not overlap");
  }
  if (clearances.length > 0 && !failedKinds.has("clearance")) {
    facts.push(`Part clearance: ${fmtCheckNumber(Math.min(...clearances))} mm`);
  }
  if (bodyGaps.length > 0 && !failedKinds.has("body-gap")) {
    facts.push(`Internal gap between bodies: ${fmtCheckNumber(Math.min(...bodyGaps))} mm`);
  }
  if (firstLayers.length > 0 && !failedKinds.has("first-layer")) {
    facts.push(`First-layer gap: ${fmtCheckNumber(Math.min(...firstLayers))} mm`);
  }
  if (motions.length > 0 && !failedKinds.has("motion")) {
    facts.push(`Moving clearance: ${fmtCheckNumber(Math.min(...motions))} mm across travel`);
  }
  if (assemblyOrders.length > 0 && !failedKinds.has("assembly-order")) {
    const steps = assemblyOrders[0];
    facts.push(`Assembly path clear (${steps} ${steps === 1 ? "step" : "steps"})`);
  }
  if (
    overhangs.length > 0 &&
    !failedKinds.has("overhang") &&
    !failedKinds.has("mid-air") &&
    (midAir.length === 0 || midAir.every(Boolean))
  ) {
    if (overhangs.every((kind) => kind === "none")) {
      facts.push("No steep overhangs (>40°)");
    } else if (overhangs.every((kind) => kind === "none" || kind === "small")) {
      facts.push("Only short bridges or ledges (>40°); no mid-air starts");
    }
  }
  if (platesCount != null && !failedKinds.has("plates") && !failedKinds.has("bed") && (bed.length === 0 || bed.every(Boolean))) {
    const plateWord = platesCount === 1 ? "plate" : "plates";
    facts.push(bedDims ? `Fits on ${platesCount} ${plateWord} (${bedDims} default bed)` : `Fits on ${platesCount} ${plateWord}`);
  }

  return {
    parts,
    problems,
    warnings,
    notes,
    facts,
    holdsTotal: declaredHoldTotal ?? holdsLineCount,
  };
}

function renderCheckSummary(text) {
  const host = byId("demo-check-summary");
  if (!host) return;
  const parsed = parseCheckSummary(text);
  const frag = document.createDocumentFragment();

  const head = document.createElement("div");
  head.className = "check-head";
  const badge = document.createElement("span");
  badge.className = "check-badge";
  if (parsed.problems.length > 0) {
    badge.classList.add("is-problem");
    badge.textContent = `${parsed.problems.length} ${parsed.problems.length === 1 ? "problem" : "problems"} found`;
  } else if (parsed.warnings.length > 0) {
    badge.classList.add("is-warn");
    badge.textContent = `${parsed.warnings.length} ${parsed.warnings.length === 1 ? "warning" : "warnings"}`;
  } else if (parsed.holdsTotal > 0) {
    badge.textContent = `${parsed.holdsTotal} geometry ${parsed.holdsTotal === 1 ? "check" : "checks"} passed`;
  } else {
    badge.textContent = "Geometry checks";
  }
  head.append(badge);
  frag.append(head);

  if (parsed.problems.length > 0 || parsed.warnings.length > 0) {
    const list = document.createElement("ul");
    list.className = "check-issues";
    for (const msg of parsed.problems) {
      const li = document.createElement("li");
      li.textContent = msg;
      list.append(li);
    }
    for (const msg of parsed.warnings) {
      const li = document.createElement("li");
      li.className = "is-warn";
      li.textContent = msg;
      list.append(li);
    }
    frag.append(list);
  }

  if (parsed.parts.length > 0) {
    const partsList = document.createElement("ul");
    partsList.className = "check-parts";
    for (const part of parsed.parts) {
      const li = document.createElement("li");
      const name = document.createElement("span");
      name.className = "check-part-name";
      name.textContent = parsed.parts.length === 1 ? "Dimensions" : part.name;
      const dims = document.createElement("span");
      dims.className = "check-part-dims";
      dims.textContent = `${part.x} × ${part.y} × ${part.z} mm`;
      li.append(name, dims);
      partsList.append(li);
    }
    frag.append(partsList);
  }

  if (parsed.facts.length > 0) {
    const list = document.createElement("ul");
    list.className = "check-facts";
    for (const fact of parsed.facts) {
      const li = document.createElement("li");
      li.textContent = fact;
      list.append(li);
    }
    frag.append(list);
  }

  if (parsed.notes.length > 0) {
    const note = document.createElement("p");
    note.className = "check-notes";
    note.textContent = parsed.notes.join(" ");
    frag.append(note);
  }

  host.replaceChildren(frag);
}

function applyCheckText(text, { collapseDetails = false } = {}) {
  byId("demo-check").replaceChildren(answered(text.replace(/^ok, checked in .*$/gm, "ok")));
  renderCheckSummary(text);
  if (collapseDetails) {
    const details = byId("demo-check-details");
    if (details) details.open = false;
  }
}

/* ---- the parts */
const byId = (id) => document.getElementById(id);
let shown = "";
let selectionToken = 0;
let sourceToken = 0;
let checkToken = 0;
let cadToken = 0;
let viewerCustomized = false;
const activeBlobUrls = { threemf: null, fcad: null, viewer: null };
const staticTextCache = new Map();

function isCurrent(slug, token) {
  return Boolean(slug) && slug === shown && token === selectionToken;
}

function swapBlobUrl(slot, nextUrl) {
  const prev = activeBlobUrls[slot];
  if (prev && prev !== nextUrl) URL.revokeObjectURL(prev);
  activeBlobUrls[slot] = nextUrl || null;
}

// A rebuilt model takes the place of the last one inside of the page that the viewer already has, so nothing around it blinks.
// Only a viewer that has not loaded yet, or cannot do that, gets another page. Then the iframe holds the view for that page:
// `leaving` is the page that is still on screen after the request for the next one
let leaving = null;
// whether the checks of the model that was asked for last still run
let viewerUnchecked = false;
// a model whose page is still on its way, and whether the one on screen until then was checked
let awaited = null;

function holdView(view) {
  if (!leaving.isSameModel) return;
  const own = leaving.page.defaultView?.fcadViewer?.view(leaving.isUnchecked);
  if (own) view.dataset.fcadView = own;
}

function takeInPlace(view, html, isUnchecked) {
  if (leaving || view.contentDocument?.readyState !== "complete") return false;
  return view.contentWindow.fcadViewer?.updateHtml?.(html, isUnchecked) === true;
}

function replaceViewer(view, html, url) {
  const isUnchecked = awaited ? awaited.isUnchecked : viewerUnchecked;
  awaited = null;
  if (takeInPlace(view, html, isUnchecked)) return;
  const page = view.contentDocument;
  if (page && page !== leaving?.page) {
    leaving = { page, isSameModel: true, isUnchecked };
    holdView(view);
    // somebody can still turn or reset the old page while the new one loads
    page.defaultView.addEventListener("pagehide", () => {
      if (leaving?.page === page) holdView(view);
    }, { once: true });
  }
  navigateViewer(view, url);
}

async function replaceByExample(view, url) {
  const own = { isUnchecked: awaited ? awaited.isUnchecked : viewerUnchecked };
  awaited = own;
  let html = "";
  try {
    const answer = await fetch(url);
    if (answer.ok) html = await answer.text();
  } catch {
    // the iframe asks for the page itself below, and shows what the browser says about it
  }
  if (awaited === own) replaceViewer(view, html, url);
}

function openNewModel(view, url) {
  awaited = null;
  delete view.dataset.fcadView;
  leaving = { page: view.contentDocument, isSameModel: false, isUnchecked: false };
  navigateViewer(view, url);
}

function navigateViewer(view, url) {
  view.removeAttribute("srcdoc");
  // keep viewer updates out of the browser history
  try {
    view.contentWindow.location.replace(url);
  } catch {
    view.src = url;
  }
}

// Back can restore the iframe to a page from an earlier visit, or start a delayed load for another model
let repairedSelection = 0;

function showsSelectedModel(view) {
  try {
    const { href, pathname } = view.contentWindow.location;
    if (href === "about:blank") return true;
    if (activeBlobUrls.viewer && href.split("#")[0] === activeBlobUrls.viewer) return true;
    return pathname.match(/\/demos\/([^/]+)\/viewer(?:\.html)?$/)?.[1] === shown;
  } catch {
    return false;
  }
}

function repairViewer(view) {
  // one attempt for each selection, so a page that cannot load is not requested forever
  if (showsSelectedModel(view) || repairedSelection === selectionToken) return;
  repairedSelection = selectionToken;
  openNewModel(view, activeBlobUrls.viewer || new URL(`demos/${shown}/viewer.html`, location.href).href);
}

function clearCadDownloads() {
  const menu = byId("demo-cad-menu");
  const count = byId("demo-cad-count");
  const list = byId("demo-cad-list");
  if (!menu || !count || !list) return;
  menu.open = false;
  menu.hidden = true;
  count.textContent = "0";
  list.replaceChildren();
}

function setLinkDisabled(id, disabled, href) {
  const link = byId(id);
  if (!link) return;
  if (disabled) {
    // a disabled link must not offer a stale file in its context menu
    link.removeAttribute("href");
    link.setAttribute("aria-disabled", "true");
    link.tabIndex = -1;
    link.dataset.pending = "true";
  } else {
    link.href = href;
    link.removeAttribute("aria-disabled");
    link.removeAttribute("tabindex");
    delete link.dataset.pending;
  }
}

function setDownloadLinksDisabled(disabled) {
  const links = [
    ["demo-3mf", activeBlobUrls.threemf || `demos/${shown}/${shown}.3mf`],
    ["demo-get", activeBlobUrls.fcad || `demos/${shown}/model.fcad`],
  ];
  for (const [id, href] of links) setLinkDisabled(id, disabled, href);
}

// Full screen opens a page of its own, which could not take back a model that its checks refuse
function setViewerPending(slug, pending, token = undefined) {
  if (!isCurrent(slug, token)) return false;
  viewerUnchecked = pending;
  setLinkDisabled("demo-open", pending, activeBlobUrls.viewer || `demos/${slug}/viewer.html`);
  return true;
}

for (const id of ["demo-3mf", "demo-get", "demo-open"]) {
  const link = byId(id);
  if (!link) continue;
  link.addEventListener("click", (event) => {
    if (link.getAttribute("aria-disabled") === "true") {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  });
}

function setDownloadsPending(slug, pending, token = undefined) {
  if (!isCurrent(slug, token)) return false;
  if (pending) {
    // invalidate and hide default-size CAD downloads as soon as sliders diverge from applied/default state
    cadToken += 1;
    clearCadDownloads();
    setDownloadLinksDisabled(true);
  } else {
    setDownloadLinksDisabled(false);
  }
  return true;
}

function decorateBlobViewerHtml(slug, html) {
  const pickerSrc = new URL("demos/viewer-picker.js", location.href).href;
  const demosBase = new URL("demos/", location.href).href;
  const metaTags = `<meta name="feruscad-demo" content="${slug}"><meta name="feruscad-demos-base" content="${demosBase}">`;
  let next = html;
  if (!next.includes('name="feruscad-demo"')) {
    next = next.replace("</head>", `${metaTags}\n</head>`);
  }
  const relativeTag = '<script src="../viewer-picker.js"></script>';
  const scriptTag = `<script src="${pickerSrc}"></script>`;
  if (next.includes(relativeTag)) {
    // the meta tags come first, as the picker reads them while the head loads
    next = next.replace(relativeTag, "").replace("</head>", `${scriptTag}\n</head>`);
  } else if (!next.includes("viewer-picker.js")) {
    next = next.replace("</head>", `${scriptTag}\n</head>`);
  }
  return next;
}

function setViewerHtml(slug, html = null, token = undefined) {
  if (!isCurrent(slug, token)) return false;
  const view = byId("demo-view");
  const openLink = byId("demo-open");
  if (html != null) {
    // use a same-origin blob URL so contentDocument, postMessage, and Full screen all work
    const viewerUrl = URL.createObjectURL(
      new Blob([decorateBlobViewerHtml(slug, html)], { type: "text/html;charset=utf-8" }),
    );
    swapBlobUrl("viewer", viewerUrl);
    viewerCustomized = true;
    openLink.href = viewerUrl;
    replaceViewer(view, html, viewerUrl);
    return true;
  }
  const staticPath = `demos/${slug}/viewer.html`;
  swapBlobUrl("viewer", null);
  openLink.href = staticPath;
  if (viewerCustomized) {
    viewerCustomized = false;
    replaceByExample(view, new URL(staticPath, location.href).href);
  }
  return true;
}

function setDownloads(slug, overrides = null, token = undefined) {
  if (!isCurrent(slug, token)) return false;
  const link3mf = byId("demo-3mf");
  const linkFcad = byId("demo-get");
  if (overrides != null) {
    if (!overrides.threemfUrl || !overrides.fcadUrl) {
      throw new TypeError("setDownloads requires both threemfUrl and fcadUrl");
    }
    // pre-exported CAD formats reflect default dimensions only, so invalidate & hide them while custom sliders are active
    cadToken += 1;
    clearCadDownloads();
    swapBlobUrl("threemf", overrides.threemfUrl);
    swapBlobUrl("fcad", overrides.fcadUrl);
  } else {
    swapBlobUrl("threemf", null);
    swapBlobUrl("fcad", null);
    const nextCadToken = ++cadToken;
    loadCadDownloads(slug, token, nextCadToken);
  }
  setDownloadLinksDisabled(false);
  link3mf.download = `${slug}.3mf`;
  linkFcad.download = `${slug}.fcad`;
  return true;
}

async function fill(node, slug, file, paint, getToken, expectedToken, expectedSelectionToken) {
  const key = `${slug}/${file}`;
  const notifySource = (text) => {
    if (file === "model.fcad") {
      document.dispatchEvent(new CustomEvent("feruscad:source-loaded", {
        detail: { slug, token: expectedSelectionToken, source: text },
      }));
    }
  };
  const applyLoaded = (text) => {
    if (file === "check.txt") {
      applyCheckText(text, { collapseDetails: true });
      byId("checks")?.scrollTo(0, 0);
    } else {
      node.replaceChildren(paint(text));
      node.parentElement.scrollTo(0, 0);
      notifySource(text);
    }
  };
  if (staticTextCache.has(key)) {
    const text = staticTextCache.get(key);
    if (shown === slug && getToken() === expectedToken) {
      applyLoaded(text);
    }
    return;
  }
  try {
    node.textContent = "Loading…";
    if (file === "check.txt") {
      const host = byId("demo-check-summary");
      if (host) host.innerHTML = '<p class="check-loading">Loading checks…</p>';
    }
    const answer = await fetch(`demos/${slug}/${file}`);
    if (!answer.ok) throw new Error(String(answer.status));
    const text = await answer.text();
    staticTextCache.set(key, text);
    if (shown === slug && getToken() === expectedToken) {
      applyLoaded(text);
    }
  } catch {
    if (shown !== slug || getToken() !== expectedToken) return;
    const link = document.createElement("a");
    link.href = `demos/${slug}/${file}`;
    link.textContent = file;
    node.replaceChildren("Could not load ", link, ". Open it directly.");
    if (file === "check.txt") {
      const host = byId("demo-check-summary");
      if (host) host.innerHTML = '<p class="check-loading">Could not load checks for this model.</p>';
    }
  }
  if (shown === slug && getToken() === expectedToken) {
    (file === "check.txt" ? byId("checks") : node.parentElement)?.scrollTo(0, 0);
  }
}

function restoreDefaults(slug, token = undefined) {
  if (!isCurrent(slug, token)) return false;
  byId("demo-export").textContent = `feruscad export ${slug}.fcad`;
  setDownloads(slug, null, token);
  setViewerHtml(slug, null, token);
  setViewerPending(slug, false, token);
  const mySourceToken = ++sourceToken;
  const myCheckToken = ++checkToken;
  const effectiveToken = token ?? selectionToken;
  fill(byId("demo-source"), slug, "model.fcad", colored, () => sourceToken, mySourceToken, effectiveToken);
  fill(byId("demo-check"), slug, "check.txt", answered, () => checkToken, myCheckToken, effectiveToken);
  return true;
}

const FORMAT_LABELS = {
  step: "STEP",
  fcstd: "FreeCAD",
  f3d: "Fusion 360",
  sldprt: "SOLIDWORKS",
  ipt: "Inventor",
  xt: "Parasolid (.x_t)",
  xb: "Parasolid (.x_b)",
  stl: "STL",
};

const EDITABILITY_LABELS = {
  editable_history: "Editable history",
  editable_history_with_lost_sizes: "Editable history, some sizes fixed",
  numeric_features: "Numeric features",
  numeric_and_fixed: "Numeric + fixed solid",
  checked_intermediate_solid: "Intermediate solid",
  fixed_solid: "Fixed solid",
  mesh: "Mesh",
  source: "Source",
};

async function loadCadDownloads(slug, expectedSelectionToken, expectedCadToken) {
  const menu = byId("demo-cad-menu");
  const count = byId("demo-cad-count");
  const list = byId("demo-cad-list");
  const note = byId("demo-cad-note");
  if (!menu || !count || !list || !note) return;
  const isCurrentCad = () => isCurrent(slug, expectedSelectionToken) && cadToken === expectedCadToken;
  clearCadDownloads();
  try {
    const answer = await fetch(`demos/${slug}/downloads/downloads.json`);
    if (!answer.ok || !isCurrentCad()) return;
    const manifest = await answer.json();
    if (!isCurrentCad()) return;
    const items = (manifest.downloads || []).filter((entry) => entry.format !== "fcad" && entry.format !== "3mf");
    if (!items.length) return;
    const fragment = document.createDocumentFragment();
    for (const entry of items) {
      const li = document.createElement("li");
      const link = document.createElement("a");
      link.href = `demos/${slug}/downloads/${entry.file}`;
      link.download = entry.file;
      const formatName = entry.format === "step" && entry.schema
        ? `${FORMAT_LABELS.step} ${entry.schema}`
        : (FORMAT_LABELS[entry.format] || entry.format.toUpperCase());
      const scopeName = entry.scope === "assembly"
        ? "Full assembly"
        : (entry.part ? `Part: ${entry.part}` : "Part");
      const editName = EDITABILITY_LABELS[entry.editability] || entry.editability;
      const title = document.createElement("strong");
      title.textContent = formatName;
      const detail = document.createElement("span");
      detail.className = "cad-meta";
      detail.textContent = `${scopeName} · ${editName} · ${entry.file}`;
      link.append(title, detail);
      li.append(link);
      fragment.append(li);
    }
    list.replaceChildren(fragment);
    count.textContent = String(items.length);
    const hasPartOnly = items.some((entry) => entry.scope === "part") && items.some((entry) => entry.scope === "assembly");
    const editNote = "Use Customize or edit the .fcad file to change dimensions.";
    note.textContent = hasPartOnly
      ? `Some formats include the full assembly. Others have a separate file for each part. ${editNote}`
      : editNote;
    menu.hidden = false;
  } catch {
    if (isCurrentCad()) clearCadDownloads();
  }
}

function show(tab) {
  const slug = tab.dataset.demo;
  if (slug === shown) return;
  const first = shown === "";
  shown = slug;
  rememberSelection(slug);
  const mySelectionToken = ++selectionToken;
  const mySourceToken = ++sourceToken;
  const myCheckToken = ++checkToken;
  swapBlobUrl("viewer", null);
  viewerCustomized = false;
  const folder = `demos/${slug}`;
  byId("demo").setAttribute("aria-labelledby", tab.id);
  const part = PARTS[slug];
  byId("demo-about").textContent = part.about;
  byId("demo-export").textContent = `feruscad export ${slug}.fcad`;
  setViewerPending(slug, false, mySelectionToken);
  setDownloads(slug, null, mySelectionToken);
  byId("demo-views").href = `${folder}/preview.png`;
  byId("demo-command").textContent = `feruscad check ${slug}.fcad`;
  byId("demo-prompt-badge").textContent = part.promptLabel;
  byId("demo-prompt").textContent = part.prompt;
  byId("demo-filament").textContent = part.guide.filament;
  byId("demo-orientation").textContent = part.guide.orientation;
  const assembly = byId("demo-assembly");
  assembly.textContent = part.guide.assembly || "";
  assembly.parentElement.hidden = !part.guide.assembly;
  byId("demo-constraints").textContent = part.guide.constraints;
  fill(byId("demo-source"), slug, "model.fcad", colored, () => sourceToken, mySourceToken, mySelectionToken);
  fill(byId("demo-check"), slug, "check.txt", answered, () => checkToken, myCheckToken, mySelectionToken);
  document.dispatchEvent(new CustomEvent("feruscad:demo-change", { detail: { slug, part, token: mySelectionToken } }));
  const view = byId("demo-view");
  const expectedUrl = new URL(`${folder}/viewer.html`, location.href).href;
  if (first) {
    let currentUrl = "";
    try {
      const attr = view.getAttribute("src");
      currentUrl = attr ? new URL(attr, location.href).href : "";
    } catch {
      currentUrl = "";
    }
    if (currentUrl === expectedUrl) return;
    view.title = `Interactive 3D view: ${tab.textContent.trim()}`;
    view.src = expectedUrl;
    return;
  }
  view.title = `Interactive 3D view: ${tab.textContent.trim()}`;
  view.closest(".stage").querySelector(".shield")?.removeAttribute("hidden");
  openNewModel(view, expectedUrl);
}

// clean integration surface for interactive parameter sliders in stage 2
window.FERUSCAD_SHOWCASE = {
  parts: PARTS,
  getActiveSlug: () => shown,
  getSelectionToken: () => selectionToken,
  getParameters: (slug = shown) => (PARTS[slug]?.inputs || []).map((item) => ({ ...item })),
  getParamsSlot: () => byId("demo-params"),
  getCachedStaticText: (slug, file) => staticTextCache.get(`${slug}/${file}`),
  selectTab: (tabId) => {
    const tab = byId(tabId);
    if (!tab || tab.getAttribute("role") !== "tab") return false;
    select(tab);
    return true;
  },
  setDownloads: (slug, overrides = null, token = undefined) => setDownloads(slug, overrides, token),
  setDownloadsPending: (slug, pending, token = undefined) => setDownloadsPending(slug, pending, token),
  setViewerHtml: (slug, html = null, token = undefined) => setViewerHtml(slug, html, token),
  setViewerPending: (slug, pending, token = undefined) => setViewerPending(slug, pending, token),
  restoreDefaults: (slug, token = undefined) => restoreDefaults(slug, token),
  setExportCommand: (slug, text, token = undefined) => {
    if (!isCurrent(slug, token)) return false;
    byId("demo-export").textContent = text;
    return true;
  },
  setSourceText: (slug, source, token = undefined) => {
    if (!isCurrent(slug, token)) return false;
    sourceToken += 1;
    byId("demo-source").replaceChildren(colored(source));
    return true;
  },
  setCheckText: (slug, text, token = undefined) => {
    if (!isCurrent(slug, token)) return false;
    checkToken += 1;
    applyCheckText(text, { collapseDetails: true });
    return true;
  },
};

const pickerApi = window.FERUSCAD_VIEWER_PICKER;
const HISTORY_SELECTION_KEY = "feruscadSelection";
let lastSyncedSeq = 0;

function rememberSelection(slug) {
  try {
    const prev = history.state && typeof history.state === "object" ? history.state : {};
    history.replaceState({ ...prev, [HISTORY_SELECTION_KEY]: { slug, seq: lastSyncedSeq } }, "");
  } catch {
    // history state unavailable
  }
}

function readRememberedSelection() {
  try {
    const { slug, seq } = history.state?.[HISTORY_SELECTION_KEY] ?? {};
    return Object.hasOwn(PARTS, slug) && Number.isFinite(seq) ? { slug, seq } : null;
  } catch {
    return null;
  }
}

function isBackOrForward() {
  return performance.getEntriesByType?.("navigation")?.[0]?.type === "back_forward";
}

function isReturningFromStandaloneViewer() {
  try {
    if (document.referrer) {
      const ref = new URL(document.referrer);
      if (ref.origin === location.origin && /\/demos\/[^/]+\/viewer(?:\.html)?\/?$/.test(ref.pathname)) {
        return true;
      }
    }
  } catch {
    // ignore malformed referrer
  }
  return isBackOrForward();
}

function selectDemoPreservingScroll(slug) {
  if (!slug || slug === shown) return false;
  const tab = document.querySelector(`[data-demo="${slug}"]`);
  if (!tab) return false;
  const prevScrollY = window.scrollY;
  select(tab);
  if (Math.abs(window.scrollY - prevScrollY) > 2) {
    window.scrollTo({ top: prevScrollY, behavior: "instant" });
  }
  return true;
}

function applySyncedSelection(record = pickerApi?.readSyncedSelection?.()) {
  if (!record || !PARTS[record.slug]) return false;
  if (record.seq <= lastSyncedSeq) return false;
  lastSyncedSeq = record.seq;
  return selectDemoPreservingScroll(record.slug);
}

const initialSynced = pickerApi?.readSyncedSelection?.() || null;
const remembered = isBackOrForward() ? readRememberedSelection() : null;
const useInitialSynced = Boolean(
  isReturningFromStandaloneViewer() &&
  initialSynced &&
  PARTS[initialSynced.slug] &&
  initialSynced.seq > (remembered?.seq ?? 0) &&
  Date.now() - initialSynced.ts < 15 * 60 * 1000,
);
const returnSlug = useInitialSynced ? initialSynced.slug : remembered?.slug;
if (initialSynced) {
  lastSyncedSeq = initialSynced.seq;
}

if (returnSlug) {
  select(document.querySelector(`[data-demo="${returnSlug}"]`));
} else {
  show(document.querySelector("[data-demo][aria-selected=true]"));
}

document.addEventListener("feruscad:demo-change", () => {
  const latest = pickerApi?.readSyncedSelection?.();
  if (latest && latest.seq > lastSyncedSeq) {
    lastSyncedSeq = latest.seq;
  }
});

window.addEventListener("hashchange", () => {
  if (shown) rememberSelection(shown);
});

if (pickerApi) {
  window.addEventListener("storage", (event) => {
    if (event.key === pickerApi.STORAGE_KEY) applySyncedSelection();
  });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") applySyncedSelection();
  });
  window.addEventListener("pageshow", () => {
    applySyncedSelection();
  });
  window.addEventListener("focus", () => {
    applySyncedSelection();
  });
  try {
    if (typeof window.BroadcastChannel === "function") {
      const channel = new window.BroadcastChannel(pickerApi.CHANNEL_NAME);
      channel.addEventListener("message", (event) => {
        if (event.data?.type === "select") applySyncedSelection(event.data);
      });
    }
  } catch {
    // BroadcastChannel unavailable
  }
}

/* ---- inside of the page the model gets the room of the list of parts, and the top-left pill switches models in place */
const VIEWER_MODEL_GROUPS = [
  { label: "Featured models", selector: ".parts-tabs [data-demo]" },
  { label: "More examples", selector: ".more-pills [data-demo]" },
];

function viewerModelGroups() {
  return VIEWER_MODEL_GROUPS.map((group) => ({
    label: group.label,
    items: [...document.querySelectorAll(group.selector)].map((tab) => ({
      slug: tab.dataset.demo,
      title: tab.textContent.trim(),
    })),
  })).filter((group) => group.items.length > 0);
}

function enhanceViewerFrame(frame) {
  let doc;
  try {
    doc = frame.contentDocument;
  } catch {
    return;
  }
  if (!doc || !doc.body) return;

  if (doc.getElementById("legend")?.classList.contains("collapsed") === false) {
    doc.getElementById("btnLegend")?.click();
  }

  pickerApi?.mount(doc, {
    groups: viewerModelGroups(),
    currentSlug: shown,
    onSelect: (nextSlug) => {
      selectDemoPreservingScroll(nextSlug);
    },
  });
}

for (const frame of document.querySelectorAll(".stage iframe")) {
  frame.addEventListener("load", () => {
    if (frame.contentDocument !== leaving?.page) leaving = null;
    repairViewer(frame);
    enhanceViewerFrame(frame);
  });
  if (frame.contentDocument?.readyState === "complete") {
    repairViewer(frame);
    enhanceViewerFrame(frame);
  }
}

/* ---- a viewer must not catch somebody who only scrolls past */
const touch = matchMedia("(hover: none)").matches;
for (const frame of document.querySelectorAll(".stage iframe")) {
  if (touch) {
    const shield = document.createElement("button");
    shield.type = "button";
    shield.className = "shield";
    shield.append(span("label", "Tap to rotate"));
    // the first press also works the control under it, and a press on a control beside the shield opens it as well
    shield.addEventListener("click", (event) => {
      const box = frame.getBoundingClientRect();
      shield.hidden = true;
      if (frame.contentDocument) frame.contentWindow.fcadViewer?.tap?.(event.clientX - box.left, event.clientY - box.top);
    });
    const open = () => frame.contentDocument && frame.contentWindow.addEventListener("click", () => { shield.hidden = true; }, true);
    frame.addEventListener("load", open);
    if (frame.contentDocument?.readyState === "complete") open();
    frame.after(shield);
    // back in place once the viewer is out of sight
    new IntersectionObserver(([seen]) => { if (!seen.isIntersecting) shield.hidden = false; }).observe(frame);
    continue;
  }
  // with a mouse the wheel scrolls the page until somebody clicks into the viewer
  let inside = false;
  const guard = () => {
    // a page that is opened as a file may not look into its frames
    if (!frame.contentDocument) return;
    const view = frame.contentWindow;
    inside = false;
    view.addEventListener("pointerdown", () => { inside = true; }, true);
    view.addEventListener("wheel", (event) => {
      if (inside || event.ctrlKey) return;
      event.stopImmediatePropagation();
    }, { capture: true, passive: true });
  };
  frame.addEventListener("load", guard);
  if (frame.contentDocument?.readyState === "complete") guard();
  frame.addEventListener("mouseleave", () => { inside = false; });
}
