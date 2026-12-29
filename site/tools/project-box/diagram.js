import { BOARD_THICKNESS, LIP_WALL, NOTCH_ROUND, ventsOf } from "./box.js";

const NAME_FONT = "550 11.5px Archivo, system-ui, sans-serif";
const SIZE_FONT = '500 11px "IBM Plex Mono", ui-monospace, monospace';
const TITLE_HEIGHT = 20;
const RULE_ROOM = 24;
const BETWEEN_VIEWS = 16;
const LABEL_STEP = 14;
const LEVEL_SPACE = 5;
const NARROW = 480;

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

const rect = (x, y, width, height, className, rx = 0) => svg("rect", { x, y, width, height, rx, class: className });

const holdsText = (length, text) => length >= widthOf(text, SIZE_FONT) + 20;

/** A dimension line between two points of one axis. A text that is too long for it goes to its right */
function rule({ from, to, at, isUpright = false, text }) {
  const half = widthOf(text, SIZE_FONT) / 2;
  const middle = (from + to) / 2;
  const isInside = holdsText(to - from, text);
  const spans = isInside ? [[from, middle - half - 5], [middle + half + 5, to]] : [[from, to]];
  const line = ([a, b]) => (isUpright ? `M${at} ${a}V${b}` : `M${a} ${at}H${b}`);
  const tick = (end) => (isUpright ? `M${at - 4} ${end}h8` : `M${end} ${at - 4}v8`);
  const [x, y] = isUpright ? [isInside ? at : at + half + 10, middle] : [isInside ? middle : to + half + 6, at];
  const isTurned = isUpright && isInside;
  return svg("g", {},
    svg("path", { class: "dia-rule", d: [...spans.map(line), tick(from), tick(to)].join("") }),
    svg("text", { x, y, class: "dia-size", ...(isTurned ? { transform: `rotate(-90 ${x.toFixed(2)} ${y.toFixed(2)})` } : {}) }, text));
}

const extension = (d) => svg("path", { class: "dia-extension", d });

/** The most text that fits into one of the boxes, upright or turned */
function boardLabel(size, boxes) {
  const name = { text: "Board", font: NAME_FONT, class: "" };
  const own = { text: size, font: SIZE_FONT, class: "dia-size" };
  for (const lines of [[name, own], [own], [name]]) {
    const across = Math.max(...lines.map((line) => widthOf(line.text, line.font))) + 10;
    const down = lines.length * LABEL_STEP + 4;
    for (const isTurned of [false, true]) {
      const box = boxes.find(({ w, h }) => (isTurned ? across <= h && down <= w : across <= w && down <= h));
      if (!box) continue;
      const group = svg("g", isTurned ? { transform: `rotate(-90 ${box.x.toFixed(2)} ${box.y.toFixed(2)})` } : {});
      lines.forEach((line, i) => {
        group.append(svg("text", { x: box.x, y: box.y + (i - (lines.length - 1) / 2) * LABEL_STEP, class: line.class }, line.text));
      });
      return group;
    }
  }
  return svg("g", {});
}

function topView(plan, { x, y, scale, text, size }) {
  const { outside, room, board, wall, corner, innerCorner, standoffs, notch } = plan;
  const [w, h] = [outside.x * scale, outside.y * scale];
  const middle = { x: x + w / 2, y: y + h / 2 };
  const centered = (across, down, className, radius) =>
    rect(middle.x - (across * scale) / 2, middle.y - (down * scale) / 2, across * scale, down * scale, className, radius * scale);
  const group = svg("g", { "data-view": "top" },
    centered(outside.x, outside.y, "dia-wall", corner),
    centered(room.x, room.y, "dia-room", innerCorner));
  if (notch) {
    const left = middle.x + (notch.at - notch.width / 2) * scale;
    group.append(svg("g", { "data-part": "notch" },
      rect(left, y + h - wall * scale - 0.7, notch.width * scale, wall * scale + 1.4, "dia-notch")));
  }
  group.append(svg("g", { "data-part": "board" }, centered(board.length, board.width, "dia-board", 0)));

  const boxes = [{ ...middle, w: board.length * scale, h: board.width * scale }];
  if (standoffs) {
    const { holeX, holeY, radius, pilot } = standoffs;
    const [dx, dy] = [(holeX * scale) / 2, (holeY * scale) / 2];
    for (const [sx, sy] of [[-1, -1], [1, -1], [-1, 1], [1, 1]]) {
      const at = { cx: middle.x + sx * dx, cy: middle.y + sy * dy };
      group.append(svg("g", { "data-part": "standoff" },
        svg("circle", { ...at, r: radius * scale, class: "dia-post" }),
        svg("circle", { ...at, r: Math.max((pilot * scale) / 2, 0.8), class: "dia-hole" })));
    }
    boxes.splice(0, 1,
      { ...middle, w: board.length * scale, h: (holeY - 2 * radius) * scale },
      { ...middle, w: (holeX - 2 * radius) * scale, h: board.width * scale });
    group.append(
      extension(`M${middle.x - dx} ${y - 18}V${middle.y - dy}M${middle.x + dx} ${y - 18}V${middle.y - dy}`
        + `M${middle.x + dx} ${middle.y - dy}H${x + w + 18}M${middle.x + dx} ${middle.y + dy}H${x + w + 18}`),
      rule({ from: middle.x - dx, to: middle.x + dx, at: y - 14, text: text(holeX) }),
      rule({ from: middle.y - dy, to: middle.y + dy, at: x + w + 14, isUpright: true, text: text(holeY) }));
  }
  group.append(
    boardLabel(size(board.length, board.width), boxes),
    rule({ from: x, to: x + w, at: y + h + 14, text: text(outside.x) }));
  if (holdsText(h, text(outside.y))) group.append(rule({ from: y, to: y + h, at: x - 14, isUpright: true, text: text(outside.y) }));
  return group;
}

/** Moves labels apart that would print over each other, from the top down and back up from the end */
function spread(places, least, most) {
  const out = [...places];
  for (let i = 0; i < out.length; i += 1) out[i] = Math.max(out[i], i === 0 ? least : out[i - 1] + LABEL_STEP);
  for (let i = out.length - 1; i >= 0; i -= 1) out[i] = Math.min(out[i], i === out.length - 1 ? most : out[i + 1] - LABEL_STEP);
  return out;
}

/** What the right side of the section names, from the top down */
function levels({ outside, lip, headroom, boardAt, standoffs, wall }, isNarrow) {
  const rim = outside.z;
  const names = isNarrow ? ["Lip", "Parts", "Posts"] : ["Lid lip", "Components", "Standoffs"];
  return [
    { name: names[0], from: rim, to: rim - lip, length: lip },
    { name: names[1], from: rim - lip, to: boardAt, length: headroom },
    ...(standoffs ? [{ name: names[2], from: boardAt, to: wall, length: standoffs.height }] : []),
  ];
}

const levelWidth = ({ name, length }, text) => widthOf(name, NAME_FONT) + LEVEL_SPACE + widthOf(text(length), SIZE_FONT);

function sectionView(plan, { x, y, scale, text, own, margin }) {
  const { outside, room, board, wall, lip, fit, innerCorner, standoffs, notch, hasVents, boardAt, headroom, assembledHeight } = plan;
  const w = outside.x * scale;
  const h = assembledHeight * scale;
  const up = (z) => y + h - z * scale;
  const across = (from) => x + w / 2 + from * scale;
  const block = (from, to, low, high, className, rx = 0) =>
    rect(across(from), up(high), (to - from) * scale, (high - low) * scale, className, rx);
  const rim = outside.z;
  const bevel = 80;
  const group = svg("g", { "data-view": "section" });

  const [out, inn] = [outside.x / 2, room.x / 2];
  const d = (points) => `M${points.map(([px, pz]) => `${across(px).toFixed(2)} ${up(pz).toFixed(2)}`).join("L")}Z`;
  group.append(block(-inn, inn, wall, rim, "dia-room"));
  group.append(svg("g", { "data-part": "components" },
    block(-board.length / 2, board.length / 2, boardAt, boardAt + headroom, "dia-components")));
  if (standoffs) {
    for (const side of [-1, 1]) {
      const middle = (side * standoffs.holeX) / 2;
      group.append(svg("g", { "data-part": "standoff" },
        block(middle - standoffs.radius, middle + standoffs.radius, wall, boardAt, "dia-post"),
        block(middle - standoffs.pilot / 2, middle + standoffs.pilot / 2, wall, boardAt, "dia-pilot")));
    }
  }
  group.append(svg("path", {
    class: "dia-wall",
    d: d([[-out, bevel], [-out + bevel, 0], [out - bevel, 0], [out, bevel], [out, rim], [inn, rim], [inn, wall], [-inn, wall], [-inn, rim], [-out, rim]]),
  }));
  if (notch) {
    const low = Math.max(rim - notch.depth, 0);
    const round = NOTCH_ROUND * scale;
    const [left, right] = [across(notch.at - notch.width / 2), across(notch.at + notch.width / 2)];
    group.append(svg("g", { "data-part": "notch" }, svg("path", {
      class: "dia-notch-behind",
      d: `M${left} ${up(rim)}V${up(low) - round}a${round} ${round} 0 0 0 ${round} ${round}H${right - round}a${round} ${round} 0 0 0 ${round} ${-round}V${up(rim)}`,
    })));
  }
  group.append(svg("g", { "data-part": "board" },
    block(-board.length / 2, board.length / 2, boardAt, boardAt + BOARD_THICKNESS, "dia-board")));

  const lipOut = inn - fit.gap;
  const lid = svg("g", { "data-part": "lid" },
    svg("path", {
      class: "dia-lid",
      d: d([
        [-out, rim], [-lipOut, rim], [-lipOut, rim - lip], [-lipOut + LIP_WALL, rim - lip], [-lipOut + LIP_WALL, rim],
        [lipOut - LIP_WALL, rim], [lipOut - LIP_WALL, rim - lip], [lipOut, rim - lip], [lipOut, rim],
        [out, rim], [out, assembledHeight - bevel], [out - bevel, assembledHeight], [-out + bevel, assembledHeight], [-out, assembledHeight - bevel],
      ]),
    }));
  if (hasVents) {
    for (const at of ventsOf(plan).places) {
      lid.append(svg("g", { "data-part": "vent" }, block(at - 100, at + 100, rim, assembledHeight, "dia-vent")));
    }
  }
  group.append(lid);

  const right = x + w;
  const middles = own.map(({ from, to }) => (up(from) + up(to)) / 2);
  const places = spread(middles, y - margin + 6, y + h + margin - 6);
  const ends = [...new Set(own.flatMap(({ from, to }) => [from, to]))];
  group.append(
    extension(ends.map((z) => `M${across(inn)} ${up(z)}H${right + 12}`).join("")),
    svg("path", { class: "dia-rule", d: `M${right + 12} ${up(own[0].from)}V${up(own.at(-1).to)}${ends.map((z) => `M${right + 8} ${up(z)}h8`).join("")}` }));
  own.forEach((level, i) => {
    group.append(
      svg("path", { class: "dia-extension", d: `M${right + 12} ${middles[i]}L${right + 22} ${places[i]}` }),
      svg("text", { x: right + 25, y: places[i], class: "dia-level" }, level.name, svg("tspan", { class: "dia-size", dx: LEVEL_SPACE }, text(level.length))));
  });
  if (holdsText(h, text(assembledHeight))) group.append(rule({ from: y, to: y + h, at: x - 14, isUpright: true, text: text(assembledHeight) }));
  return group;
}

/** Draws the box from above and cut open below it, both at one scale and no larger than `space` */
export function drawDiagram(host, plan, { space, text, size }) {
  const { outside, assembledHeight } = plan;
  const own = levels(plan, space.width < NARROW);
  const pad = {
    left: 26,
    right: 30 + Math.max(...own.map((level) => levelWidth(level, text))),
    top: TITLE_HEIGHT + RULE_ROOM,
    middle: RULE_ROOM + BETWEEN_VIEWS + TITLE_HEIGHT,
    bottom: 8,
  };
  const scale = Math.min(
    (space.width - pad.left - pad.right) / outside.x,
    (space.height - pad.top - pad.middle - pad.bottom) / (outside.y + assembledHeight),
  );
  const w = outside.x * scale;
  const x = pad.left + (space.width - pad.left - pad.right - w) / 2;
  const top = pad.top;
  // a flat box leaves room above and below its section, so the labels beside it stay apart
  const margin = Math.max(0, (own.length * LABEL_STEP - assembledHeight * scale) / 2);
  const titleOfSection = top + outside.y * scale + pad.middle - TITLE_HEIGHT;
  const second = titleOfSection + TITLE_HEIGHT + margin;
  const height = second + assembledHeight * scale + margin + pad.bottom;
  const title = (words, y, length, what) =>
    svg("text", { x: 2, y, class: "dia-title" }, holdsText(length * scale, text(length)) ? words : `${words}, ${text(length)} ${what}`);
  host.replaceChildren(svg("svg", {
    viewBox: `0 0 ${space.width.toFixed(2)} ${height.toFixed(2)}`,
    height,
    role: "img",
    "aria-label": `Project box for a ${size(plan.board.length, plan.board.width)} board from above and in section. `
      + `Outside ${text(outside.x)} by ${text(outside.y)}, ${text(assembledHeight)} high with its lid`,
  },
  title("Top view without lid", 9, outside.y, "wide"),
  topView(plan, { x, y: top, scale, text, size }),
  title("Section through the middle", titleOfSection + 5, assembledHeight, "high"),
  sectionView(plan, { x, y: second, scale, text, own, margin })));
}
