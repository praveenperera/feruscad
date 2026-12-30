import { lengthText, units } from "./config.js";
import { CORNER_CUT, NOTCH } from "./guide.js";

const LABEL_FONT = "550 11.5px Archivo, system-ui, sans-serif";
const SIZE_FONT = '500 11px "IBM Plex Mono", ui-monospace, monospace';
const LINE = 14;
const TITLE = 22;

/** The board in the side view, and how far it goes on below the guide */
const BOARD = units(19);
const BOARD_BELOW = units(9);
const LARGEST_SCALE = 3.8 / 100;
/** Views stand side by side from this width on, and one above the other below it */
const SIDE_BY_SIDE = 520;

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

const text = (x, y, words, style, attributes = {}) => svg("text", { x, y, class: style, ...attributes }, words);
const size = (x, y, words, name, attributes = {}) => text(x, y, words, "plan-size", { "data-size": name, ...attributes });
const upright = (x, y) => ({ transform: `rotate(-90 ${x.toFixed(2)} ${y.toFixed(2)})` });
const rule = (d, style = "plan-rule") => svg("path", { d, class: style });

const across = (from, to, y) => `M${from} ${y}H${to}M${from} ${y - 4}v8M${to} ${y - 4}v8`;
const down = (from, to, x) => `M${x} ${from}V${to}M${x - 4} ${from}h8M${x - 4} ${to}h8`;

/** The side of the guide that lies against the wood, which is the top while it prints. `at` is the point where the center line meets the edge of the drawer or door */
function topView(plan, at, scale, unit, gutter) {
  const { width, front, lipThickness, holes, hole, offset, drill, hasNotch, pull, stop, sleeve, diameter } = plan;
  const x = (own) => at.x + own * scale;
  const y = (own) => at.y - own * scale;
  const [left, right, top, bottom] = [x(-width / 2), x(width / 2), y(lipThickness), y(-front)];
  const cut = CORNER_CUT * scale;
  const notch = { half: NOTCH.half * scale, depth: NOTCH.depth * scale };
  const middle = x(plan.center);
  const vee = hasNotch ? `H${middle + notch.half}L${middle} ${bottom - notch.depth}L${middle - notch.half} ${bottom}` : "";
  const group = svg("g", { "data-view": "top" });
  group.append(
    text(left, at.top, "Side facing the wood", "dg-title"),
    rule(`M${left} ${top}H${right}V${bottom - cut}L${right - cut} ${bottom}${vee}H${left + cut}L${left} ${bottom - cut}Z`, "dg-plate"),
    svg("rect", { x: left, y: top, width: right - left, height: at.y - top, class: "dg-lip" }),
  );
  if (hasNotch) group.append(svg("rect", { x: middle - notch.half, y: top, width: 2 * notch.half, height: at.y - top, class: "dg-notch" }));
  const insideLeft = left + (stop?.left ? lipThickness * scale : 0);
  const insideRight = right - (stop?.right ? lipThickness * scale : 0);
  const end = bottom - units(4) * scale;
  for (const [active, edge, inside] of [[stop?.left, left, insideLeft], [stop?.right, right, insideRight]]) {
    if (!active) continue;
    group.append(
      svg("rect", { x: Math.min(edge, inside), y: at.y, width: lipThickness * scale, height: end - at.y, class: "dg-lip dg-stop" }),
      rule(`M${inside} ${at.y}V${end}`, "dg-edge"),
    );
  }
  group.append(
    rule(`M${insideLeft} ${at.y}H${insideRight}`, "dg-edge"),
    rule(`M${middle} ${top - 5}V${bottom + 6}`, "dg-center"),
  );
  for (const own of holes) {
    const center = { cx: x(own), cy: y(-offset) };
    if (sleeve) group.append(svg("circle", { ...center, r: (diameter / 2) * scale, class: "dg-cut dg-seat" }));
    group.append(svg("circle", { ...center, r: (hole / 2) * scale, class: "dg-hole", "data-hole": "" }));
    group.append(rule(`M${center.cx - 3} ${center.cy}h6M${center.cx} ${center.cy - 3}v6`));
  }

  const holeY = y(-offset);
  if (pull.kind === "bar") {
    const [first, last] = holes.map(x);
    const line = top - 14;
    group.append(
      rule(`M${first} ${holeY - 5}V${line}M${last} ${holeY - 5}V${line}`, "dg-reach"),
      rule(across(first, last, line)),
      size(middle, line - 11, lengthText(pull.spacing, unit), "spacing"),
    );
  }
  if (stop) {
    const edge = stop.left ? insideLeft : insideRight;
    const nearest = x(stop.left ? holes[0] : holes.at(-1));
    const line = top - (pull.kind === "bar" ? 44 : 14);
    const label = lengthText(stop.distance, unit);
    const half = widthOf(label, SIZE_FONT) / 2 + 4;
    const position = Math.max(left, Math.min(right, (nearest + edge) / 2));
    group.append(
      rule(`M${edge} ${at.y}V${line}M${nearest} ${holeY - 5}V${line}`, "dg-reach"),
      rule(across(edge, nearest, line)),
      size(Math.max(half, position), line - 11, label, "side-offset"),
    );
  }
  const side = left - 15;
  group.append(
    rule(`M${left - 3} ${at.y}H${side}M${x(holes[0]) - 5} ${holeY}H${side}`, "dg-reach"),
    rule(down(at.y, holeY, side)),
    size(side - 11, (at.y + holeY) / 2, lengthText(offset, unit), "offset", upright(side - 11, (at.y + holeY) / 2)),
    rule(`M${x(holes.at(-1)) + (diameter / 2) * scale + 1} ${holeY}H${right + 9}`),
    size(right + 13, holeY - LINE / 2, lengthText(drill, unit), "drill", { "text-anchor": "start" }),
    text(right + 13, holeY + LINE / 2, "drill bit", "plan-soft", { "text-anchor": "start" }),
    text(Math.max(40, middle), bottom + 15, hasNotch ? "Center notch" : "Center", "plan-soft"),
    rule(across(left, right, bottom + gutter - 19)),
    size(at.x, bottom + gutter - 7, lengthText(width, unit), "width"),
  );
  return group;
}

/** The guide on a drawer or door, cut through a hole. `at` is the corner between plate and lip */
function sideView(plan, at, scale, unit) {
  const { front, lipThickness, thickness, lipDepth, hole, offset, sleeve, diameter } = plan;
  const x = (own) => at.x + own * scale;
  const y = (own) => at.y - own * scale;
  const [face, top, bottom, end] = [x(-thickness), y(lipThickness), y(-front), x(lipDepth)];
  const boardEnd = bottom + BOARD_BELOW * scale;
  const boardBack = x(BOARD);
  const holeY = y(-offset);
  const half = (hole / 2) * scale;
  const beside = Math.max(end, boardBack) + 8;
  const group = svg("g", { "data-view": "side" });
  const shoulder = sleeve ? x(-sleeve.depth) : at.x;
  const outer = diameter / 2 * scale;
  group.append(
    text(face - 24, at.top, "On the drawer or door", "dg-title"),
    svg("rect", { x: at.x, y: at.y, width: boardBack - at.x, height: boardEnd - at.y, class: "dg-board" }),
    rule(`M${at.x} ${boardEnd}V${at.y}H${boardBack}V${boardEnd}`, "dg-board-line"),
    rule(`M${face} ${top}H${end}V${at.y}H${at.x}V${bottom}H${face}Z`, "dg-cut"),
    rule(`M${face} ${holeY - half}H${shoulder}V${holeY - outer}H${at.x}V${holeY + outer}H${shoulder}V${holeY + half}H${face}Z`, "dg-hole"),
    rule(`M${face - 24} ${holeY}H${boardBack}`, "dg-center"),
    rule(`M${face - 24} ${holeY}H${face - 5}m-5 -4l5 4l-5 4`, "dg-drill"),
    rule(`M${at.x} ${boardEnd}V${at.y}H${end}`, "dg-edge"),
    rule(across(at.x, end, top - 14)),
    size((at.x + end) / 2, top - 25, lengthText(lipDepth, unit), "lip-depth"),
    rule(across(face, at.x, boardEnd + 12)),
    size((face + at.x) / 2, boardEnd + 25, lengthText(thickness, unit), "thickness"),
    text(beside, (at.y + top) / 2, "Lip", "plan-soft", { "text-anchor": "start" }),
    text(beside, Math.max(holeY, at.y + 18), "Drawer", "plan-soft", { "text-anchor": "start" }),
    text(beside, Math.max(holeY, at.y + 18) + LINE, "front", "plan-soft", { "text-anchor": "start" }),
  );
  if (sleeve) group.append(
    size(at.x, boardEnd + 45, `Seat Ø${lengthText(diameter, unit)}`, "seat"),
    size(at.x, boardEnd + 60, `${lengthText(sleeve.depth, unit)} deep`, "seat-depth"),
  );
  return group;
}

/** Draws both views, no larger than the room that they get */
export function drawDiagram(host, plan, unit, room) {
  const { width, depth, lipThickness, thickness, lipDepth, drill, offset, pull } = plan;
  const isWide = room.width >= SIDE_BY_SIDE;
  const left = 36;
  const right = 18 + Math.max(widthOf(lengthText(drill, unit), SIZE_FONT), widthOf("drill bit", LABEL_FONT));
  const sideHead = TITLE + 38;
  const head = sideHead + (plan.stop && pull.kind === "bar" ? 30 : 0);
  const foot = 48;
  const side = { left: 28, right: 58, width: thickness + Math.max(BOARD, lipDepth), height: depth + BOARD_BELOW, foot: plan.sleeve ? 70 : 34 };
  const gap = isWide ? 18 : 16;

  const byWidth = isWide
    ? (room.width - left - right - gap - side.left - side.right) / (width + side.width)
    : Math.min((room.width - left - right) / width, (room.width - side.left - side.right) / side.width);
  const byHeight = isWide
    ? (room.height - head - Math.max(foot, side.foot)) / side.height
    : (room.height - head - sideHead - gap - foot - side.foot) / (depth + side.height);
  const scale = Math.min(byWidth, byHeight, LARGEST_SCALE);

  const used = isWide ? left + right + gap + side.left + side.right + (width + side.width) * scale : left + right + width * scale;
  const start = Math.max(0, (room.width - used) / 2);
  const top = { x: start + left + (width / 2) * scale, y: head + lipThickness * scale, top: 8 };
  const topHeight = head + depth * scale + foot;
  const sideTop = isWide ? 0 : topHeight + gap;
  const sideStart = isWide
    ? start + left + width * scale + right + gap + side.left
    : Math.max(side.left, (room.width - side.width * scale + side.left - side.right) / 2);
  const onSide = {
    x: sideStart + thickness * scale,
    y: sideTop + (isWide ? head : sideHead) + lipThickness * scale,
    top: sideTop + 8,
  };
  const sideHeight = (isWide ? head : sideHead) + side.height * scale + side.foot;
  const height = Math.max(topHeight, sideTop + sideHeight);

  const spaced = pull.kind === "bar" ? `two holes ${lengthText(pull.spacing, unit)} apart` : "one hole";
  const root = svg("svg", {
    viewBox: `0 0 ${room.width.toFixed(2)} ${height.toFixed(2)}`,
    height,
    role: "img",
    "aria-label": `Drill guide with ${spaced}, ${lengthText(offset, unit)} from the edge, for a ${lengthText(drill, unit)} drill bit`,
  });
  const hatch = svg("pattern", { id: "dg-hatch", width: 7, height: 7, patternUnits: "userSpaceOnUse", patternTransform: "rotate(45)" }, rule("M0 0V7", "dg-hatch-line"));
  root.append(svg("defs", {}, hatch), topView(plan, top, scale, unit, foot), sideView(plan, onSide, scale, unit));
  host.replaceChildren(root);
}
