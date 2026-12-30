import { isLocked } from "./arrangement.js";
import { measure, units } from "./config.js";
import { binSpace, cutRange, isOver, partTitle, spotsOf, traySpace, tryLayout } from "./layout.js";

/* Changes to a layout by hand. Each one takes the board on screen and gives
 *   { ok: true, arrangement, spot, others, text }   what it would make, with the `others` that it moves as well
 *   { ok: false, text }                             why it does not work, or no text if nothing would change
 * Nothing overlaps, leaves its tray or gets smaller than its object, because every result comes from the layout itself */

const refused = (text) => ({ ok: false, text });
const NO_CHANGE = refused("");
const NO_ROOM = refused("No room there.");

/** The layout on screen, ready to edit. It needs a plan of the same config */
export function boardOf(config, plan) {
  const isGrid = config.mode === "grid";
  const trays = isGrid ? [] : [...plan.parts, ...plan.skipped].sort((a, b) => a.front - b.front || a.left - b.left);
  const spots = spotsOf({ mode: config.mode, parts: [...plan.parts, ...plan.skipped], conflicts: plan.conflicts });
  // an object that is too large for now gets its spots back when it is not
  const shown = new Set(spots.map((spot) => spot.object.index));
  return {
    config,
    isGrid,
    trays,
    spots,
    waiting: (config.arrangement?.spots ?? []).filter((spot) => !shown.has(spot.object)),
    cuts: plan.cuts,
    space: isGrid ? binSpace(config) : traySpace(config, trays),
    step: isGrid ? 1 : units(1),
    homeless: homelessIn(plan.unplaced, spots),
  };
}

/** How many objects have no place, with the ones of a stuck bin */
function homelessIn(unplaced, spots) {
  return spots.filter((spot) => !spot.hasRoom).reduce((sum, { count }) => sum + count, unplaced);
}

const keyOf = ({ object, x, y, w, d }) => [object.index, x, y, w, d].join();
export const isSameSpot = (a, b) => a.object.index === b.object.index && a.x === b.x && a.y === b.y;

function asKept({ isGrid }, { object, count, x, y, keeps, asked }) {
  return { object: object.index, count, x, y, isTurned: asked.isTurned, keeps, size: isGrid || keeps === "size" ? asked.size : null };
}

/** Placing something by hand locks it, which nobody asked for in words */
function lockWords(changes) {
  const isNew = [...changes].some(([before, after]) => !isLocked(before) && isLocked(after) && keyOf(before) !== keyOf(after));
  if (!isNew) return "";
  return changes.size > 1 ? " Both locked." : " Now locked.";
}

/** The board with some spots or cuts changed, unless that leaves more objects without a place */
function attempt(board, changes, text, { cuts = board.cuts, mostHomeless = board.homeless } = {}) {
  const { config, spots, waiting } = board;
  const kept = (all) => [...all.map((spot) => asKept(board, spot)), ...waiting];
  const made = tryLayout({ ...config, arrangement: { cuts, spots: kept(spots.map((spot) => changes.get(spot) ?? spot)) } });
  if (homelessIn(made.unplaced, made.spots) > mostHomeless) return NO_ROOM;
  const placed = [...changes.values()].map((asked) => made.spots.find((spot) => isSameSpot(spot, asked)));
  if ([...changes.values()].some((asked, at) => isLocked(asked) && !placed[at]?.hasRoom)) return NO_ROOM;
  const before = new Set([...spots, ...changes.values()].map(keyOf));
  const others = made.spots.filter((spot) => !before.has(keyOf(spot)) && !placed.includes(spot));
  const done = text + lockWords(changes);
  return {
    ok: true,
    arrangement: { cuts: made.cuts, spots: kept(made.spots) },
    spot: placed[0] ?? null,
    others: [...placed.slice(1), ...others],
    text: others.length > 0 ? `${done} ${others.length} other ${others.length === 1 ? "compartment" : "compartments"} moved to make room.` : done,
  };
}

/** The arrangement, or null if the automatic layout is the same and nothing is locked */
export function simplest(config, arrangement) {
  if (!arrangement || arrangement.spots.some(isLocked)) return arrangement;
  const [own, auto] = [arrangement, null].map((given) => tryLayout({ ...config, arrangement: given }));
  const inWords = ({ cuts, spots }) => JSON.stringify([cuts, spots.map(keyOf).sort()]);
  return inWords(own) === inWords(auto) ? null : arrangement;
}

/* ---- where a box can go */

const withGap = (box, gap) => ({ ...box, w: box.w + gap, d: box.d + gap });
const meets = ({ space }, a, b) => isOver(withGap(a, space.gap), withGap(b, space.gap));
const isClear = (board, box, ignored) => board.space.inRoom(box) !== null
  && board.spots.every((other) => ignored.includes(other) || !meets(board, box, other));
const locked = (spot) => ({ ...spot, keeps: spot.keeps === "size" ? "size" : "spot" });

/** The saved size in the orientation of `spot`, or null if it follows its object */
function savedSizeOf(spot) {
  if (spot.keeps !== "size" || !spot.asked.size) return null;
  return spot.asked.isTurned === spot.isTurned ? spot.asked.size : { w: spot.asked.size.d, d: spot.asked.size.w };
}

/** A spot in another box. Only a new size or a turn replaces what somebody asked for before */
function inBox(spot, box) {
  const next = { ...spot, ...box };
  const isSameShape = next.w === spot.w && next.d === spot.d && next.isTurned === spot.isTurned;
  if (isSameShape) return next;
  const isTurn = next.w === spot.d && next.d === spot.w && next.isTurned !== spot.isTurned;
  const saved = isTurn ? savedSizeOf(spot) : null;
  const size = saved ? { w: saved.d, d: saved.w } : { w: next.w, d: next.d };
  return { ...next, asked: { isTurned: next.isTurned, size } };
}

const hasPoint = (box, { x, y }) => x >= box.x && x <= box.x + box.w && y >= box.y && y <= box.y + box.d;
export const spotAt = (board, point) => board.spots.find((spot) => hasPoint(spot, point)) ?? null;

/** The tray under a point. A bin has the whole grid */
function roomAt({ space, trays }, { x, y }) {
  if (trays.length === 0) return hasPoint(space.rooms[0], { x, y }) ? 0 : -1;
  return trays.findIndex((tray) => hasPoint({ x: tray.left, y: tray.front, w: tray.width, d: tray.depth }, { x, y }));
}

/** The first and the last place of a box along both sides of a room, or null if it is too large */
function bounds({ space }, at, { w, d }) {
  const room = space.rooms[at];
  const [x, y] = [room.x + room.w - space.gap - w, room.y + room.d - space.gap - d];
  return x < room.x || y < room.y ? null : { x: [room.x, x], y: [room.y, y] };
}

const within = (value, [least, most]) => Math.min(most, Math.max(least, value));
/** The nearest place on a whole step, for what comes from a pointer */
const onStep = ({ step }, value, range) => within(Math.round(value / step) * step, range);

/** Places along one side where a box lines up with a wall or with another compartment */
function linesFor(board, at, side, size, ignored, [least, most]) {
  if (board.isGrid) return Array.from({ length: most - least + 1 }, (_, i) => least + i);
  const { gap } = board.space;
  const length = side === "x" ? "w" : "d";
  const others = board.spots.filter((other) => !ignored.includes(other) && board.space.inRoom(other)?.at === at);
  const lines = others.flatMap((other) => [
    other[side] - gap - size[length], other[side] + other[length] + gap, other[side], other[side] + other[length] - size[length],
  ]);
  return [...new Set([least, most, ...lines])].filter((line) => line >= least && line <= most);
}

function nearestClear(board, at, size, wanted, ignored, reach = Infinity) {
  const room = bounds(board, at, size);
  if (!room) return null;
  const near = (side) => [...linesFor(board, at, side, size, ignored, room[side]), onStep(board, wanted[side], room[side])]
    .filter((line) => Math.abs(line - wanted[side]) <= reach);
  const ys = near("y");
  return near("x").flatMap((x) => ys.map((y) => ({ x, y, far: Math.hypot(x - wanted.x, y - wanted.y) })))
    .filter(({ far }) => far <= reach)
    .sort((a, b) => a.far - b.far || a.y - b.y || a.x - b.x)
    .map(({ x, y }) => ({ ...size, x, y }))
    .find((box) => isClear(board, box, ignored)) ?? null;
}

function snapped(board, at, size, wanted, ignored, snap) {
  const room = bounds(board, at, size);
  if (!room) return null;
  const along = (side) => {
    const own = onStep(board, wanted[side], room[side]);
    const line = linesFor(board, at, side, size, ignored, room[side])
      .reduce((best, each) => (Math.abs(each - wanted[side]) < Math.abs(best - wanted[side]) ? each : best), Infinity);
    return Math.abs(line - wanted[side]) <= snap ? line : own;
  };
  return { ...size, x: along("x"), y: along("y") };
}

/** At a box that others are in the way of. The ones that are not locked find another place */
function makeRoom(board, spot, box, text) {
  const isBlocked = board.space.inRoom(box) === null || board.spots.some((other) => other !== spot && isLocked(other) && meets(board, box, other));
  return isBlocked ? NO_ROOM : attempt(board, new Map([[spot, locked(inBox(spot, box))]]), text);
}

const move = (board, spot, box, text = "Moved.") => (box.x === spot.x && box.y === spot.y && box.w === spot.w && box.d === spot.d
  ? NO_CHANGE
  : attempt(board, new Map([[spot, locked(inBox(spot, box))]]), text));

const firstOf = (choices, run) => {
  for (const choice of choices) {
    const made = run(choice);
    if (made.ok) return made;
  }
  return NO_ROOM;
};

/* ---- the changes */

const isSquare = ({ length, width }) => length === width;
export const canRotate = ({ object, w, d }) => w !== d && (object.canTurn || isSquare(object));
const rotated = (spot) => ({ w: spot.d, d: spot.w, isTurned: isSquare(spot.object) ? spot.isTurned : !spot.isTurned });
const waysToLie = (spot) => [{ w: spot.w, d: spot.d, isTurned: spot.isTurned }, ...(canRotate(spot) ? [rotated(spot)] : [])];

function cornersOf(area, { w, d }) {
  const xs = [area.x, area.x + area.w - w];
  const ys = [area.y, area.y + area.d - d];
  return ys.flatMap((y) => xs.map((x) => ({ x, y })));
}

/** Two compartments trade places, and turn or push others only if there is no simpler way */
export function swap(board, spot, other) {
  const area = {
    x: Math.min(spot.x, other.x),
    y: Math.min(spot.y, other.y),
    w: Math.max(spot.x + spot.w, other.x + other.w) - Math.min(spot.x, other.x),
    d: Math.max(spot.y + spot.d, other.y + other.d) - Math.min(spot.y, other.y),
  };
  const boxesFor = (own, goal) => waysToLie(own).flatMap((size, turns) =>
    [goal, area].flatMap((place) => cornersOf(place, size)).map((corner) => ({ ...size, ...corner, turns })));
  const pairs = boxesFor(spot, other).flatMap((a) => boxesFor(other, spot).map((b) => [a, b]))
    .filter(([a, b]) => !meets(board, a, b) && (a.x !== spot.x || a.y !== spot.y) && (b.x !== other.x || b.y !== other.y))
    .sort(([a, b], [c, d]) => (a.turns + b.turns) - (c.turns + d.turns));
  const trade = ([{ turns: _, ...a }, { turns: __, ...b }]) =>
    attempt(board, new Map([[spot, locked(inBox(spot, a))], [other, locked(inBox(other, b))]]), `Swapped with ${other.object.name}.`);
  const both = [spot, other];
  const clean = pairs.find(([a, b]) => isClear(board, a, both) && isClear(board, b, both));
  if (clean) return trade(clean);
  const others = board.spots.filter((own) => !both.includes(own) && isLocked(own));
  const pushing = pairs.filter((pair) => pair.every((box) => board.space.inRoom(box) && !others.some((own) => meets(board, box, own))));
  return firstOf(pushing.slice(0, 12), trade);
}

/** Lets go of a spot with its corner at `wanted` and the pointer at `point` */
export function drop(board, spot, wanted, point, { snap, reach }) {
  const at = roomAt(board, point);
  if (at < 0) return refused(board.isGrid ? "That is outside of the grid." : "That is outside of the trays.");
  const over = board.spots.find((other) => other !== spot && hasPoint(other, point));
  if (over) {
    const made = swap(board, spot, over);
    if (made.ok) return made;
  }
  const size = { w: spot.w, d: spot.d };
  const box = snapped(board, at, size, wanted, [spot], snap);
  if (!box) return refused("Too large for this tray.");
  if (isClear(board, box, [spot])) return move(board, spot, box);
  const near = over ? null : nearestClear(board, at, size, wanted, [spot], reach);
  return near ? move(board, spot, near) : makeRoom(board, spot, box, "Moved.");
}

/** One step with a key. Into a neighbor it trades places */
export function nudge(board, spot, { x, y }, steps, { maySwap }) {
  const side = SIDES[x > 0 ? "right" : x < 0 ? "left" : y > 0 ? "back" : "front"];
  const free = spot.hasRoom ? Math.abs(limitOf(board, spot, side) - edgeOfSide(spot, side)) : Infinity;
  if (free > 0) return move(board, spot, { ...sizeOf(spot), x: spot.x, y: spot.y, [side.axis]: spot[side.axis] + side.way * Math.min(free, steps * board.step) });
  if (!maySwap) return NO_CHANGE;
  const ahead = { ...spot, [side.axis]: spot[side.axis] + side.way * board.step };
  const next = board.spots.filter((other) => other !== spot && meets(board, ahead, other));
  return next.length === 0 ? NO_ROOM : firstOf(next, (other) => swap(board, spot, other));
}

export function rotate(board, spot) {
  const size = rotated(spot);
  const at = spot.hasRoom ? board.space.inRoom(spot).at : 0;
  const text = "Rotated.";
  const corners = cornersOf(spot, size).map((corner) => ({ ...size, ...corner }));
  const clear = corners.find((box) => isClear(board, box, [spot])) ?? nearestClear(board, at, size, spot, [spot]);
  if (clear) return move(board, spot, clear, text);
  const room = bounds(board, at, size);
  if (!room) return refused("Too large to turn in this tray.");
  const made = firstOf(corners, (box) => makeRoom(board, spot, { ...box, x: within(box.x, room.x), y: within(box.y, room.y) }, text));
  return made.ok ? made : refused("No room to turn it here.");
}

/** An unlock always works, even if the design does not fit */
export function setLock(board, spot, isOn) {
  return isOn
    ? attempt(board, new Map([[spot, locked(spot)]]), "Locked. It stays here when other things change.")
    : attempt(board, new Map([[spot, { ...spot, keeps: "nothing" }]]), "Unlocked.", { mostHomeless: Infinity });
}

/** The trays that a compartment can move to, with the empty ones that do not print */
export function trayChoices({ trays }) {
  const columns = [...new Set(trays.map((tray) => tray.left))];
  const rows = [...new Set(trays.map((tray) => tray.front))];
  const place = (tray) => [columns.length > 1 && `column ${columns.indexOf(tray.left) + 1}`, rows.length > 1 && `row ${rows.indexOf(tray.front) + 1}`]
    .filter(Boolean).join(", ");
  return trays.map((tray, at) => ({ at, text: tray.name ? partTitle(tray.name) : `Empty tray, ${place(tray)}` }));
}
export const trayOf = (board, spot) => (spot.hasRoom ? board.space.inRoom(spot).at : -1);

export function moveToTray(board, spot, at) {
  const text = `Moved to ${trayChoices(board)[at].text}.`;
  const room = board.space.rooms[at];
  const ways = waysToLie(spot);
  const clear = ways.map((size) => nearestClear(board, at, size, room, [spot])).find(Boolean);
  if (clear) return move(board, spot, clear, text);
  const tries = ways.flatMap((size) => {
    const own = bounds(board, at, size);
    if (!own) return [];
    const ys = linesFor(board, at, "y", size, [spot], own.y);
    return linesFor(board, at, "x", size, [spot], own.x).flatMap((x) => ys.map((y) => ({ ...size, x, y })));
  });
  if (tries.length === 0) return refused("Too large for that tray.");
  const spread = Math.max(1, Math.floor(tries.length / 16));
  const made = firstOf(tries.filter((_, i) => i % spread === 0), (box) => makeRoom(board, spot, box, text));
  return made.ok ? made : refused("No room in that tray.");
}

/* ---- sizes */

const sizeOf = ({ w, d }) => ({ w, d });
export const SIDES = {
  left: { axis: "x", length: "w", cross: "y", crossLength: "d", way: -1 },
  right: { axis: "x", length: "w", cross: "y", crossLength: "d", way: 1 },
  front: { axis: "y", length: "d", cross: "x", crossLength: "w", way: -1 },
  back: { axis: "y", length: "d", cross: "x", crossLength: "w", way: 1 },
};

/** How far one side can go before it meets a wall or a neighbor */
function limitOf(board, spot, { axis, length, cross, crossLength, way }) {
  const { rooms, gap, inRoom } = board.space;
  const room = rooms[inRoom(spot).at];
  const beside = board.spots.filter((other) => other !== spot
    && other[cross] < spot[cross] + spot[crossLength] + gap && spot[cross] < other[cross] + other[crossLength] + gap);
  return way > 0
    ? Math.min(room[axis] + room[length] - gap, ...beside.filter((other) => other[axis] >= spot[axis] + spot[length]).map((other) => other[axis] - gap))
    : Math.max(room[axis], ...beside.filter((other) => other[axis] < spot[axis]).map((other) => other[axis] + other[length] + gap));
}

const holds = ({ space }, spot, size) => space.holds(spot.object, { ...spot, size });

/** The smallest and the largest that one side of a compartment can be where it is */
export function sizeRange(board, spot, length) {
  const [before, after] = Object.values(SIDES).filter((side) => side.length === length).map((side) => limitOf(board, spot, side));
  const isSound = (value) => holds(board, spot, { ...sizeOf(spot), [length]: value });
  if (!board.isGrid) return { min: board.space.boxAt(spot.object, { ...spot, keeps: "spot", size: null }).box[length], max: after - before };
  const sound = Array.from({ length: after - before }, (_, i) => i + 1).filter(isSound);
  return { min: Math.min(spot[length], ...sound), max: Math.max(spot[length], ...sound) };
}

function resized(board, spot, box, length) {
  if (box[length] === spot[length]) return NO_CHANGE;
  const size = { ...((!board.isGrid && savedSizeOf(spot)) || sizeOf(spot)), [length]: box[length] };
  const { box: fitted } = board.space.boxAt(spot.object, { ...spot, keeps: "spot", size });
  const keeps = fitted.w === size.w && fitted.d === size.d ? "spot" : "size";
  const { size: textOf, number } = measure(board.config.unit);
  const text = board.isGrid ? `${box.w} × ${box.d} units.` : `${textOf(box.w, box.d)}.`;
  const next = { ...spot, ...box, keeps, asked: { isTurned: spot.isTurned, size } };
  const made = attempt(board, new Map([[spot, next]]), text);
  return made.ok || board.isGrid ? made : refused(`No room for ${number(box[length])}.`);
}

/** Where one side of a compartment is */
export const edgeOfSide = (spot, { axis, length, way }) => (way > 0 ? spot[axis] + spot[length] : spot[axis]);

/** Pulls one side of a compartment to `to`, as far as it can go. It snaps only to what lies ahead */
export function pullSide(board, spot, name, to, { snap }) {
  const side = SIDES[name];
  const { axis, length, way } = side;
  const from = edgeOfSide(spot, side);
  if (to === from) return NO_CHANGE;
  const range = sizeRange(board, spot, length);
  const limit = limitOf(board, spot, side);
  const [start, end] = [spot[axis], spot[axis] + spot[length]];
  const still = way > 0 ? start : end;
  const least = still + way * range.min;
  const goal = [limit, least].find((edge) => (edge - from) * (to - from) > 0 && Math.abs(edge - to) <= snap) ?? still + way * Math.round(((to - still) * way) / board.step) * board.step;
  const [near, far] = [least, still + way * Math.min(range.max, Math.abs(limit - still))].sort((a, b) => a - b);
  let edge = within(goal, [near, far]);
  while (board.isGrid && edge !== least && !holds(board, spot, { ...sizeOf(spot), [length]: Math.abs(edge - still) })) edge -= way;
  const value = Math.abs(edge - still);
  return resized(board, spot, { ...sizeOf(spot), x: spot.x, y: spot.y, [length]: value, [axis]: way > 0 ? start : edge }, length);
}

/** One side as somebody typed it. It grows to the right and back first, and then the other way */
export function setSize(board, spot, length, wanted) {
  const range = sizeRange(board, spot, length);
  const value = within(wanted, [range.min, range.max]);
  const side = SIDES[length === "w" ? "right" : "back"];
  const far = limitOf(board, spot, side);
  const start = Math.min(spot[side.axis], far - value);
  const made = resized(board, spot, { ...sizeOf(spot), x: spot.x, y: spot.y, [length]: value, [side.axis]: start }, length);
  if (value === wanted) return made;
  const words = board.isGrid ? String(value) : measure(board.config.unit).length(value);
  const text = wanted < value ? `${words} is the smallest that holds it.` : `${words} is the most that fits here.`;
  return { ...made, text };
}

/* ---- the cuts between trays */

export const cutsOn = ({ cuts }) => (cuts ? ["x", "y"].flatMap((axis) => cuts[axis].map((edge, at) => ({ axis, at, edge }))) : []);
export const rangeOfCut = (board, { axis, at }) => cutRange({ cuts: board.cuts, axis, at, spots: board.spots }, board.config);

export function moveCut(board, { axis, at }, to) {
  const { now, min, max } = rangeOfCut(board, { axis, at });
  const edge = to === now ? now : onStep(board, to, [min, max]);
  if (edge === now) return NO_CHANGE;
  const cuts = { ...board.cuts, [axis]: board.cuts[axis].with(at, edge) };
  const made = attempt(board, new Map(), "Split moved.", { cuts });
  return made.ok && made.arrangement.cuts[axis][at] !== edge ? NO_ROOM : made;
}
