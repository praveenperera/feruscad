import { LIP_WALL, NOTCH_ROUND, SLOT_ROUND, supportsOf, ventsOf } from "./box.js";
import { WALLS, openingField } from "./config.js";

const NAME_FONT = "550 11.5px Archivo, system-ui, sans-serif";
const SIZE_FONT = '500 11px "IBM Plex Mono", ui-monospace, monospace';
const TITLE_HEIGHT = 20;
const RULE_ROOM = 24;
const BETWEEN_VIEWS = 16;
const LABEL_STEP = 14;
const LEVEL_SPACE = 5;
const NARROW = 480;
const BADGE = 7.5;
const BETWEEN_BADGES = 2 * BADGE + 2;
const CORNERS = [[-1, -1], [1, -1], [-1, 1], [1, 1]];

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

/** Moves places along a line apart until `step` lies between them, from the start on and back from the end */
function spread(places, step, least, most) {
  const out = [...places];
  for (let i = 0; i < out.length; i += 1) out[i] = Math.max(out[i], i === 0 ? least : out[i - 1] + step);
  for (let i = out.length - 1; i >= 0; i -= 1) out[i] = Math.min(out[i], i === out.length - 1 ? most : out[i + 1] - step);
  return out;
}

const badge = (x, y, number) => svg("g", { "data-part": "badge" },
  svg("circle", { cx: x, cy: y, r: BADGE, class: "dia-badge" }),
  svg("text", { x, y: y + 0.5, class: "dia-number" }, String(number)));

/** The openings where they cut the walls. More than one get the numbers of the form */
function openingMarks({ openings, outside, wall }, { middle, scale }) {
  const group = svg("g", {});
  const badges = [];
  for (const { id, along, side } of WALLS) {
    const own = openings.map((opening, i) => ({ ...opening, number: i + 1 })).filter((opening) => opening.wall === id);
    const isAcross = along === "x";
    const half = ((isAcross ? outside.y : outside.x) / 2 - wall / 2) * scale;
    const center = isAcross ? middle.y - side * half : middle.x + side * half;
    const placeOf = ({ at }) => (isAcross ? middle.x + at * scale : middle.y - at * scale);
    const thick = wall * scale + 1.4;
    for (const opening of own) {
      const [place, long] = [placeOf(opening), opening.width * scale];
      const box = isAcross ? [place - long / 2, center - thick / 2, long, thick] : [center - thick / 2, place - long / 2, thick, long];
      group.append(svg("g", { "data-part": "opening", "data-wall": id, "data-refused": String(opening.isRefused) }, rect(...box, "dia-opening")));
    }
    const sorted = [...own].sort((a, b) => placeOf(a) - placeOf(b));
    const reach = ((isAcross ? outside.x : outside.y) / 2) * scale;
    const from = isAcross ? middle.x : middle.y;
    spread(sorted.map(placeOf), BETWEEN_BADGES, from - reach + BADGE, from + reach - BADGE)
      .forEach((place, i) => badges.push(isAcross ? badge(place, center, sorted[i].number) : badge(center, place, sorted[i].number)));
  }
  if (openings.length > 1) group.append(...badges);
  return group;
}

/** The mount of the board, and the free places left for its name */
function mountMarks(plan, { middle, scale, top, right, text }) {
  const { mount, board, posts, wall, outside } = plan;
  const group = svg("g", {});
  const whole = { ...middle, w: board.length * scale, h: board.width * scale };
  if (mount.kind === "supports") {
    const [w, h] = [mount.grip * scale, mount.grip * scale];
    for (const [sx, sy] of CORNERS) {
      const [x, y] = [middle.x + sx * (whole.w / 2 - w / 2), middle.y + sy * (whole.h / 2 - h / 2)];
      group.append(svg("g", { "data-part": "support" }, rect(x - w / 2, y - h / 2, w, h, "dia-support")));
    }
    return { group, boxes: [{ ...whole, h: whole.h - 2 * h }, { ...whole, w: whole.w - 2 * w }] };
  }
  if (mount.kind === "loose") return { group, boxes: [whole] };

  const { holeX, holeY, atX, atY, radius, pilot } = mount;
  const [dx, dy] = [(holeX * scale) / 2, (holeY * scale) / 2];
  const hub = { x: middle.x + atX * scale, y: middle.y - atY * scale };
  for (const [sx, sy] of CORNERS) {
    const at = { cx: hub.x + sx * dx, cy: hub.y + sy * dy };
    group.append(svg("g", { "data-part": "standoff" },
      svg("circle", { ...at, r: radius * scale, class: "dia-post" }),
      svg("circle", { ...at, r: Math.max((pilot * scale) / 2, 0.8), class: "dia-hole" })));
  }
  group.append(
    extension(`M${hub.x - dx} ${top - 18}V${hub.y - dy}M${hub.x + dx} ${top - 18}V${hub.y - dy}`
      + `M${hub.x + dx} ${hub.y - dy}H${right + 18}M${hub.x + dx} ${hub.y + dy}H${right + 18}`),
    rule({ from: hub.x - dx, to: hub.x + dx, at: top - 14, text: text(holeX) }),
    rule({ from: hub.y - dy, to: hub.y + dy, at: right + 14, isUpright: true, text: text(holeY) }));
  const across = { x: hub.x, y: middle.y, w: 2 * (dx - radius * scale), h: whole.h };
  const down = { x: middle.x, y: hub.y, w: whole.w, h: 2 * (dy - radius * scale) };
  return { group, boxes: [down, across] };
}

function topView(plan, { x, y, scale, text, size }) {
  const { outside, footprint, room, board, wall, corner, innerCorner, posts, tabs } = plan;
  const [w, h] = [outside.x * scale, outside.y * scale];
  const middle = { x: x + w / 2, y: y + h / 2 };
  const out = ((footprint.x - outside.x) / 2) * scale;
  const centered = (across, down, className, radius) =>
    rect(middle.x - (across * scale) / 2, middle.y - (down * scale) / 2, across * scale, down * scale, className, radius * scale);
  const group = svg("g", { "data-view": "top" });
  if (tabs) {
    for (const side of [-1, 1]) {
      for (const at of tabs.places) {
        const [long, wide] = [2 * tabs.out * scale, tabs.width * scale];
        const [edge, place] = [middle.x + (side * w) / 2, middle.y - at * scale];
        group.append(svg("g", { "data-part": "tab" },
          rect(edge - long / 2, place - wide / 2, long, wide, "dia-wall", wide / 2),
          svg("circle", { cx: edge + side * tabs.holeOut * scale, cy: place, r: (tabs.hole * scale) / 2, class: "dia-hole" })));
      }
    }
  }
  group.append(
    centered(outside.x, outside.y, "dia-wall", corner),
    centered(room.x, room.y, "dia-room", innerCorner));
  if (posts) {
    const reach = (posts.reach - wall) * scale;
    const round = posts.radius * scale;
    for (const [sx, sy] of CORNERS) {
      const [left, up] = [middle.x + sx * ((room.x * scale) / 2 + 0.6), middle.y + sy * ((room.y * scale) / 2 + 0.6)];
      const [inX, inY] = [-sx * (reach + 0.6), -sy * (reach + 0.6)];
      const seat = posts.seat * scale;
      group.append(svg("g", { "data-part": "lid-screw" },
        svg("path", { class: "dia-block", d: `M${left} ${up}h${inX}v${inY + sy * round}a${round} ${round} 0 0 ${sx * sy > 0 ? 1 : 0} ${sx * round} ${-sy * round}H${left}Z` }),
        svg("circle", { cx: middle.x + sx * (w / 2 - seat), cy: middle.y + sy * (h / 2 - seat), r: Math.max((posts.bore * scale) / 2, 0.8), class: "dia-hole" })));
    }
  }
  group.append(svg("g", { "data-part": "board" }, centered(board.length, board.width, "dia-board", 0)));
  const mounted = mountMarks(plan, { middle, scale, top: y, right: x + w + out, text });
  group.append(
    mounted.group,
    boardLabel(size(board.length, board.width), mounted.boxes),
    openingMarks(plan, { middle, scale }),
    rule({ from: x - out, to: x + w + out, at: y + h + 14, text: text(footprint.x) }));
  if (holdsText(h, text(outside.y))) group.append(rule({ from: y, to: y + h, at: x - out - 14, isUpright: true, text: text(outside.y) }));
  return group;
}

/** What the right side of the section names, from the top down */
function levels({ outside, lip, headroom, boardAt, mount, wall }, isNarrow) {
  const rim = outside.z;
  const names = isNarrow
    ? { lip: "Lip", parts: "Parts", standoffs: "Posts", supports: "Ledge" }
    : { lip: "Lid lip", parts: "Components", standoffs: "Standoffs", supports: "Supports" };
  return [
    { name: names.lip, from: rim, to: rim - lip, length: lip },
    { name: names.parts, from: rim - lip, to: boardAt, length: headroom },
    ...(mount.kind === "loose" ? [] : [{ name: names[mount.kind], from: boardAt, to: wall, length: mount.height }]),
  ];
}

const levelWidth = ({ name, length }, text) => widthOf(name, NAME_FONT) + LEVEL_SPACE + widthOf(text(length), SIZE_FONT);

/** The part of a side wall opening that the cut through the middle meets, or null when it passes beside */
function cutThrough({ shape, at, width, low, high }) {
  const [beside, half] = [Math.abs(at), width / 2];
  if (beside >= half) return null;
  if (shape === "round") {
    const [middle, reach] = [(low + high) / 2, Math.sqrt(half ** 2 - beside ** 2)];
    return { low: Math.max(low, middle - reach), high: Math.min(high, middle + reach) };
  }
  const round = shape === "notch"
    ? Math.min(NOTCH_ROUND, half, high - low)
    : Math.min(SLOT_ROUND, half, (high - low) / 2);
  const flat = half - round;
  if (beside <= flat) return { low, high };
  const inset = round - Math.sqrt(round ** 2 - (beside - flat) ** 2);
  return { low: low + inset, high: shape === "notch" ? high : high - inset };
}

/** The openings of the front and the back wall as dashed outlines, the ones of the side walls where the cut meets them */
function sectionOpenings({ openings, outside, room }, { across, up, scale, block }) {
  const group = svg("g", {});
  for (const opening of openings) {
    const { shape, wall, at, width, low, high, isRefused } = opening;
    const { along, side } = WALLS.find((own) => own.id === wall);
    const own = svg("g", { "data-part": "opening", "data-wall": wall, "data-refused": String(isRefused) });
    if (along === "y") {
      const cut = cutThrough(opening);
      if (!cut) continue;
      const [inner, outer] = [side * room.x / 2, side * outside.x / 2];
      own.append(block(Math.min(inner, outer), Math.max(inner, outer), cut.low, cut.high, "dia-opening"));
    } else if (shape === "notch") {
      const round = NOTCH_ROUND * scale;
      const [left, right] = [across(at - width / 2), across(at + width / 2)];
      own.append(svg("path", {
        class: "dia-opening-behind",
        d: `M${left} ${up(high)}V${up(low) - round}a${round} ${round} 0 0 0 ${round} ${round}H${right - round}a${round} ${round} 0 0 0 ${round} ${-round}V${up(high)}`,
      }));
    } else {
      own.append(block(at - width / 2, at + width / 2, low, high, "dia-opening-behind", (shape === "round" ? width / 2 : SLOT_ROUND) * scale));
    }
    group.append(own);
  }
  return group;
}

function sectionView(plan, { x, y, scale, text, own, margin }) {
  const { outside, footprint, room, board, wall, lip, fit, mount, posts, tabs, hasVents, boardAt, boardTop, headroom, assembledHeight } = plan;
  const w = outside.x * scale;
  const h = assembledHeight * scale;
  const tabOut = ((footprint.x - outside.x) / 2) * scale;
  const up = (z) => y + h - z * scale;
  const across = (from) => x + w / 2 + from * scale;
  const block = (from, to, low, high, className, rx = 0) =>
    rect(across(from), up(high), (to - from) * scale, (high - low) * scale, className, rx);
  const rim = outside.z;
  const bevel = 80;
  const group = svg("g", { "data-view": "section" });

  const [out, inn] = [outside.x / 2, room.x / 2];
  const d = (points) => `M${points.map(([px, pz]) => `${across(px).toFixed(2)} ${up(pz).toFixed(2)}`).join("L")}Z`;
  /** Draws something on the left, and its mirror image on the right */
  const both = (from, to, ...rest) => [block(from, to, ...rest), block(-to, -from, ...rest)];
  group.append(block(-inn, inn, wall, rim, "dia-room"));
  if (posts) {
    const end = out - posts.reach;
    const seat = out - posts.seat;
    group.append(svg("g", { "data-part": "lid-screw" },
      ...both(end, inn, wall, rim, "dia-block"),
      ...both(seat - posts.bore / 2, seat + posts.bore / 2, rim - posts.depth, rim, "dia-pilot")));
  }
  group.append(svg("g", { "data-part": "components" },
    block(-board.length / 2, board.length / 2, boardAt, boardAt + headroom, "dia-components")));
  if (mount.kind === "standoffs") {
    for (const side of [-1, 1]) {
      const middle = mount.atX + (side * mount.holeX) / 2;
      group.append(svg("g", { "data-part": "standoff" },
        block(middle - mount.radius, middle + mount.radius, wall, boardAt, "dia-post"),
        block(middle - mount.pilot / 2, middle + mount.pilot / 2, wall, boardAt, "dia-pilot")));
    }
  }
  if (tabs) {
    group.append(svg("g", { "data-part": "tab" },
      ...both(out - bevel, out + tabs.out, 0, tabs.thick, "dia-wall"),
      ...both(out + tabs.holeOut - tabs.hole / 2, out + tabs.holeOut + tabs.hole / 2, 0, tabs.thick, "dia-vent")));
  }
  group.append(svg("path", {
    class: "dia-wall",
    d: d([[-out, bevel], [-out + bevel, 0], [out - bevel, 0], [out, bevel], [out, rim], [inn, rim], [inn, wall], [-inn, wall], [-inn, rim], [-out, rim]]),
  }));
  const lipOut = inn - fit.gap;
  const lid = svg("g", { "data-part": "lid" });
  if (mount.kind === "supports") {
    const { reach, pocket, from, to, holdAt } = supportsOf(plan);
    const edge = board.length / 2;
    group.append(svg("g", { "data-part": "support" },
      ...both(inn - reach, inn, wall, from, "dia-post"),
      ...both(edge + pocket, inn, from, to, "dia-post")));
    lid.append(...both(inn - reach, lipOut, holdAt, rim, "dia-hold"));
  }
  group.append(
    svg("g", { "data-part": "board" }, block(-board.length / 2, board.length / 2, boardAt, boardTop, "dia-board")),
    sectionOpenings(plan, { across, up, scale, block }));

  lid.append(svg("path", {
    class: "dia-lid",
    d: d([
      [-out, rim], [-lipOut, rim], [-lipOut, rim - lip], [-lipOut + LIP_WALL, rim - lip], [-lipOut + LIP_WALL, rim],
      [lipOut - LIP_WALL, rim], [lipOut - LIP_WALL, rim - lip], [lipOut, rim - lip], [lipOut, rim],
      [out, rim], [out, assembledHeight - bevel], [out - bevel, assembledHeight], [-out + bevel, assembledHeight], [-out, assembledHeight - bevel],
    ]),
  }));
  if (posts) {
    const { head, hole } = posts.screw;
    const neck = assembledHeight - (head - hole) / 2;
    for (const side of [-1, 1]) {
      const at = side * (out - posts.seat);
      lid.append(svg("path", {
        class: "dia-vent",
        d: d([[at - head / 2, assembledHeight], [at - hole / 2, neck], [at - hole / 2, rim], [at + hole / 2, rim], [at + hole / 2, neck], [at + head / 2, assembledHeight]]),
      }));
    }
  }
  if (hasVents) {
    for (const at of ventsOf(plan).places) {
      lid.append(svg("g", { "data-part": "vent" }, block(at - 100, at + 100, rim, assembledHeight, "dia-vent")));
    }
  }
  group.append(lid);

  const right = x + w + tabOut;
  const middles = own.map(({ from, to }) => (up(from) + up(to)) / 2);
  const places = spread(middles, LABEL_STEP, y - margin + 6, y + h + margin - 6);
  const ends = [...new Set(own.flatMap(({ from, to }) => [from, to]))];
  group.append(
    extension(ends.map((z) => `M${across(inn)} ${up(z)}H${right + 12}`).join("")),
    svg("path", { class: "dia-rule", d: `M${right + 12} ${up(own[0].from)}V${up(own.at(-1).to)}${ends.map((z) => `M${right + 8} ${up(z)}h8`).join("")}` }));
  own.forEach((level, i) => {
    group.append(
      svg("path", { class: "dia-extension", d: `M${right + 12} ${middles[i]}L${right + 22} ${places[i]}` }),
      svg("text", { x: right + 25, y: places[i], class: "dia-level" }, level.name, svg("tspan", { class: "dia-size", dx: LEVEL_SPACE }, text(level.length))));
  });
  if (holdsText(h, text(assembledHeight))) group.append(rule({ from: y, to: y + h, at: x - tabOut - 14, isUpright: true, text: text(assembledHeight) }));
  return group;
}

/** An opening with sizes that do not fit still shows inside of the box, next to the problem that names it */
function insideBox(opening, { outside, problems }) {
  const span = WALLS.find((own) => own.id === opening.wall).along === "x" ? outside.x : outside.y;
  const width = Math.min(opening.width, span);
  const most = (span - width) / 2;
  const low = Math.min(Math.max(opening.low, 0), outside.z);
  const isRefused = problems.some(({ fields }) => fields.some((own) => own.startsWith(openingField(opening.id, ""))));
  return { ...opening, isRefused, width, low, at: Math.min(Math.max(opening.at, -most), most), high: Math.min(Math.max(opening.high, low), outside.z) };
}

/** Draws the box from above and cut open below it, both at one scale and no larger than `space` */
export function drawDiagram(host, asked, { space, text, size }) {
  const plan = { ...asked, openings: asked.openings.map((own) => insideBox(own, asked)) };
  const { outside, footprint, assembledHeight } = plan;
  const own = levels(plan, space.width < NARROW);
  const pad = {
    left: 26,
    right: 30 + Math.max(...own.map((level) => levelWidth(level, text))),
    top: TITLE_HEIGHT + RULE_ROOM,
    middle: RULE_ROOM + BETWEEN_VIEWS + TITLE_HEIGHT,
    bottom: 8,
  };
  const scale = Math.min(
    (space.width - pad.left - pad.right) / footprint.x,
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
      + `Outside ${text(footprint.x)} by ${text(outside.y)}, ${text(assembledHeight)} high with its lid`,
  },
  title(plan.openings.length > 0 ? "Top view, front at the bottom" : "Top view without lid", 9, outside.y, "wide"),
  topView(plan, { x, y: top, scale, text, size }),
  title("Section through the middle", titleOfSection + 5, assembledHeight, "high"),
  sectionView(plan, { x, y: second, scale, text, own, margin })));
}
