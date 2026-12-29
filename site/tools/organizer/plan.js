import { mm } from "./config.js";
import { DRAWER_GAP, GRID_GAP, GRID_PITCH, partTitle } from "./layout.js";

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

export const sizeText = ({ width, depth }) => `${mm(width)} × ${mm(depth)}`;

/** The most that fits upright or turned: name and size, the name, the size, or the number from the list */
function labelFor(pocket, box) {
  const name = { text: pocket.object?.name ?? "Spare", font: LABEL_FONT, class: pocket.object ? "" : "plan-soft" };
  const size = { text: sizeText(pocket), font: SIZE_FONT, class: "plan-size" };
  const number = pocket.object && { text: String(pocket.object.index + 1), font: SIZE_FONT, class: "plan-key" };
  const choices = [[name, size], ...(pocket.object ? [[name], [number, size], [number]] : [[size], [name]])];
  for (const lines of choices) {
    const across = Math.max(...lines.map((line) => widthOf(line.text, line.font))) + 6;
    const down = lines.length * 14;
    if (across <= box.w && down <= box.h) return { lines, isUpright: false };
    if (across <= box.h && down <= box.w) return { lines, isUpright: true };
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

function pocketNode(pocket, box, radius, tag) {
  const label = clearOf(tag, box);
  const { lines, isUpright } = labelFor(pocket, label);
  const title = `${pocket.object?.name ?? "Spare"}: ${sizeText(pocket)} mm inside`;
  const group = svg("g", { "data-object": pocket.object ? String(pocket.object.id) : "spare" }, svg("title", {}, title));
  const rect = svg("rect", { x: box.x, y: box.y, width: box.w, height: box.h, rx: radius, class: pocket.object ? "plan-pocket" : "plan-spare" });
  if (pocket.object) rect.style.setProperty("--tint", tintOf(pocket.object.index));
  group.append(rect);
  const middle = { x: label.x + label.w / 2, y: label.y + label.h / 2 };
  const text = svg("g", isUpright ? { transform: `rotate(-90 ${middle.x.toFixed(2)} ${middle.y.toFixed(2)})` } : {});
  lines.forEach((line, at) => {
    text.append(svg("text", { x: middle.x, y: middle.y + (at - (lines.length - 1) / 2) * 14, class: line.class }, line.text));
  });
  group.append(text);
  return group;
}

function rules(area, drawer) {
  const y = area.y - 9;
  const x = area.x - 9;
  const middle = { x: area.x + area.w / 2, y: area.y + area.h / 2 };
  const across = `${mm(drawer.width)} mm`;
  const deep = `${mm(drawer.depth)} mm`;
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

/** Draws the drawer from above with its front at the bottom, no larger than the room that it gets */
export function drawPlan(host, plan, room) {
  const { drawer, parts, grid } = plan;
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
    role: "img",
    "aria-label": `Plan of the ${mm(drawer.width)} by ${mm(drawer.depth)} mm drawer from above, with ${count} fitted compartments`,
  });
  root.append(svg("rect", { x: area.x, y: area.y, width: area.w, height: area.h, rx: 3, class: "plan-drawer" }));

  if (grid) {
    for (let col = 0; col < grid.across; col += 1) {
      for (let row = 0; row < grid.back; row += 1) {
        const cell = box({ left: grid.left + col * GRID_PITCH, front: grid.front + row * GRID_PITCH, width: GRID_PITCH - GRID_GAP, depth: GRID_PITCH - GRID_GAP });
        root.append(svg("rect", { x: cell.x, y: cell.y, width: cell.w, height: cell.h, rx: 2, class: "plan-cell" }));
      }
    }
  }

  const corner = plan.corner * scale;
  const hasTags = !grid && parts.length > 1;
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
    for (const pocket of part.pockets) group.append(pocketNode(pocket, box(pocket), corner, hasTags && tagOf(part)));
    root.append(group);
  }

  if (hasTags) {
    const splits = (from, side, end) =>
      [...new Set(parts.map((part) => part[from] + part[side]))].filter((at) => at < end - 2 * DRAWER_GAP);
    for (const at of splits("left", "width", drawer.width)) {
      const x = area.x + (at + DRAWER_GAP / 2) * scale;
      root.append(svg("line", { x1: x, x2: x, y1: area.y, y2: area.y + area.h, class: "plan-split" }));
    }
    for (const at of splits("front", "depth", drawer.depth)) {
      const y = area.y + area.h - (at + DRAWER_GAP / 2) * scale;
      root.append(svg("line", { x1: area.x, x2: area.x + area.w, y1: y, y2: y, class: "plan-split" }));
    }
    for (const part of parts) {
      const tag = tagOf(part);
      root.append(svg("g", { class: "plan-tag" },
        svg("rect", { x: tag.x, y: tag.y, width: tag.w, height: tag.h, rx: 3 }),
        svg("text", { x: tag.x + tag.w / 2, y: tag.y + 8 }, tag.text)));
    }
  }
  root.append(rules(area, drawer));
  host.replaceChildren(root);
}

/** One entry for each inside size, in the order of the list of objects */
export function legendEntries(plan) {
  const entries = new Map();
  for (const { object, width, depth } of plan.parts.flatMap((part) => part.pockets)) {
    if (!object) continue;
    const sides = [Math.max(width, depth), Math.min(width, depth)];
    const key = `${object.id}/${sides}`;
    const entry = entries.get(key) ?? { object, width: sides[0], depth: sides[1], count: 0 };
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
    size.textContent = entry.count > 0 ? sizeText(entry) : "Not placed";
    const name = document.createElement("span");
    name.textContent = entry.object.name;
    name.title = entry.object.name;
    const count = document.createElement("i");
    count.textContent = entry.count > 1 ? `×${entry.count}` : "";
    if (entry.count === 0) item.className = "is-missing";
    item.append(number, name, count, size);
    return item;
  }));
}

/** What stays free around the trays */
export function marginText({ drawer, height, grid, parts }) {
  const above = drawer.height - height;
  const tail = above > 0 ? `, ${mm(above)} mm above` : "";
  if (!grid) return `Free in the drawer: ${mm(DRAWER_GAP)} mm on each side${tail}.`;
  const right = drawer.width - (grid.across * GRID_PITCH - GRID_GAP) - grid.left;
  const isFull = parts.reduce((sum, { cells }) => sum + cells.across * cells.back, 0) === grid.across * grid.back;
  const back = drawer.depth - (grid.back * GRID_PITCH - GRID_GAP) - grid.front;
  return `${grid.across} × ${grid.back} grid units. Free in the drawer: ${mm(Math.min(grid.left, right))} mm left and right, `
    + `${mm(Math.min(grid.front, back))} mm front and back${tail}.${isFull ? "" : " Empty squares stay open."}`;
}
