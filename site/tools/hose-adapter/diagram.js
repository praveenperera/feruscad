import { lengthText, units } from "./config.js";

const SVG = "http://www.w3.org/2000/svg";
const ROW = 16;
const HATCH = '<defs><pattern id="cut" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect class="cut-fill" width="6" height="6"/><path class="cut-line" d="M0 0V6"/></pattern></defs>';
/** Room between a mouth and its dimension lines, in pixels */
const ROWS = { fit: 3, inner: 21, outer: 37, pad: 11 };
const LEAST_MIDDLE = 74;
const HOSE_WALL = units(2.5);
const HOSE_PAST_MOUTH = 13;

function element(name, attributes, text) {
  const node = document.createElementNS(SVG, name);
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, String(value));
  if (text !== undefined) node.textContent = text;
  return node;
}

const points = (list) => list.map(([x, y]) => `${x.toFixed(2)},${y.toFixed(2)}`).join(" ");

const fitText = (end, unit) => `Slides ${end.fit === "over" ? "over" : "inside"} Ø${lengthText(end.measured, unit)}`;
const shortFitText = (end, unit) => `${end.fit === "over" ? "Over" : "Inside"} Ø${lengthText(end.measured, unit)}`;

/** The radii of the measured hose or port around or inside of a collar */
function hoseRadii(end) {
  const radius = end.measured / 2;
  return end.fit === "over" ? [radius - HOSE_WALL, radius] : [radius, radius + HOSE_WALL];
}

/** A cutaway through the axis with end A at the bottom, in the units of the form */
export function drawDiagram(host, shape, unit, room) {
  if (shape.kind === "rings") return drawRings(host, shape, unit, room);
  const { a, b, height, outside, inside, slope, isSteep, isTurned, transition } = shape;
  const isNarrow = room.width < 460;
  const left = isNarrow ? 86 : 92;
  const right = isNarrow ? 119 : 168;
  const widest = 2 * Math.max(shape.width / 2, hoseRadii(a)[1], hoseRadii(b)[1]);
  const pads = 2 * (ROWS.outer + ROWS.pad);
  const scale = Math.min((room.width - left - right) / widest, (room.height - pads) / height);
  const tall = height * scale;
  // a flat adapter leaves less room beside it than the labels take
  const spread = Math.max(0, (LEAST_MIDDLE - tall) / 2);
  const total = Math.ceil(tall + pads + 2 * spread);
  const top = ROWS.outer + ROWS.pad + spread;
  const axis = left + (room.width - left - right) / 2;
  const x = (radius) => axis + radius * scale;
  const y = (z) => top + (height - z) * scale;
  const column = room.width - right + (isNarrow ? 13 : 14);

  const svg = element("svg", {
    width: room.width, height: total, viewBox: `0 0 ${room.width} ${total}`, role: "img",
    "aria-label": `Cutaway of the adapter. End A: ${fitText(a, unit)}, ID ${lengthText(a.innerDiameter, unit)}, OD ${lengthText(a.outerDiameter, unit)}. `
      + `End B: ${fitText(b, unit)}, ID ${lengthText(b.innerDiameter, unit)}, OD ${lengthText(b.outerDiameter, unit)}. Height ${lengthText(height, unit)}.`,
  });
  svg.innerHTML = HATCH;
  const add = (name, attributes, text) => svg.append(element(name, attributes, text));
  const line = (name, from, to) => add("line", { class: name, x1: from[0], y1: from[1], x2: to[0], y2: to[1] });

  add("polygon", { class: "bore", points: points([...inside.map(([r, z]) => [x(-r), y(z)]), ...inside.toReversed().map(([r, z]) => [x(r), y(z)])]) });
  for (const [r, z] of inside) line("behind", [x(-r), y(z)], [x(r), y(z)]);

  for (const [end, mouth, way] of [[a, 0, 1], [b, height, -1]]) {
    const [inner, outer] = hoseRadii(end).map((radius) => radius * scale);
    const from = y(mouth) + way * HOSE_PAST_MOUTH;
    const to = y(mouth + way * end.seat.depth);
    for (const side of [-1, 1]) {
      const [near, far] = [axis + side * inner, axis + side * outer];
      add("polygon", { class: "hose-fill", points: points([[near, from], [near, to], [far, to], [far, from]]) });
      add("polyline", { class: "hose-line", points: points([[near, from], [near, to], [far, to], [far, from]]) });
    }
  }
  for (const side of [-1, 1]) {
    add("polygon", { class: "wall", "data-side": side === 1 ? "right" : "left", points: points([...outside, ...inside.toReversed()].map(([r, z]) => [x(side * r), y(z)])) });
  }
  line("axis", [axis, y(height) - 8], [axis, y(0) + 8]);

  for (const [key, end, mouth, way] of [["a", a, y(0), 1], ["b", b, y(height), -1]]) {
    const own = element("g", { "data-end": key });
    const put = (name, attributes, text) => own.append(element(name, attributes, text));
    const rows = [
      ["inner", `ID ${lengthText(end.innerDiameter, unit)}`, end.innerDiameter / 2, end.fit === "over"],
      ["outer", `OD ${lengthText(end.outerDiameter, unit)}`, end.outerDiameter / 2, end.fit === "inside"],
    ];
    for (const [row, words, radius, isFit] of rows) {
      const at = mouth + way * (ROWS[row] + spread);
      const [from, to] = [x(-radius), x(radius)];
      for (const edge of [from, to]) put("line", { class: "rule soft", x1: edge, x2: edge, y1: mouth + way * 3, y2: at + way * 3 });
      put("line", { class: "rule", x1: from, x2: to, y1: at, y2: at });
      put("line", { class: "rule soft", x1: to, x2: column - 5, y1: at, y2: at });
      // on a narrow bore the arrows point in from outside
      const arrow = to - from < 18 ? -7 : 7;
      put("path", { class: "arrow", d: `M${from} ${at}l${arrow} -3v6zM${to} ${at}l${-arrow} -3v6z` });
      put("text", { class: isFit ? "size is-fit" : "size", "data-size": row, x: column, y: at }, words);
    }
    put("text", { class: "fit", x: column, y: mouth + way * (ROWS.fit + spread) }, (isNarrow ? shortFitText : fitText)(end, unit));
    const isDown = (key === "b") === isTurned;
    const labels = [["end", `End ${key.toUpperCase()}${end.taper ? ` · ${end.taper}°` : ""}`]];
    if (end.taper) {
      labels.push(["fit", end.seat.kind === "full" ? "Full depth" : `Seats ${lengthText(end.seat.depth, unit)}`]);
    }
    if (isDown) labels.push(["note", "faces the bed"]);
    const nameAt = mouth + way * (ROWS.inner + spread);
    labels.forEach(([style, label], index) => {
      put("text", { class: style, x: 0, y: nameAt + (index - (labels.length - 1) / 2) * ROW }, label);
    });
    svg.append(own);
  }

  const tallAt = left - 13;
  line("rule", [tallAt, y(0)], [tallAt, y(height)]);
  for (const z of [0, height]) line("rule", [tallAt - 4, y(z)], [tallAt + 4, y(z)]);
  add("text", { class: "size tall", x: tallAt - 7, y: y(height / 2) }, lengthText(height, unit));

  drawSlope({ add, line, x, y, shape });
  const middle = Math.min(y(0) + spread - ROWS.fit - 1.75 * ROW, Math.max(y(height) - spread + ROWS.fit + 1.75 * ROW, y(shape.foot + transition / 2)));
  add("text", { class: `slope${isSteep ? " is-steep" : ""}`, x: column, y: middle - ROW / 2 }, `${Math.round(slope * 10) / 10}° slope`);
  add("text", { class: "size", x: column, y: middle + ROW / 2 }, `${lengthText(transition, unit)} long`);
  host.replaceChildren(svg);
}

/** An upright line at the wide end of the slope, with an arc to the slope itself */
function drawSlope({ add, line, x, y, shape }) {
  const { a, b, slope, isSteep, outside } = shape;
  const at = outside.findIndex(([radius, z], own) => own > 0 && outside[own + 1] && radius === a.root && outside[own + 1][0] === b.root && z >= a.collar);
  const [low, high] = [outside[at], outside[at + 1]];
  if (!low || !high || slope < 6) return;
  const isUp = low[0] > high[0];
  const [wide, narrow] = isUp ? [low, high] : [high, low];
  const from = [x(wide[0]), y(wide[1])];
  const to = [from[0], y(narrow[1])];
  const radius = Math.min(26, Math.abs(to[1] - from[1]) * 0.75);
  if (radius < 9) return;
  line("upright", from, to);
  const way = isUp ? -1 : 1;
  const turn = (slope * Math.PI) / 180;
  add("path", {
    class: `arc${isSteep ? " is-steep" : ""}`,
    d: `M${from[0]} ${from[1] + way * radius}A${radius} ${radius} 0 0 ${isUp ? 0 : 1} ${from[0] - radius * Math.sin(turn)} ${from[1] + way * radius * Math.cos(turn)}`,
  });
}

function drawRings(host, shape, unit, room) {
  const height = Math.max(296, room.height);
  const svg = element("svg", {
    width: room.width, height, viewBox: `0 0 ${room.width} ${height}`, role: "img",
    "aria-label": `Fit-test ring wall sections, ${lengthText(shape.height, unit)} tall. Count the bands to match the clearances.`,
  });
  svg.innerHTML = HATCH;
  const row = height / 2;
  const scale = (row - 96) / shape.height;
  const add = (name, attributes, words) => svg.append(element(name, attributes, words));
  add("line", { class: "rule soft", x1: 0, x2: room.width, y1: row, y2: row });
  for (const [index, key] of ["a", "b"].entries()) {
    const end = shape[key];
    const rings = shape.rings.filter((ring) => ring.key === key);
    const top = row * index;
    const taper = end.taper ? ` · ${end.taper}°` : "";
    add("text", { class: "end", x: 0, y: top + 14 }, `End ${key.toUpperCase()} · ${shortFitText(end, unit)}${taper}`);
    add("text", { class: "note", x: room.width, y: top + 14, "text-anchor": "end" }, end.fit === "over" ? "Bands outside" : "Bands inside");
    rings.forEach((ring, at) => {
      const x = room.width * (at + 0.5) / rings.length;
      const wall = [...ring.outside, ...ring.inside.toReversed()];
      const radii = wall.map(([radius]) => radius);
      const center = (Math.max(...radii) + Math.min(...radii)) / 2;
      const outline = wall.map(([r, z]) => [x + (r - center) * scale, top + 32 + z * scale]);
      add("polygon", { class: "wall", "data-ring": ring.name, points: points(outline) });
      const label = (offset, style, words) => add("text", { class: style, x, y: top + row - offset, "text-anchor": "middle" }, words);
      label(48, "band", `${ring.bands} ${ring.bands === 1 ? "band" : "bands"} · ${ring.variant}`);
      label(30, "size is-fit", `${end.fit === "over" ? "ID" : "OD"} ${lengthText(ring.diameter, unit)}`);
      label(13, "note", `${lengthText(ring.clearance, unit)} clearance`);
    });
  }
  host.replaceChildren(svg);
}
