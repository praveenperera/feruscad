import { isLocked } from "./arrangement.js";
import { measure } from "./config.js";
import { DRAWER_GAP, GRID_GAP, GRID_PITCH, boxInDrawer, partTitle } from "./layout.js";

const TINTS = ["#e4572e", "#2f7fb8", "#3d9a5f", "#c08a00", "#8a63c7", "#c2477f", "#17918f", "#7a8b2e", "#a9684a", "#5b6fd6"];
export const tintOf = (index) => TINTS[index % TINTS.length];

const LABEL_FONT = "550 11.5px Archivo, system-ui, sans-serif";
const SIZE_FONT = '500 10.5px "IBM Plex Mono", ui-monospace, monospace';
const PAD = { left: 24, right: 6, top: 24, bottom: 20 };

const brush = document.createElement("canvas").getContext("2d");
function widthOf(text, font) {
  brush.font = font;
  return brush.measureText(text).width;
}

function svg(tag, attributes, ...children) {
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, typeof value === "number" ? value.toFixed(2) : value);
  node.append(...children);
  return node;
}

const sizeText = ({ width, depth }, unit) => `${measure(unit).number(width)} × ${measure(unit).number(depth)}`;

/** The most that fits upright or turned: name, size and own depth, then less and less down to the number from the list */
function labelFor(pocket, box, unit) {
  const name = { text: pocket.object?.name ?? "Spare", font: LABEL_FONT, class: pocket.object ? "" : "plan-soft" };
  const size = { text: sizeText(pocket, unit), font: SIZE_FONT, class: "plan-size" };
  const number = pocket.object && { text: String(pocket.object.index + 1), font: SIZE_FONT, class: "plan-key" };
  const down = pocket.down !== null && { text: `${measure(unit).number(pocket.down)} deep`, font: SIZE_FONT, class: "plan-size" };
  const choices = [...(down ? [[name, size, down], [name, down]] : []), [name, size], ...(pocket.object ? [[name], [number, size], [number]] : [[size], [name]])];
  for (const lines of choices) {
    const across = Math.max(...lines.map((line) => widthOf(line.text, line.font))) + 6;
    const tall = lines.length * 14;
    if (across <= box.w && tall <= box.h) return { lines, isUpright: false };
    if (across <= box.h && tall <= box.w) return { lines, isUpright: true };
  }
  return { lines: [], isUpright: false };
}

/** The larger part of a box beside or below a tag that covers its top left corner */
function clearOf(tag, box) {
  if (!tag || tag.x + tag.w <= box.x || tag.x >= box.x + box.w || tag.y + tag.h <= box.y || tag.y >= box.y + box.h) return box;
  const right = tag.x + tag.w;
  const below = tag.y + tag.h;
  const rooms = [
    { x: right, y: box.y, w: Math.max(0, box.x + box.w - right), h: box.h },
    { x: box.x, y: below, w: box.w, h: Math.max(0, box.y + box.h - below) },
  ];
  return rooms[0].w * rooms[0].h > rooms[1].w * rooms[1].h ? rooms[0] : rooms[1];
}

/** What is special about a compartment, such as `12 mm deep, finger scoop` */
function extrasOf({ down, hasScoop }, unit) {
  return [down !== null && `${measure(unit).length(down)} deep`, hasScoop && "finger scoop"].filter(Boolean).join(", ");
}

function titleOf(pocket, unit) {
  const extras = extrasOf(pocket, unit);
  return `${pocket.object?.name ?? "Spare"}: ${sizeText(pocket, unit)} ${unit} inside${extras ? `, ${extras}` : ""}`;
}

/** The step around a raised floor */
const STEP = 3;

function pocketNode(pocket, box, radius, tag, { unit, height, floor }) {
  const label = clearOf(tag, box);
  const { lines, isUpright } = labelFor(pocket, label, unit);
  const group = svg("g", { "data-object": pocket.object ? String(pocket.object.id) : "spare" }, svg("title", {}, titleOf(pocket, unit)));
  const rect = svg("rect", { x: box.x, y: box.y, width: box.w, height: box.h, rx: radius, class: pocket.object ? "plan-pocket" : "plan-spare" });
  if (pocket.object) rect.style.setProperty("--tint", tintOf(pocket.object.index));
  group.append(rect);
  const isRaised = pocket.down !== null && pocket.down + floor < height;
  if (isRaised && Math.min(box.w, box.h) > 4 * STEP) {
    group.append(svg("rect", {
      x: box.x + STEP, y: box.y + STEP, width: box.w - 2 * STEP, height: box.h - 2 * STEP, rx: Math.max(0, radius - STEP), class: "plan-step",
    }));
  }
  const middle = { x: label.x + label.w / 2, y: label.y + label.h / 2 };
  const text = svg("g", isUpright ? { transform: `rotate(-90 ${middle.x.toFixed(2)} ${middle.y.toFixed(2)})` } : {});
  lines.forEach((line, at) => {
    text.append(svg("text", { x: middle.x, y: middle.y + (at - (lines.length - 1) / 2) * 14, class: line.class }, line.text));
  });
  group.append(text);
  return group;
}

/** A half moon on the wall that a finger goes through, at least large enough to see */
function scoopNode({ along, cut }, box) {
  const own = box(cut);
  const least = 3;
  const [rx, ry] = along === "x" ? [Math.max(least, own.w / 2), own.h / 2] : [own.w / 2, Math.max(least, own.h / 2)];
  return svg("ellipse", { cx: own.x + own.w / 2, cy: own.y + own.h / 2, rx, ry, class: "plan-scoop" }, svg("title", {}, "Finger scoop"));
}

function rules(area, drawer, unit) {
  const { length } = measure(unit);
  const y = area.y - 9;
  const x = area.x - 9;
  const middle = { x: area.x + area.w / 2, y: area.y + area.h / 2 };
  const across = length(drawer.width);
  const deep = length(drawer.depth);
  const half = { across: widthOf(across, SIZE_FONT) / 2 + 6, deep: widthOf(deep, SIZE_FONT) / 2 + 6 };
  return svg("g", { "aria-hidden": "true" },
    svg("path", {
      class: "plan-rule",
      d: `M${area.x} ${y - 4}v8M${area.x} ${y}H${middle.x - half.across}M${middle.x + half.across} ${y}H${area.x + area.w}m0 -4v8`
        + `M${x - 4} ${area.y}h8M${x} ${area.y}V${middle.y - half.deep}M${x} ${middle.y + half.deep}V${area.y + area.h}m-4 0h8`,
    }),
    svg("text", { x: middle.x, y, class: "plan-size" }, across),
    svg("text", { x, y: middle.y, class: "plan-size", transform: `rotate(-90 ${x.toFixed(2)} ${middle.y.toFixed(2)})` }, deep),
    svg("text", { x: middle.x, y: area.y + area.h + 11, class: "plan-soft" }, "Front"));
}

/* ---- what somebody can take hold of, above the drawing */

const LOCK = "M-3.5 -.5h7v5h-7zM-2 -.5v-1.7a2 2 0 0 1 4 0v1.7";
/** How far a finger or a pointer can miss a side and still pull it */
const GRIP = { fine: { inside: 5, outside: 8, along: 28 }, coarse: { inside: 8, outside: 36, along: 44 } };
const KNOB = { long: 18, short: 6 };
const gripSize = () => (matchMedia("(pointer: coarse)").matches ? GRIP.coarse : GRIP.fine);

function sidesOf(own) {
  const [middle, center] = [own.x + own.w / 2, own.y + own.h / 2];
  return [
    { side: "left", x: own.x, y: center, way: -1 }, { side: "right", x: own.x + own.w, y: center, way: 1 },
    { side: "back", x: middle, y: own.y, way: -1 }, { side: "front", x: middle, y: own.y + own.h, way: 1 },
  ];
}

function sideHandles(own) {
  const grip = gripSize();
  return sidesOf(own).map(({ side, x, y, way }) => {
    const isAcross = side === "left" || side === "right";
    const inside = Math.min(grip.inside, (isAcross ? own.w : own.h) / 4);
    const reach = inside + grip.outside;
    const start = way > 0 ? -inside : -grip.outside;
    const [w, h] = isAcross ? [KNOB.short, KNOB.long] : [KNOB.long, KNOB.short];
    return svg("g", { class: "plan-side", "data-side": side },
      svg("rect", isAcross
        ? { x: x + start, y: y - grip.along / 2, width: reach, height: grip.along, class: "plan-hit" }
        : { x: x - grip.along / 2, y: y + start, width: grip.along, height: reach, class: "plan-hit" }),
      svg("rect", { x: x - w / 2, y: y - h / 2, width: w, height: h, rx: 3, class: "plan-knob" }));
  });
}

/** The part of a box inside of the drawer. One that is all outside gets a strip at the edge, so somebody can still take it */
function clamped(own, area) {
  const least = 16;
  const along = (start, length, from, room) => {
    const first = Math.min(Math.max(start, from), from + room - least);
    return [first, Math.max(least, Math.min(start + length, from + room) - first)];
  };
  const [x, w] = along(own.x, own.w, area.x, area.w);
  const [y, h] = along(own.y, own.h, area.y, area.h);
  return { x, y, w, h };
}

/** The name of an object in the middle of a box, or its number from the list */
function nameIn(own, object, aside = 6) {
  const text = own.h >= 14 && widthOf(object.name, LABEL_FONT) <= own.w - aside ? object.name : String(object.index + 1);
  return svg("text", { x: own.x + own.w / 2, y: own.y + own.h / 2 }, text);
}

function spotNode(spot, at, own, { isSelected, title, name }) {
  const node = svg("g", {
    class: `plan-spot${isLocked(spot) ? " is-locked" : ""}${spot.hasRoom ? "" : " is-stuck"}`,
    "data-spot": String(at),
    "data-of": String(spot.object.id),
    "data-place": `${spot.x},${spot.y}`,
    "data-shape": `${spot.w},${spot.d},${Number(spot.isTurned)},${spot.count}`,
    role: "button",
    tabindex: "0",
    "aria-label": name,
    "aria-pressed": String(isSelected),
  }, svg("title", {}, title), svg("rect", { x: own.x, y: own.y, width: own.w, height: own.h, rx: 3 }));
  if (!spot.hasRoom) node.append(nameIn(own, spot.object, 28));
  if (isLocked(spot) && Math.min(own.w, own.h) >= 18) {
    node.append(svg("g", { class: "plan-lock", transform: `translate(${(own.x + own.w - 9).toFixed(2)} ${(own.y + 9).toFixed(2)})` },
      svg("circle", { r: 7.5 }), svg("path", { d: LOCK })));
  }
  return node;
}

/** The line between two trays, with a grip close to the end that is farther from the `busy` points if they are near */
function cutNode({ axis, at }, { area, place, range, unit, busy }) {
  const { length, number } = measure(unit);
  const isUpright = axis === "x";
  const grip = gripSize();
  const across = grip === GRIP.coarse ? 44 : 14;
  const ends = isUpright ? [area.y + area.h - 18, area.y + 26] : [area.x + area.w - 18, area.x + 26];
  const clearance = (end) => Math.min(Infinity, ...busy.map(({ x, y }) =>
    (isUpright ? Math.max(Math.abs(x - place), Math.abs(y - end)) : Math.max(Math.abs(y - place), Math.abs(x - end)))));
  const along = clearance(ends[0]) >= grip.along || clearance(ends[0]) >= clearance(ends[1]) ? ends[0] : ends[1];
  const [knobX, knobY] = isUpright ? [place, along] : [along, place];
  const [w, h] = isUpright ? [7, 24] : [24, 7];
  const line = grip === GRIP.coarse ? { from: along - (along === ends[0] ? 26 : 18), long: 44 } : { from: isUpright ? area.y : area.x, long: isUpright ? area.h : area.w };
  return svg("g", {
    class: `plan-cut is-${axis}`, "data-cut": `${axis}${at}`, role: "slider", tabindex: "0",
    "aria-label": isUpright ? `Split after tray column ${at + 1}` : `Split after tray row ${at + 1}`,
    "aria-orientation": isUpright ? "horizontal" : "vertical",
    "aria-valuemin": number(range.min), "aria-valuemax": number(range.max), "aria-valuenow": number(range.now), "aria-valuetext": length(range.now),
  }, svg("title", {}, "Drag to move the split"),
  svg("rect", isUpright
    ? { x: place - across / 2, y: line.from, width: across, height: line.long, class: "plan-hit" }
    : { x: line.from, y: place - across / 2, width: line.long, height: across, class: "plan-hit" }),
  svg("rect", { x: knobX - w / 2, y: knobY - h / 2, width: w, height: h, rx: 3.5, class: "plan-knob" }));
}

/** What a drag would do: the compartment in hand, where it goes, and the others that move */
export function drawDrag({ live, box }, { held = null, goal = null, others = [], edge = null, words = "", isRefused = false }) {
  const tag = (own, text) => {
    const w = widthOf(text, LABEL_FONT) + 12;
    return svg("g", { class: "plan-tag" },
      svg("rect", { x: own.x + own.w / 2 - w / 2, y: own.y + own.h / 2 - 9, width: w, height: 18, rx: 3 }),
      svg("text", { x: own.x + own.w / 2, y: own.y + own.h / 2 }, text));
  };
  const rect = (own, attributes) => svg("rect", { x: own.x, y: own.y, width: own.w, height: own.h, rx: 3, ...attributes });
  const nodes = [
    ...(goal ? [rect(box(goal), { class: "plan-goal" })] : []),
    ...others.flatMap((own) => {
      const node = rect(box(own), { class: "plan-other" });
      node.style.setProperty("--tint", tintOf(own.object.index));
      return [node, nameIn(box(own), own.object)];
    }),
    ...(held ? [rect(held, { class: `plan-held${isRefused ? " is-refused" : ""}` })] : []),
    ...(edge ? [svg("line", { ...edge, class: "plan-edge" })] : []),
  ];
  if (words) nodes.push(tag(held ?? box(goal), words));
  live.replaceChildren(...nodes);
}

/** What had the focus in the drawing before, so the keys still work on it after. If it is gone, the next best has it */
function focusIn(host) {
  const own = document.activeElement?.closest("[data-spot], [data-cut]");
  if (!own || !host.contains(own)) return () => {};
  const { cut, spot, of, place, shape } = own.dataset;
  const isSelected = own.getAttribute("aria-pressed") === "true";
  if (cut) return () => (host.querySelector(`[data-cut="${cut}"]`) ?? host.querySelector(".plan-spot"))?.focus({ preventScroll: true });
  const others = new Set([...host.querySelectorAll(`.plan-spot[data-of="${of}"]`)]
    .filter((node) => node !== own)
    .map((node) => `${node.dataset.place}|${node.dataset.shape}`));
  const [ox, oy] = (place ?? "0,0").split(",").map(Number);
  return () => {
    if (isSelected) {
      const picked = host.querySelector(".plan-spot[aria-pressed=true]");
      if (picked) {
        picked.focus({ preventScroll: true });
        return;
      }
    }
    const same = [...host.querySelectorAll(`.plan-spot[data-of="${of}"]`)];
    const score = (node) => {
      const isExact = node.dataset.place === place && node.dataset.shape === shape;
      const isOther = others.has(`${node.dataset.place}|${node.dataset.shape}`);
      const isSameShape = node.dataset.shape === shape;
      const isSamePlace = node.dataset.place === place;
      const [nx, ny] = (node.dataset.place ?? "0,0").split(",").map(Number);
      return [
        Number(!isExact),
        Number(isOther),
        Number(!isSameShape),
        Number(!isSamePlace),
        Math.hypot(nx - ox, ny - oy),
        Number(node.dataset.spot !== spot),
      ];
    };
    const byScore = (a, b) => {
      const [sa, sb] = [score(a), score(b)];
      for (let i = 0; i < sa.length; i += 1) if (sa[i] !== sb[i]) return sa[i] - sb[i];
      return 0;
    };
    (same.sort(byScore)[0] ?? host.querySelector(".plan-spot"))?.focus({ preventScroll: true });
  };
}

/**
 * Draws the drawer from above with its front at the bottom, no larger than the room that it gets.
 * `spots` and `cuts` are what somebody can move. Gives the drawing as something to measure a pointer with
 */
export function drawPlan(host, plan, room, { spots = [], selected = null, cuts = [] } = {}) {
  const { drawer, parts, skipped, grid, unit } = plan;
  const scale = Math.min(
    (room.width - PAD.left - PAD.right) / drawer.width,
    (room.height - PAD.top - PAD.bottom) / drawer.depth,
  );
  const area = { w: drawer.width * scale, h: drawer.depth * scale, y: PAD.top };
  area.x = PAD.left + Math.max(0, (room.width - PAD.left - PAD.right - area.w) / 2);
  const height = area.h + PAD.top + PAD.bottom;
  const box = (own) => ({
    x: area.x + own.left * scale,
    y: area.y + (drawer.depth - own.front - own.depth) * scale,
    w: own.width * scale,
    h: own.depth * scale,
  });
  const count = parts.reduce((sum, part) => sum + part.pockets.filter((pocket) => pocket.object).length, 0);
  const root = svg("svg", {
    viewBox: `0 0 ${room.width.toFixed(2)} ${height.toFixed(2)}`,
    height,
    role: "group",
    "aria-label": `Plan of the ${measure(unit).size(drawer.width, drawer.depth)} drawer from above, with ${count} fitted compartments`,
  });
  const base = svg("g", { "aria-hidden": "true" });
  root.append(base);
  base.append(svg("rect", { x: area.x, y: area.y, width: area.w, height: area.h, rx: 3, class: "plan-drawer" }));

  if (grid) {
    for (let col = 0; col < grid.across; col += 1) {
      for (let row = 0; row < grid.back; row += 1) {
        const cell = box({ left: grid.left + col * GRID_PITCH, front: grid.front + row * GRID_PITCH, width: GRID_PITCH - GRID_GAP, depth: GRID_PITCH - GRID_GAP });
        base.append(svg("rect", { x: cell.x, y: cell.y, width: cell.w, height: cell.h, rx: 2, class: "plan-cell" }));
      }
    }
  }

  const corner = plan.corner * scale;
  const all = [...parts, ...skipped];
  const hasTags = !grid && all.length > 1;
  const tagOf = (part) => {
    const own = box(part);
    const title = partTitle(part.name);
    const text = widthOf(title, LABEL_FONT) + 8 <= own.w ? title : part.name.split("-")[1];
    return { text, x: own.x, y: own.y, w: widthOf(text, LABEL_FONT) + 8, h: 15 };
  };
  for (const part of parts) {
    const own = box(part);
    const group = svg("g", { "data-part": part.name },
      svg("rect", { x: own.x, y: own.y, width: own.w, height: own.h, rx: (plan.corner + plan.wall) * scale, class: "plan-tray" }));
    for (const pocket of part.pockets) group.append(pocketNode(pocket, box(pocket), corner, hasTags && tagOf(part), plan));
    for (const scoop of part.scoops) group.append(scoopNode(scoop, box));
    base.append(group);
  }
  for (const tray of skipped) {
    const own = box(tray);
    const words = ["Empty tray, not printed", "Empty"].find((text) => widthOf(text, LABEL_FONT) + 8 <= own.w) ?? "";
    base.append(svg("g", { "data-skipped": "" },
      svg("rect", { x: own.x + 1, y: own.y + 1, width: own.w - 2, height: own.h - 2, rx: (plan.corner + plan.wall) * scale, class: "plan-skipped" }),
      svg("text", { x: own.x + own.w / 2, y: own.y + own.h / 2, class: "plan-soft" }, words)));
  }

  if (hasTags) {
    const splits = (from, side, end) =>
      [...new Set(all.map((part) => part[from] + part[side]))].filter((at) => at < end - 2 * DRAWER_GAP);
    for (const at of splits("left", "width", drawer.width)) {
      const x = area.x + (at + DRAWER_GAP / 2) * scale;
      base.append(svg("line", { x1: x, x2: x, y1: area.y, y2: area.y + area.h, class: "plan-split" }));
    }
    for (const at of splits("front", "depth", drawer.depth)) {
      const y = area.y + area.h - (at + DRAWER_GAP / 2) * scale;
      base.append(svg("line", { x1: area.x, x2: area.x + area.w, y1: y, y2: y, class: "plan-split" }));
    }
    for (const part of parts) {
      const tag = tagOf(part);
      base.append(svg("g", { class: "plan-tag" },
        svg("rect", { x: tag.x, y: tag.y, width: tag.w, height: tag.h, rx: 3 }),
        svg("text", { x: tag.x + tag.w / 2, y: tag.y + 8 }, tag.text)));
    }
  }
  base.append(rules(area, drawer, unit));

  const boxOf = (spot) => box(boxInDrawer(plan, spot));
  const isHeld = (pocket, { left, front, width, depth }) => pocket.left >= left && pocket.front >= front
    && pocket.left + pocket.width <= left + width && pocket.front + pocket.depth <= front + depth;
  const pockets = parts.flatMap((part) => part.pockets);
  spots.forEach((spot, at) => {
    const own = boxInDrawer(plan, spot);
    const pocket = pockets.find((each) => each.object === spot.object && isHeld(each, own));
    const size = `${sizeText(pocket ?? own, unit)} ${unit}`;
    const name = [spot.object.name, spot.count > 1 ? `${spot.count} slots of ${size}` : size, isLocked(spot) && "locked", !spot.hasRoom && "does not fit"];
    root.append(spotNode(spot, at, spot.hasRoom ? boxOf(spot) : clamped(boxOf(spot), area), {
      isSelected: spot === selected, name: name.filter(Boolean).join(", "), title: pocket ? titleOf(pocket, unit) : `${spot.object.name}: no room here`,
    }));
  });
  const busy = selected?.hasRoom ? sidesOf(boxOf(selected)) : [];
  for (const cut of cuts) {
    const place = cut.axis === "x" ? area.x + (cut.edge + DRAWER_GAP / 2) * scale : area.y + area.h - (cut.edge + DRAWER_GAP / 2) * scale;
    root.append(cutNode(cut, { area, place, range: cut.range, unit, busy }));
  }
  const live = svg("g", { class: "plan-live", "aria-hidden": "true" });
  root.append(live);
  if (selected?.hasRoom) root.append(...sideHandles(boxOf(selected)));
  const focusAgain = focusIn(host);
  host.replaceChildren(root);
  focusAgain();

  const cell = grid ? { left: grid.left, front: grid.front, size: GRID_PITCH } : { left: 0, front: 0, size: 1 };
  return {
    live,
    box: boxOf,
    area,
    /** Pixels on screen for one step of a spot */
    pixels: scale * cell.size,
    /** A pointer in the drawing, and the same point in the units of a spot */
    point({ clientX, clientY }) {
      const shown = root.getBoundingClientRect();
      const zoom = room.width / shown.width;
      const at = { x: (clientX - shown.left) * zoom, y: (clientY - shown.top) * zoom };
      return {
        at,
        x: ((at.x - area.x) / scale - cell.left) / cell.size,
        y: ((area.y + area.h - at.y) / scale - cell.front) / cell.size,
      };
    },
  };
}

/** One entry for each inside size, in the order of the list of objects */
function legendEntries(plan) {
  const entries = new Map();
  for (const { object, width, depth, down, hasScoop } of plan.parts.flatMap((part) => part.pockets)) {
    if (!object) continue;
    const sides = [Math.max(width, depth), Math.min(width, depth)];
    const key = `${object.id}/${sides}/${hasScoop}`;
    const entry = entries.get(key) ?? { object, width: sides[0], depth: sides[1], down, hasScoop, count: 0 };
    entry.count += 1;
    entries.set(key, entry);
  }
  return [...entries.values()].sort((a, b) => a.object.index - b.object.index);
}

/** Lists the compartments, and the objects that got none */
export function drawLegend(host, plan, objects) {
  const placed = legendEntries(plan);
  const missing = objects.filter((object) => !placed.some((entry) => entry.object.id === object.id)).map((object) => ({ object, count: 0 }));
  const entries = [...placed, ...missing].sort((a, b) => a.object.index - b.object.index);
  host.replaceChildren(...entries.map((entry) => {
    const item = document.createElement("li");
    const number = document.createElement("b");
    number.textContent = String(entry.object.index + 1);
    number.style.setProperty("--tint", tintOf(entry.object.index));
    const size = document.createElement("code");
    size.textContent = entry.count > 0 ? sizeText(entry, plan.unit) : "Not placed";
    const name = document.createElement("span");
    name.textContent = entry.object.name;
    name.title = entry.object.name;
    const count = document.createElement("i");
    count.textContent = entry.count > 1 ? `×${entry.count}` : "";
    if (entry.count === 0) item.className = "is-missing";
    item.append(number, name, count, size);
    const extras = entry.count > 0 ? extrasOf(entry, plan.unit) : "";
    if (extras) {
      const words = document.createElement("small");
      words.textContent = extras;
      item.append(words);
    }
    return item;
  }));
}

/** What stays free around the trays */
export function marginText({ drawer, height, grid, parts, unit }) {
  const { length } = measure(unit);
  const above = drawer.height - height;
  const tail = above > 0 ? `, ${length(above)} above` : "";
  if (!grid) return `Free in the drawer: ${length(DRAWER_GAP)} on each side${tail}.`;
  const right = drawer.width - (grid.across * GRID_PITCH - GRID_GAP) - grid.left;
  const isFull = parts.reduce((sum, { cells }) => sum + cells.across * cells.back, 0) === grid.across * grid.back;
  const back = drawer.depth - (grid.back * GRID_PITCH - GRID_GAP) - grid.front;
  return `${grid.across} × ${grid.back} grid units. Free in the drawer: ${length(Math.min(grid.left, right))} left and right, `
    + `${length(Math.min(grid.front, back))} front and back${tail}.${isFull ? "" : " Empty squares stay open."}`;
}
