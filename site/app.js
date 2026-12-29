"use strict";

const PARTS = {
  "wall-bracket": {
    about: "Countersunk M4 holes stay 10 mm from the edges as you change the bracket width.",
    parameter: "width=60mm",
    promptLabel: "Sample prompt",
    prompt: "Make a gusseted L-shaped wall bracket with parametric width (40–100 mm), reach (45–80 mm), and height (55–100 mm). Use 5 mm plates, a 6 mm center gusset with a 4 mm inside fillet, and pairs of countersunk M4 screw holes kept 10 mm from the side edges. Orient it flat on the backplate for support-free printing.",
    guide: {
      status: "Unprinted · Verified in CAD",
      filament: "PETG or ASA with extra walls/perimeters for sustained wall loads (less creep under constant weight than PLA); PLA works for light indoor shelving.",
      orientation: "bracket: backplate flat on the build bed (turned -90° around X) so the gusset prints support-free. This puts layer lines perpendicular to the arm root, which is the weak direction under vertical arm loads; print on its side with supports if high arm load is needed.",
      constraints: "With the backplate flat on the bed, vertical arm loads pull across layer lines at the arm root — use PETG or ASA with 4+ perimeters, or reorient on its side with supports for heavier loads. Avoid PLA near heat sources and check horizontal hole fit on your printer before final install.",
      testing: "Not physically printed or load-tested yet. Verified in CAD with default printer tolerances; no printed photos yet.",
    },
    inputs: [
      { name: "width", doc: "Bracket width along the wall", kind: "length", defaultValue: 44, min: 40, max: 100, unit: "mm" },
      { name: "reach", doc: "Arm depth from the wall", kind: "length", defaultValue: 55, min: 45, max: 80, unit: "mm" },
      { name: "height", doc: "Backplate height along the wall", kind: "length", defaultValue: 65, min: 55, max: 100, unit: "mm" },
    ],
  },
  "sensor-enclosure": {
    about: "Drag Explode to lift the lid and inspect the snap hooks in the side windows, then click Reassemble to return. Seated lid clearance is 0.3 mm.",
    parameter: "board_x=65mm",
    promptLabel: "Sample prompt",
    prompt: "Design a two-part snap-fit enclosure for a small PCB (36–100 mm wide, 26–70 mm deep, 18–40 mm interior height) with 2 mm walls, four M2.5 self-tapping mounting posts, a front USB-C cutout, and a flush snap lid with 0.3 mm seated clearance and cantilevered hooks that latch into side windows.",
    guide: {
      status: "Unprinted · Verified in CAD",
      filament: "PETG is a candidate because the cantilevered lid hooks must flex inward during insertion, removal, and repeated use. PLA is stiffer and more prone to cracking or permanent set over repeated cycles.",
      orientation: "base: bottom flat on the bed (USB-C top edge prints as a short bridge). lid: flipped upside-down (turned 180° around X) with the outer top face on the bed so both snap arms print upward without supports.",
      constraints: "CAD checks verify the 0.3 mm seated lid clearance, while snap-hook deflection during insertion, removal, and repeated cycles is not modeled in CAD and still needs physical testing. Run a small fit test before a full print.",
      testing: "Neither PLA nor PETG has been physically verified yet. Seated clearances and printability are verified in CAD; no printed photos yet.",
    },
    inputs: [
      { name: "board_x", doc: "Board width (X)", kind: "length", defaultValue: 50, min: 36, max: 100, unit: "mm" },
      { name: "board_y", doc: "Board depth (Y)", kind: "length", defaultValue: 30, min: 26, max: 70, unit: "mm" },
      { name: "room", doc: "Interior height from floor to lid", kind: "length", defaultValue: 20, min: 18, max: 40, unit: "mm" },
    ],
  },
  "barrel-hinge": {
    about: "Prints in place without supports as one interlocked part with 0.35 mm internal cone clearance. Turn on Cross-section (X) to inspect the internal hinge cones.",
    parameter: "reach=40mm",
    promptLabel: "Sample prompt",
    prompt: "Build a support-free print-in-place barrel hinge with parametric leaf reach (28–60 mm), five 9.2 mm knuckles capturing internal cones with at least 0.35 mm body gap and first-layer clearance, and countersunk M4 mounting holes on both leaves.",
    guide: {
      status: "Unprinted · Verified in CAD",
      filament: "PLA for crisp internal clearances and easy break-free movement; PETG works for outdoor use or toughness, though stringing can tighten the 0.35 mm internal cone clearance.",
      orientation: "hinge: prints flat on the bed as one interlocked print-in-place object (open at 0°, Z = 0) with 45° under-barrel chamfers facing down for support-free printing.",
      constraints: "First-layer elephant's foot can fuse the 0.5 mm knuckle gap on the bed (CAD checks first-layer clearance at 0.2 mm after default spread); enable elephant's-foot compensation in your slicer and tune retraction so the internal cones break free cleanly.",
      testing: "Not physically printed or break-free tested yet. Two-body separation (0.35 mm gap) and first-layer bed clearance are verified in CAD; no printed photos yet.",
    },
    inputs: [
      { name: "reach", doc: "Distance from the hinge axis to each leaf edge", kind: "length", defaultValue: 32, min: 28, max: 60, unit: "mm" },
    ],
  },
  "spur-gears": {
    about: "Pin spacing updates from the tooth count. Press Play to run the 2:1 gear mesh or assembly order, or drag Explode and click Reassemble to return.",
    parameter: "teeth=54",
    promptLabel: "Sample prompt",
    prompt: "Create a meshing 18-tooth involute pinion and parametric wheel (24–60 teeth, module 2 mm, 0.2 mm backlash, 5–15 mm thickness, 8 mm bore) mounted on a two-pin base frame with chamfered pins, lightening cutouts in the wheel, and verified 360° counter-rotating gear mesh and drop-in assembly order.",
    guide: {
      status: "Unprinted · Verified in CAD",
      filament: "PLA for crisp tooth profiles and low friction on lightly loaded demos; PETG or wear-resistant engineering blends for higher heat tolerance and working drives.",
      orientation: "frame, pinion, and wheel: all three print flat on the bed on one plate with zero overhangs, giving uniform tooth perimeters and vertical pin bores.",
      constraints: "Vertical pins carry shear across layer lines under side loads; use 4+ walls and moderate outer-wall speeds for accurate involute teeth. Bore fit uses default loose clearance — run a quick pin-and-bore test if your printer runs tight.",
      testing: "Not physically printed or run-in tested yet. Full 360° tooth clearance (0.19 mm min) and two-step assembly order are verified in CAD; no printed photos yet.",
    },
    inputs: [
      { name: "teeth", doc: "Teeth on the larger gear", kind: "int", defaultValue: 36, min: 24, max: 60, unit: "" },
      { name: "thickness", doc: "Gear thickness", kind: "length", defaultValue: 8, min: 5, max: 15, unit: "mm" },
    ],
  },
};

/* ---- tabs, with the arrow keys as well */
function select(tab) {
  for (const other of tab.closest("[role=tablist]").querySelectorAll("[role=tab]")) {
    const on = other === tab;
    other.setAttribute("aria-selected", String(on));
    other.tabIndex = on ? 0 : -1;
    if (!other.dataset.demo) document.getElementById(other.getAttribute("aria-controls")).hidden = !on;
  }
  if (tab.dataset.demo) show(tab);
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
    const word = /^(holds|warns|ok)\b/.exec(line)?.[0] ?? "";
    out.append(span(word, word), line.slice(word.length) + "\n");
  }
  return out;
}

/* ---- the parts */
const byId = (id) => document.getElementById(id);
let shown = "";
let selectionToken = 0;
let sourceToken = 0;
let checkToken = 0;
const activeBlobUrls = { threemf: null, fcad: null };

function isCurrent(slug, token) {
  return Boolean(slug) && slug === shown && token === selectionToken;
}

function swapBlobUrl(slot, nextUrl) {
  const prev = activeBlobUrls[slot];
  if (prev && prev !== nextUrl) URL.revokeObjectURL(prev);
  activeBlobUrls[slot] = nextUrl || null;
}

function setDownloads(slug, overrides = null, token = undefined) {
  if (!isCurrent(slug, token)) return false;
  const folder = `demos/${slug}`;
  const link3mf = byId("demo-3mf");
  const linkFcad = byId("demo-get");
  if (overrides != null) {
    if (!overrides.threemfUrl || !overrides.fcadUrl) {
      throw new TypeError("setDownloads requires both threemfUrl and fcadUrl");
    }
    swapBlobUrl("threemf", overrides.threemfUrl);
    swapBlobUrl("fcad", overrides.fcadUrl);
    link3mf.href = overrides.threemfUrl;
    linkFcad.href = overrides.fcadUrl;
  } else {
    swapBlobUrl("threemf", null);
    swapBlobUrl("fcad", null);
    link3mf.href = `${folder}/${slug}.3mf`;
    linkFcad.href = `${folder}/model.fcad`;
  }
  link3mf.download = `${slug}.3mf`;
  linkFcad.download = `${slug}.fcad`;
  return true;
}

async function fill(node, slug, file, paint, getToken, expectedToken) {
  try {
    node.textContent = "Loading…";
    const answer = await fetch(`demos/${slug}/${file}`);
    if (!answer.ok) throw new Error(String(answer.status));
    const text = await answer.text();
    if (shown === slug && getToken() === expectedToken) node.replaceChildren(paint(text));
  } catch {
    if (shown !== slug || getToken() !== expectedToken) return;
    const link = document.createElement("a");
    link.href = `demos/${slug}/${file}`;
    link.textContent = file;
    node.replaceChildren("Could not load ", link, ". Open it directly.");
  }
  if (shown === slug && getToken() === expectedToken) node.parentElement.scrollTo(0, 0);
}

function show(tab) {
  const slug = tab.dataset.demo;
  if (slug === shown) return;
  const first = shown === "";
  shown = slug;
  const mySelectionToken = ++selectionToken;
  const mySourceToken = ++sourceToken;
  const myCheckToken = ++checkToken;
  const folder = `demos/${slug}`;
  byId("demo").setAttribute("aria-labelledby", tab.id);
  const part = PARTS[slug];
  byId("demo-about").textContent = part.about;
  byId("demo-export").textContent = `feruscad export ${slug}.fcad ${part.parameter}`;
  byId("demo-open").href = `${folder}/viewer.html`;
  setDownloads(slug, null, mySelectionToken);
  byId("demo-views").href = `${folder}/preview.png`;
  byId("demo-command").textContent = `feruscad check ${slug}.fcad`;
  byId("demo-prompt-badge").textContent = part.promptLabel;
  byId("demo-prompt").textContent = part.prompt;
  byId("demo-test-badge").textContent = part.guide.status;
  byId("demo-filament").textContent = part.guide.filament;
  byId("demo-orientation").textContent = part.guide.orientation;
  byId("demo-constraints").textContent = part.guide.constraints;
  byId("demo-testing").textContent = part.guide.testing;
  fill(byId("demo-source"), slug, "model.fcad", colored, () => sourceToken, mySourceToken);
  fill(byId("demo-check"), slug, "check.txt", answered, () => checkToken, myCheckToken);
  document.dispatchEvent(new CustomEvent("feruscad:demo-change", { detail: { slug, part, token: mySelectionToken } }));
  if (first) return;
  const view = byId("demo-view");
  view.title = `Interactive 3D view: ${tab.textContent.trim()}`;
  view.closest(".stage").querySelector(".shield")?.removeAttribute("hidden");
  // keep tab changes out of the browser history
  try {
    view.contentWindow.location.replace(new URL(`${folder}/viewer.html`, location.href));
  } catch {
    view.src = `${folder}/viewer.html`;
  }
}

// clean integration surface for interactive parameter sliders in stage 2
window.FERUSCAD_SHOWCASE = {
  parts: PARTS,
  getActiveSlug: () => shown,
  getSelectionToken: () => selectionToken,
  getParameters: (slug = shown) => (PARTS[slug]?.inputs || []).map((item) => ({ ...item })),
  getParamsSlot: () => byId("demo-params"),
  setDownloads: (slug, overrides = null, token = undefined) => setDownloads(slug, overrides, token),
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
    byId("demo-check").replaceChildren(answered(text));
    return true;
  },
};

show(document.querySelector("[data-demo][aria-selected=true]"));

/* ---- inside of the page the model gets the room of the list of parts, which its button brings back */
for (const frame of document.querySelectorAll(".stage iframe")) {
  const tidy = () => {
    const view = frame.contentDocument;
    if (view?.getElementById("legend")?.classList.contains("collapsed") === false) view.getElementById("btnLegend")?.click();
  };
  frame.addEventListener("load", tidy);
  if (frame.contentDocument?.readyState === "complete") tidy();
}

/* ---- a viewer must not catch somebody who only scrolls past */
const touch = matchMedia("(hover: none)").matches;
for (const frame of document.querySelectorAll(".stage iframe")) {
  if (touch) {
    const shield = document.createElement("button");
    shield.type = "button";
    shield.className = "shield";
    shield.append(span("label", "Tap to rotate"));
    shield.addEventListener("click", () => { shield.hidden = true; });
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
