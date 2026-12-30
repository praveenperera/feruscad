import { isLocked, wantedSpots } from "./arrangement.js";
import { LIMITS, measure, units } from "./config.js";

/** Free on each side, so the organizer can go into the drawer */
export const DRAWER_GAP = units(0.5);
/** Between two trays that lie side by side */
export const TRAY_GAP = units(0.5);
export const GRID_PITCH = units(42);
export const GRID_GAP = units(0.5);
export const GRID_HEIGHT_STEP = units(7);

const LARGEST_CORNER = units(3);
const SMALLEST_SPARE = units(10);
const SMALLEST_TRAY = units(40);
const MOST_SPARES = 40;

export const isInside = (a, b) =>
  a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.d <= b.y + b.d;
export const isOver = (a, b) =>
  a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.d && b.y < a.y + a.d;
const area = (rect) => rect.w * rect.d;
const fitsRoom = (rect, room) => rect.w <= room.w && rect.d <= room.d;
const turned = ({ w, d }) => ({ w: d, d: w });

/* ---- packing of rectangles. The free room is the list of all largest free rectangles, which may overlap */

function takeRoom(free, taken) {
  const next = [];
  for (const room of free) {
    if (!isOver(room, taken)) {
      next.push(room);
      continue;
    }
    const right = room.x + room.w;
    const back = room.y + room.d;
    if (taken.x > room.x) next.push({ ...room, w: taken.x - room.x });
    if (taken.x + taken.w < right) next.push({ ...room, x: taken.x + taken.w, w: right - taken.x - taken.w });
    if (taken.y > room.y) next.push({ ...room, d: taken.y - room.y });
    if (taken.y + taken.d < back) next.push({ ...room, y: taken.y + taken.d, d: back - taken.y - taken.d });
  }
  return next.filter((room, i) =>
    !next.some((other, j) => i !== j && isInside(room, other) && (j < i || !isInside(other, room))));
}

const ORDERS = [
  (a, b) => b.size.area - a.size.area,
  (a, b) => b.size.long - a.size.long || b.size.area - a.size.area,
  (a, b) => b.size.short - a.size.short || b.size.area - a.size.area,
];

const SCORES = [
  (room, shape) => [room.y, room.x],
  (room, shape) => [room.x, room.y],
  (room, shape) => [Math.min(room.w - shape.w, room.d - shape.d), Math.max(room.w - shape.w, room.d - shape.d)],
  (room, shape) => [area(room) - area(shape), Math.min(room.w - shape.w, room.d - shape.d)],
];

const isLess = (a, b) => {
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return a[i] < b[i];
  }
  return false;
};

/** Places as many pieces as it can beside what each room has `taken`. Each piece has one or more shapes, and takes the best one */
function pack(rooms, pieces, order, score) {
  const free = rooms.map(({ w, d, taken }) => taken.reduce(takeRoom, [{ x: 0, y: 0, w, d }]));
  const placed = [];
  const left = [];
  for (const piece of pieces.toSorted(order)) {
    let best = null;
    for (let at = 0; at < free.length; at += 1) {
      for (const room of free[at]) {
        for (const shape of piece.shapes) {
          if (!fitsRoom(shape, room)) continue;
          const rank = [shape.waste, at, ...score(room, shape)];
          if (!best || isLess(rank, best.rank)) best = { rank, at, room, shape };
        }
      }
    }
    if (!best) {
      left.push(piece);
      continue;
    }
    const spot = { x: best.room.x, y: best.room.y, w: best.shape.w, d: best.shape.d };
    free[best.at] = takeRoom(free[best.at], spot);
    placed.push({ ...spot, at: best.at, piece, shape: best.shape });
  }
  return { placed, left, free };
}

const missing = (packed) => packed.left.reduce((sum, piece) => sum + piece.count, 0);
const largestFree = (packed) => Math.max(0, ...packed.free.flat().map(area));

function bestPack(rooms, pieces, { isQuick = false } = {}) {
  let best = null;
  for (const order of isQuick ? ORDERS.slice(0, 2) : ORDERS) {
    for (const score of isQuick ? SCORES.slice(0, 1) : SCORES) {
      const packed = pack(rooms, pieces, order, score);
      const rank = [missing(packed), -largestFree(packed)];
      if (!best || isLess(rank, best.rank)) best = { rank, packed };
    }
  }
  return best.packed;
}

/* ---- objects as pieces: a block of equal slots, or one bin with equal slots */

function splitCount(count, chunks) {
  const each = Math.floor(count / chunks);
  const extra = count % chunks;
  return Array.from({ length: chunks }, (_, i) => each + (i < extra ? 1 : 0));
}

function asPiece(object, count, shapes) {
  const first = shapes[0];
  const size = { area: area(first), long: Math.max(first.w, first.d), short: Math.min(first.w, first.d) };
  return { object, count, shapes, size };
}

const pocketOf = (object, clearance) => ({ w: object.length + clearance, d: object.width + clearance });

function pocketTurns(object, clearance) {
  const pocket = { ...pocketOf(object, clearance), isTurned: false };
  return object.canTurn && pocket.w !== pocket.d ? [pocket, { ...turned(pocket), isTurned: true }] : [pocket];
}

/** Blocks of slots with a divider between them. The sizes include one divider on the far sides */
function blockShapes(object, count, { wall, clearance }) {
  const shapes = [];
  for (const pocket of pocketTurns(object, clearance)) {
    for (let cols = 1; cols <= count; cols += 1) {
      const rows = Math.ceil(count / cols);
      if (Math.ceil(count / rows) !== cols) continue;
      const w = cols * (pocket.w + wall);
      const d = rows * (pocket.d + wall);
      shapes.push({ w, d, cols, rows, cell: pocket, isTurned: pocket.isTurned, waste: cols * rows - count });
    }
  }
  return shapes.sort((a, b) => a.waste - b.waste);
}

const outerOf = (cells) => cells * GRID_PITCH - GRID_GAP;
const cellsWithin = (length) => Math.max(0, Math.floor((length + GRID_GAP) / GRID_PITCH));

/** The equal slots that a bin of whole grid cells can hold, or null if they do not fit */
function slotsInBin(cells, pocket, count, wall) {
  const inner = { w: outerOf(cells.w) - wall, d: outerOf(cells.d) - wall };
  const most = { cols: Math.floor(inner.w / (pocket.w + wall)), rows: Math.floor(inner.d / (pocket.d + wall)) };
  if (most.cols * most.rows < count) return null;
  let best = null;
  for (let cols = 1; cols <= Math.min(most.cols, count); cols += 1) {
    const rows = Math.ceil(count / cols);
    if (rows > most.rows) continue;
    const cell = { w: Math.floor(inner.w / cols) - wall, d: Math.floor(inner.d / rows) - wall };
    const rank = [cols * rows - count, Math.abs(cell.w / pocket.w - cell.d / pocket.d)];
    if (!best || isLess(rank, best.rank)) best = { rank, cols, rows, cell };
  }
  return best;
}

/** Bins with the fewest grid cells that hold all of the slots. `w` and `d` count cells */
function binShapes(object, count, { wall, clearance }, grid) {
  let shapes = [];
  for (let w = 1; w <= grid.w; w += 1) {
    for (let d = 1; d <= grid.d; d += 1) {
      if (!grid.canPrint({ w, d })) continue;
      if (shapes.length > 0 && w * d > area(shapes[0])) continue;
      for (const pocket of pocketTurns(object, clearance)) {
        const slots = slotsInBin({ w, d }, pocket, count, wall);
        if (!slots) continue;
        if (shapes.length > 0 && w * d < area(shapes[0])) shapes = [];
        shapes.push({ w, d, cols: slots.cols, rows: slots.rows, cell: slots.cell, isTurned: pocket.isTurned, waste: slots.cols * slots.rows - count });
      }
    }
  }
  return shapes.sort((a, b) => a.waste - b.waste);
}

const SPLITS = [1, 2, 4, Infinity];

/** Splits the slots of each object into blocks that fit in some room, and more blocks at each level */
function piecesAt(level, wanted, shapesOf, rooms) {
  return wanted.flatMap(({ object, quantity }) => {
    for (let chunks = Math.min(quantity, SPLITS[level]); chunks <= quantity; chunks += 1) {
      const made = splitCount(quantity, chunks).map((count) =>
        ({ count, shapes: shapesOf(object, count).filter((shape) => rooms.some((room) => fitsRoom(shape, room))) }));
      if (made.some(({ shapes }) => shapes.length === 0)) continue;
      return made.map(({ count, shapes }) => asPiece(object, count, shapes));
    }
    // it has no place of its own size, and stays behind
    return [{ object, count: quantity, shapes: [], size: { area: Infinity, long: Infinity, short: Infinity } }];
  });
}

/** The first way to place everything, or the one that leaves the fewest objects behind */
function fill(roomSets, wanted, shapesOf, options) {
  let best = null;
  for (const set of roomSets) {
    for (let level = 0; level < SPLITS.length; level += 1) {
      if (level > 0 && !wanted.some(({ quantity }) => quantity > SPLITS[level - 1])) break;
      const packed = bestPack(set.rooms, piecesAt(level, wanted, shapesOf, set.rooms), options);
      if (missing(packed) === 0) return { set, packed };
      if (!best || missing(packed) < missing(best.packed)) best = { set, packed };
    }
  }
  return best;
}

const allOf = (objects) => objects.map((object) => ({ object, quantity: object.quantity }));

/* ---- the same around the spots of an arrangement.
 * A space has `rooms`, the `gap` between two boxes, and the shape that an object takes at a spot, which has no
 * columns if there is none. Its boxes stand where the spots do, and are the inside of a compartment or a whole bin */

function spaceOf(rooms, gap, shapeAt) {
  const within = (at, box) => ({ at, x: box.x - rooms[at].x, y: box.y - rooms[at].y, w: box.w + gap, d: box.d + gap });
  return {
    rooms,
    gap,
    within,
    /** The box as a piece of the one room that holds it, or null */
    inRoom(box) {
      const at = rooms.findIndex((room) => isInside({ ...box, w: box.w + gap, d: box.d + gap }, room));
      return at < 0 ? null : within(at, box);
    },
    /** The shape and the box of a spot, never smaller than its object. An object that may not turn lies straight */
    boxAt(object, spot) {
      const own = spot.isTurned && !object.canTurn ? { ...spot, isTurned: false, size: spot.size && turned(spot.size) } : spot;
      const shape = shapeAt(object, own);
      return { shape, box: { x: spot.x, y: spot.y, w: shape.w - gap, d: shape.d - gap } };
    },
  };
}

/** Puts spots back where they were. A locked one that has no room there any more is a conflict */
function putBack(spots, objects, space) {
  const byIndex = new Map(objects.map((object) => [object.index, object]));
  const placed = [];
  const conflicts = [];
  const taken = [];
  for (const spot of spots) {
    const object = byIndex.get(spot.object);
    const { shape, box } = space.boxAt(object, spot);
    const { count, keeps } = spot;
    const asked = { isTurned: spot.isTurned, size: spot.size };
    const own = space.inRoom(box);
    if (own && shape.cols > 0 && !taken.some((other) => other.at === own.at && isOver(other, own))) {
      placed.push({ ...own, piece: { object, count }, shape, keeps, asked });
      taken.push(own);
    } else if (isLocked(spot)) {
      conflicts.push({ object, count, keeps, asked, isTurned: shape.isTurned, box });
      taken.push(...space.rooms.map((_, at) => space.within(at, box)));
    }
  }
  return { placed, conflicts, taken };
}

function fillBeside(spots, objects, space, shapesOf, options) {
  const { placed, conflicts, taken } = putBack(spots, objects, space);
  const rooms = space.rooms.map(({ w, d }, at) => ({ w, d, taken: taken.filter((own) => own.at === at) }));
  const held = countOf([...placed.map(({ piece }) => piece), ...conflicts]);
  const wanted = objects.map((object) => ({ object, quantity: object.quantity - (held.get(object) ?? 0) })).filter(({ quantity }) => quantity > 0);
  const { packed } = fill([{ rooms }], wanted, shapesOf, options);
  return { placed: [...placed, ...packed.placed], left: packed.left, free: packed.free, conflicts };
}

/** Everything stays where it is while the rest fits beside it. Otherwise only the locked spots stay */
function fillArranged({ spots }, objects, space, shapesOf, options) {
  const beside = fillBeside(spots, objects, space, shapesOf, options);
  if (beside.left.length === 0) return { ...beside, hasMoved: false };
  const again = fillBeside(spots.filter(isLocked), objects, space, shapesOf, options);
  return again.left.length === 0 ? { ...again, hasMoved: true } : { ...beside, hasMoved: false };
}

/** In the order of the list, so an edit leaves the rest of the .fcad file alone */
const inOrder = (placed) => placed.toSorted((a, b) => a.piece.object.index - b.piece.object.index || a.at - b.at || a.y - b.y || a.x - b.x);

/* ---- trays that fill the drawer, cut where the bed ends */

function countAlong(total, most) {
  return Math.ceil((total + TRAY_GAP) / (most + TRAY_GAP));
}

/**
 * The ways to share a side among the fewest trays: evenly, one tray as full as the bed allows,
 * or the first trays as long as the longest objects. `needs` has the length for each object, the longest first
 */
function sharesAlong(total, most, needs) {
  const count = countAlong(total, most);
  if (count === 1) return [[total]];
  const room = total - (count - 1) * TRAY_GAP;
  const evenly = (length, among) => {
    const each = Math.floor(length / among);
    return Array.from({ length: among }, (_, i) => each + (i < length % among ? 1 : 0));
  };
  const even = evenly(room, count);
  const long = needs.filter((need) => need > even[0] && need <= most);
  const leads = [
    ...long.slice(0, count - 1).map((_, i) => long.slice(0, i + 1)),
    ...[...new Set(long)].slice(1, 3).map((need) => [need]),
    [most],
  ];
  const ways = new Map([[String(even), even]]);
  for (const lead of leads) {
    const rest = evenly(room - lead.reduce((sum, side) => sum + side, 0), count - lead.length);
    if (rest.some((side) => side < SMALLEST_TRAY || side > most)) continue;
    const way = [...lead, ...rest];
    ways.set(String(way), way);
  }
  return [...ways.values()];
}

function trayGrids(outer, bed, needs) {
  const isSquare = bed.w === bed.d;
  return (isSquare ? [false] : [false, true]).flatMap((isTurned) => {
    const most = isTurned ? turned(bed) : bed;
    return sharesAlong(outer.w, most.w, needs).flatMap((widths) =>
      sharesAlong(outer.d, most.d, needs).map((depths) => ({ widths, depths, isTurned })));
  }).sort((a, b) => a.widths.length * a.depths.length - b.widths.length * b.depths.length);
}

function traysOf({ widths, depths }, origin) {
  const trays = [];
  let front = origin;
  for (const depth of depths) {
    let left = origin;
    for (const width of widths) {
      trays.push({ left, front, width, depth });
      left += width + TRAY_GAP;
    }
    front += depth + TRAY_GAP;
  }
  return trays;
}

const NOT_KEPT = "nothing";

function slotsOf({ shape, piece, keeps = NOT_KEPT, asked = null }, corner, wall) {
  return Array.from({ length: shape.cols * shape.rows }, (_, i) => ({
    left: corner.left + (i % shape.cols) * (shape.cell.w + wall),
    front: corner.front + Math.floor(i / shape.cols) * (shape.cell.d + wall),
    width: shape.cell.w,
    depth: shape.cell.d,
    object: i < piece.count ? piece.object : null,
    isTurned: shape.isTurned,
    keeps,
    asked,
  }));
}

const isUsefulSpare = (slot) => slot.width >= SMALLEST_SPARE && slot.depth >= SMALLEST_SPARE;

function sparesIn(free, tray, wall) {
  const spares = [];
  let rooms = free;
  while (spares.length < MOST_SPARES) {
    const wide = rooms.filter((room) => room.w - wall >= SMALLEST_SPARE && room.d - wall >= SMALLEST_SPARE);
    if (wide.length === 0) break;
    const room = wide.reduce((best, own) => (area(own) > area(best) ? own : best));
    spares.push({
      left: tray.left + wall + room.x,
      front: tray.front + wall + room.y,
      width: room.w - wall,
      depth: room.d - wall,
      object: null,
      isTurned: false,
      keeps: NOT_KEPT,
      asked: null,
    });
    rooms = takeRoom(rooms, room);
  }
  return spares;
}

function bedFor(config) {
  return {
    w: config.bed.width,
    d: config.bed.depth,
    h: config.bed.height,
  };
}

const roomOf = (tray, wall) => ({ x: tray.left + wall, y: tray.front + wall, w: tray.width - wall, d: tray.depth - wall, taken: [] });
const outerRoom = ({ drawer }) => ({ w: drawer.width - 2 * DRAWER_GAP, d: drawer.depth - 2 * DRAWER_GAP });

/** Each compartment on its own, with a wall between two */
export function traySpace({ wall, clearance }, trays) {
  const leastFor = (object, isTurned) => (isTurned ? turned(pocketOf(object, clearance)) : pocketOf(object, clearance));
  const space = spaceOf(trays.map((tray) => roomOf(tray, wall)), wall, (object, { isTurned, size, keeps }) => {
    const least = leastFor(object, isTurned);
    const cell = keeps === "size" ? { w: Math.max(size.w, least.w), d: Math.max(size.d, least.d) } : least;
    return { w: cell.w + wall, d: cell.d + wall, cols: 1, rows: 1, cell, isTurned };
  });
  return { ...space, holds: (object, { isTurned, size }) => fitsRoom(leastFor(object, isTurned), size) };
}

/** The far edges of all but the last side, and back */
function edgesOf(sides) {
  let at = DRAWER_GAP;
  return sides.slice(0, -1).map((side) => {
    const edge = at + side;
    at = edge + TRAY_GAP;
    return edge;
  });
}

function sidesOf(edges, total) {
  const starts = [DRAWER_GAP, ...edges.map((edge) => edge + TRAY_GAP)];
  return [...edges, total - DRAWER_GAP].map((edge, at) => edge - starts[at]);
}

const fitsEitherWay = (rect, bed) => fitsRoom(rect, bed) || fitsRoom(turned(rect), bed);

/** The longest side that a tray may have beside `other` */
const longestBeside = (other, bed) => Math.max(other <= bed.d ? bed.w : 0, other <= bed.w ? bed.d : 0);

/** The trays of an arrangement, or null if the drawer or the printer no longer allows them */
export function traysAt(cuts, config) {
  const { drawer } = config;
  const grid = { widths: sidesOf(cuts.x, drawer.width), depths: sidesOf(cuts.y, drawer.depth) };
  const bed = bedFor(config);
  const isLong = (sides) => sides.length === 1 || sides.every((side) => side >= SMALLEST_TRAY);
  const isSound = isLong(grid.widths) && isLong(grid.depths)
    && grid.widths.every((w) => grid.depths.every((d) => fitsEitherWay({ w, d }, bed)));
  return isSound ? grid : null;
}

/** How far one cut can go: both trays beside it fit the bed, and no locked compartment lies across */
export function cutRange({ cuts, axis, at, spots }, config) {
  const { drawer, wall } = config;
  const bed = bedFor(config);
  const [total, others, side] = axis === "x"
    ? [drawer.width, sidesOf(cuts.y, drawer.depth), "w"]
    : [drawer.depth, sidesOf(cuts.x, drawer.width), "d"];
  const edges = cuts[axis];
  const now = edges[at];
  const start = at === 0 ? DRAWER_GAP : edges[at - 1] + TRAY_GAP;
  const end = edges[at + 1] ?? total - DRAWER_GAP;
  const most = Math.min(...others.map((other) => longestBeside(other, bed)));
  const locked = spots.filter(isLocked);
  const before = locked.filter((spot) => spot[axis] < now).map((spot) => spot[axis] + spot[side] + wall);
  const after = locked.filter((spot) => spot[axis] >= now).map((spot) => spot[axis] - wall - TRAY_GAP);
  return {
    now,
    min: Math.min(now, Math.max(start + SMALLEST_TRAY, end - TRAY_GAP - most, ...before)),
    max: Math.max(now, Math.min(end - TRAY_GAP - SMALLEST_TRAY, start + most, ...after)),
  };
}

/** Cuts that leave the locked compartments whole, each as far along as the bed allows. Null if there are none */
function edgesAround(spans, total, most) {
  const end = total - DRAWER_GAP;
  const edges = [];
  let start = DRAWER_GAP;
  while (end - start > most) {
    const isClear = (edge) => spans.every(([from, to]) => to <= edge || from >= edge + TRAY_GAP);
    const choices = [Math.min(start + most, end - TRAY_GAP - SMALLEST_TRAY), ...spans.map(([from]) => from - TRAY_GAP)];
    const edge = Math.max(0, ...choices.filter((own) => own >= start + SMALLEST_TRAY && own <= start + most && isClear(own)));
    if (edge === 0) return null;
    edges.push(edge);
    start = edge + TRAY_GAP;
  }
  return edges;
}

/** Ways to split the drawer again when an arrangement can no longer have its own trays, the usual ones first */
function splitsFor(arrangement, config, objects, needs) {
  const { drawer, wall } = config;
  const bed = bedFor(config);
  const byIndex = new Map(objects.map((object) => [object.index, object]));
  const boxes = arrangement.spots.filter(isLocked)
    .map((spot) => traySpace(config, []).boxAt(byIndex.get(spot.object), spot).box);
  const around = [bed, turned(bed)].flatMap((most) => {
    const x = edgesAround(boxes.map((box) => [box.x - wall, box.x + box.w + wall]), drawer.width, most.w);
    const y = edgesAround(boxes.map((box) => [box.y - wall, box.y + box.d + wall]), drawer.depth, most.d);
    return x && y ? [traysAt({ x, y }, config)].filter(Boolean) : [];
  });
  return [...trayGrids(outerRoom(config), bed, needs), ...around];
}

/** The first try that places everything, or the one that costs the fewest locks and then the fewest objects */
function firstWhole(choices, run) {
  let best = null;
  for (const choice of choices) {
    const made = run(choice);
    const [locks, objects] = [made.conflicts.length, missing(made)];
    if (locks + objects === 0) return made;
    if (!best || locks < best.locks || (locks === best.locks && objects < best.objects)) best = { made, locks, objects };
  }
  return best.made;
}

function layOutTrays(config, objects, options) {
  const { wall, clearance, arrangement } = config;
  const bed = bedFor(config);
  const needs = objects
    .flatMap((object) => Array(object.quantity).fill(Math.max(object.length, object.width) + clearance + 2 * wall))
    .sort((a, b) => b - a);
  const shapesOf = (object, count) => blockShapes(object, count, config);
  const setOf = (grid) => {
    const trays = traysOf(grid, DRAWER_GAP);
    return { grid, trays, rooms: trays.map((tray) => roomOf(tray, wall)) };
  };
  const packAll = () => {
    const { set, packed } = fill(trayGrids(outerRoom(config), bed, needs).map(setOf), allOf(objects), shapesOf, options);
    return { ...set, ...packed, conflicts: [], hasMoved: false, hasNewCuts: false };
  };
  const packBeside = () => {
    const own = traysAt(arrangement.cuts, config);
    const made = firstWhole(own ? [own] : splitsFor(arrangement, config, objects, needs), (grid) => {
      const set = setOf(grid);
      return { ...set, ...fillArranged(arrangement, objects, traySpace(config, set.trays), shapesOf, options) };
    });
    return { ...made, placed: inOrder(made.placed), hasNewCuts: own === null };
  };
  const { grid, trays, placed, left, free, ...found } = arrangement ? packBeside() : packAll();
  const parts = trays.map((tray, at) => {
    const slots = placed.filter((spot) => spot.at === at).flatMap((spot) =>
      slotsOf(spot, { left: tray.left + wall + spot.x, front: tray.front + wall + spot.y }, wall));
    return {
      ...tray,
      isTurned: grid.isTurned ?? !fitsRoom({ w: tray.width, d: tray.depth }, bed),
      pockets: [...slots.filter((slot) => slot.object || isUsefulSpare(slot)), ...sparesIn(free[at], tray, wall)],
    };
  });
  return {
    ...found,
    parts,
    left,
    grid: null,
    cuts: { x: edgesOf(grid.widths), y: edgesOf(grid.depths) },
    split: { across: grid.widths.length, back: grid.depths.length },
  };
}

/* ---- bins on the 42 mm grid */

const gridCells = ({ drawer }) => ({ w: cellsWithin(drawer.width), d: cellsWithin(drawer.depth) });

function gridOf(config) {
  const cells = gridCells(config);
  const bed = bedFor(config);
  return { ...cells, canPrint: (bin) => fitsEitherWay({ w: outerOf(bin.w), d: outerOf(bin.d) }, bed) };
}

/** Whole bins in the cells of the drawer. A bin keeps its size as long as its slots fit and none are too many */
export function binSpace(config) {
  const { wall, clearance } = config;
  const grid = gridOf(config);
  const slotsAt = (object, { isTurned, count, size }) => {
    const own = pocketOf(object, clearance);
    const slots = grid.canPrint(size) && slotsInBin(size, isTurned ? turned(own) : own, count, wall);
    return slots ? { ...size, cols: slots.cols, rows: slots.rows, cell: slots.cell, isTurned } : null;
  };
  const space = spaceOf([{ x: 0, y: 0, w: grid.w, d: grid.d, taken: [] }], 0, (object, spot) => {
    const own = slotsAt(object, spot);
    if (own && spot.keeps === "size") return own;
    const shapes = binShapes(object, spot.count, config, grid);
    const isSame = (shape) => shape.w === spot.size.w && shape.d === spot.size.d;
    return shapes.find((shape) => isSame(shape) && shape.isTurned === spot.isTurned) ?? shapes.find((shape) => shape.isTurned === spot.isTurned)
      ?? shapes[0] ?? { ...spot.size, cols: 0, rows: 0, isTurned: spot.isTurned };
  });
  return { ...space, holds: (object, spot) => slotsAt(object, spot) !== null };
}

function layOutBins(config, objects, options) {
  const { drawer, wall, arrangement } = config;
  const grid = gridOf(config);
  const bed = bedFor(config);
  const origin = {
    left: Math.floor((drawer.width - outerOf(grid.w)) / 2),
    front: Math.floor((drawer.depth - outerOf(grid.d)) / 2),
  };
  const known = new Map();
  const shapesOf = (object, count) => {
    const key = `${object.id}/${count}`;
    if (!known.has(key)) known.set(key, binShapes(object, count, config, grid));
    return known.get(key);
  };
  const packAll = () => {
    const { packed } = fill([{ rooms: [{ w: grid.w, d: grid.d, taken: [] }] }], allOf(objects), shapesOf, options);
    return { ...packed, conflicts: [], hasMoved: false };
  };
  const { placed, left, conflicts, hasMoved } = arrangement ? fillArranged(arrangement, objects, binSpace(config), shapesOf, options) : packAll();
  const parts = placed.toSorted((a, b) => a.y - b.y || a.x - b.x).map((spot, at) => {
    const bin = {
      left: origin.left + spot.x * GRID_PITCH,
      front: origin.front + spot.y * GRID_PITCH,
      width: outerOf(spot.w),
      depth: outerOf(spot.d),
    };
    return {
      ...bin,
      name: `bin-${at + 1}`,
      isTurned: !fitsRoom({ w: bin.width, d: bin.depth }, bed),
      cells: { x: spot.x, y: spot.y, across: spot.w, back: spot.d },
      pockets: slotsOf(spot, { left: bin.left + wall, front: bin.front + wall }, wall),
    };
  });
  return { parts, left, conflicts, hasMoved, hasNewCuts: false, cuts: null, grid: { ...origin, across: grid.w, back: grid.d }, split: null };
}

/* ---- what does not fit, in words */

const quoted = (name) => `“${name}”`;

/** How far a size reaches over a room, for the turn that comes closest */
function overBy(sizes, room) {
  const overs = sizes.map((size) => ({ w: Math.max(0, size.w - room.w), d: Math.max(0, size.d - room.d), size }));
  return overs.reduce((best, own) => (own.w + own.d < best.w + best.d ? own : best));
}

function overInWords({ w, d }, [across, back], unit) {
  const { length } = measure(unit);
  const words = [];
  if (w > 0) words.push(`${length(w)} too ${across}`);
  if (d > 0) words.push(`${length(d)} too ${back}`);
  return words.join(" and ");
}

function sizeProblem(object, config) {
  const { drawer, wall, clearance, bed, mode, unit } = config;
  const { size } = measure(unit);
  const cells = { w: cellsWithin(drawer.width), d: cellsWithin(drawer.depth) };
  const pockets = pocketTurns(object, clearance);
  const isGrid = mode === "grid";
  const inBin = (length) => outerOf(Math.ceil((length + GRID_GAP) / GRID_PITCH));
  const outers = pockets.map(({ w, d }) => {
    const outer = { w: w + 2 * wall, d: d + 2 * wall };
    return isGrid ? { w: inBin(outer.w), d: inBin(outer.d) } : outer;
  });
  const room = isGrid
    ? { w: outerOf(cells.w), d: outerOf(cells.d) }
    : { w: drawer.width - 2 * DRAWER_GAP, d: drawer.depth - 2 * DRAWER_GAP };
  const own = size(object.length, object.width);
  const holder = isGrid ? "bin" : "compartment";
  const walled = isGrid ? "" : " with walls";
  const over = overBy(outers, room);
  if (over.w > 0 || over.d > 0) {
    const turn = pockets.length > 1 ? ", even turned 90°" : object.canTurn ? "" : " without turning it";
    const where = isGrid
      ? `the ${cells.w} × ${cells.d} grid in this drawer`
      : `the ${size(room.w, room.d)} of room in this drawer`;
    return {
      code: "object-over-drawer",
      objects: [object.id],
      message: `${quoted(object.name)} is ${own}. Its ${holder} needs ${size(over.size.w, over.size.d)}${walled}, `
        + `${overInWords(over, ["wide", "deep"], unit)} for ${where}${turn}.`,
    };
  }
  const printable = bedFor(config);
  // a tray can lie either way on the bed, whichever way the object lies in the drawer
  const onBed = overBy(outers.flatMap((size) => [size, turned(size)]), printable);
  if (onBed.w > 0 || onBed.d > 0) {
    return {
      code: "object-over-bed",
      objects: [object.id],
      message: `${quoted(object.name)} is ${own}. Its ${holder} needs ${size(onBed.size.w, onBed.size.d)}${walled}, `
        + `${overInWords(onBed, ["wide", "deep"], unit)} for ${bedInWords(bed, unit)}. A ${holder} prints in one piece, so splitting the organizer does not help.`,
    };
  }
  return null;
}

function bedInWords(bed, unit) {
  return `the ${measure(unit).size(bed.width, bed.depth)} bed (${bed.label})`;
}

function tooTall(objects, { drawer, floor, unit }) {
  if (objects.length === 0) return [];
  const { length: text } = measure(unit);
  const top = Math.max(...objects.map((object) => object.height)) + floor;
  const over = `${text(top)}, which is ${text(top - drawer.height)} more than the ${text(drawer.height)} drawer height.`;
  const names = objects.map((object) => `${quoted(object.name)} (${text(object.height)})`);
  const message = objects.length === 1
    ? `${quoted(objects[0].name)} is ${text(objects[0].height)} tall. With the ${text(floor)} floor it needs ${over}`
    : `${new Intl.ListFormat("en").format(names)} are too tall. With the ${text(floor)} floor the tallest needs ${over}`;
  return [{ code: "object-too-tall", objects: objects.map((object) => object.id), message }];
}

function heightProblems(config) {
  const { drawer, floor, objects, height, bed, unit } = config;
  const { length: text } = measure(unit);
  const problems = tooTall(objects.filter((object) => object.height + floor > drawer.height), config);
  if (height.kind === "auto") return problems;
  const over = (most, what) => problems.push({
    code: "tray-too-tall",
    objects: [],
    message: `The tray height is ${text(height.value)}, which is ${text(height.value - most)} more than ${what}.`,
  });
  const tallest = bedFor(config).h;
  if (height.value > drawer.height) over(drawer.height, `the ${text(drawer.height)} drawer height`);
  else if (height.value > tallest) {
    over(tallest, `the ${text(tallest)} print height (${bed.label})`);
  }
  if (height.value < floor + units(1)) {
    problems.push({
      code: "tray-too-low",
      objects: [],
      message: `The tray height is ${text(height.value)}. With the ${text(floor)} floor it needs at least ${text(floor + units(1))}.`,
    });
  }
  return problems;
}

/** Below the rim, as an object asks for it: its own pocket depth, or its height */
const depthFor = (object) => object.pocketDepth ?? object.height;

/** The height of the trays, with a note for each time that it is not the one that was asked for */
function trayHeight(config, notes) {
  const { drawer, floor, objects, mode, height, unit } = config;
  const { length: text } = measure(unit);
  const most = Math.min(drawer.height, bedFor(config).h);
  const deepest = Math.max(...objects.map(depthFor));
  const asked = height.kind === "custom" ? height.value : deepest + floor;
  let made = Math.min(asked, most);
  if (mode === "grid") {
    const up = Math.ceil(asked / GRID_HEIGHT_STEP) * GRID_HEIGHT_STEP;
    made = up <= most ? up : Math.floor(most / GRID_HEIGHT_STEP) * GRID_HEIGHT_STEP;
    if (height.kind === "custom" && made !== asked) {
      notes.push({ code: "height-step", message: `Bins are ${text(made)} high, because the grid uses ${text(GRID_HEIGHT_STEP)} height steps.` });
    }
  }
  const above = objects.filter((object) =>
    object.pocketDepth === null && object.height + floor > made && object.height + floor <= drawer.height);
  if (above.length > 0) {
    const top = above.reduce((a, b) => (b.height > a.height ? b : a));
    const others = above.length === 1 ? "" : ` and ${above.length - 1} more ${above.length === 2 ? "object" : "objects"}`;
    const verb = above.length === 1 ? "stands" : "stand";
    notes.push({
      code: "above-rim",
      message: `${quoted(top.name)}${others} ${verb} up to ${text(top.height + floor - made)} above the ${text(made)} rim and still ${above.length === 1 ? "clears" : "clear"} the drawer.`,
    });
  }
  return made;
}

/** A pocket of its own depth has to end above the floor, and its object below the top of the drawer */
function pocketProblems({ objects, drawer, floor, unit }, height) {
  const { length: text, atLeast } = measure(unit);
  return objects.flatMap((object) => {
    const { pocketDepth: down } = object;
    // an object that is too tall for the drawer has its problem already
    if (down === null || object.height + floor > drawer.height) return [];
    if (down + floor > height) {
      return [{
        code: "pocket-too-deep",
        objects: [object.id],
        message: `The pocket of ${quoted(object.name)} is ${text(down)} deep. With the ${text(floor)} floor it needs ${text(down + floor)}, `
          + `which is ${text(down + floor - height)} more than the ${text(height)} tray height.`,
      }];
    }
    const over = height - down + object.height - drawer.height;
    if (over <= 0) return [];
    return [{
      code: "pocket-too-shallow",
      objects: [object.id],
      message: `${quoted(object.name)} would reach ${text(over)} over the top of the drawer. Make its pocket at least ${atLeast(down + over)} deep.`,
    }];
  });
}

const GRID_NOTE = {
  code: "grid",
  message: "Loose flat-bottomed bins on a 42 mm grid. They do not lock into a Gridfinity baseplate.",
};

function splitNote(config, layout) {
  const { drawer, bed, unit } = config;
  const { length: text } = measure(unit);
  if (!layout.split || layout.parts.length === 1) return null;
  const sides = [];
  if (layout.split.across > 1) sides.push(`${text(drawer.width - 2 * DRAWER_GAP)} wide`);
  if (layout.split.back > 1) sides.push(`${text(drawer.depth - 2 * DRAWER_GAP)} deep`);
  return {
    code: "split",
    message: `Split into ${layout.parts.length} trays: the organizer is ${sides.join(" and ")}, larger than ${bedInWords(bed, unit)}. Each tray fits.`,
  };
}

export const partTitle = (name) => name.replace("-", " ").replace(/^./, (first) => first.toUpperCase());

const isEmpty = (part) => part.pockets.every((pocket) => !pocket.object);

/** Names the trays in the order in which they print */
function sortOut(parts, { mode, skipEmpty }) {
  if (mode === "grid") return { printed: parts, skipped: [] };
  const printed = skipEmpty ? parts.filter((part) => !isEmpty(part)) : parts;
  return {
    printed: printed.map((part, at) => ({ ...part, name: `tray-${at + 1}` })),
    skipped: parts.filter((part) => !printed.includes(part)),
  };
}

function emptyNote(printed, skipped) {
  const count = printed.length + skipped.length;
  if (skipped.length > 0) {
    return { code: "skipped-tray", message: `${skipped.length} of ${count} trays ${skipped.length === 1 ? "is" : "are"} empty and left out of the files.` };
  }
  const empty = printed.filter(isEmpty).map((part) => partTitle(part.name));
  if (empty.length === 0) return null;
  if (empty.length > 4) return { code: "empty-tray", message: `${empty.length} of ${count} trays have only spare compartments.` };
  const names = new Intl.ListFormat("en").format(empty);
  return { code: "empty-tray", message: `${names} ${empty.length === 1 ? "has" : "have"} only spare compartments.` };
}

/* ---- finger scoops: a notch from the rim down through one wall of a compartment */

const SCOOP = {
  width: units(22),
  leastWidth: units(10),
  /** Below the rim. A deeper notch would leave a long wall weak */
  most: units(30),
  least: units(3),
  /** To the round corners of a compartment */
  inset: units(1),
  /** To the next notch */
  apart: units(4),
  /** How far the cut reaches past the wall on both sides */
  past: units(1),
};

const SIDES = [
  { along: "x", way: 1 },
  { along: "y", way: 1 },
  { along: "x", way: -1 },
  { along: "y", way: -1 },
];

/** The start and the end of a box: `through` a wall that faces x or y, and `across` it */
function spanOf(box, along) {
  const x = [box.left, box.left + box.width];
  const y = [box.front, box.front + box.depth];
  return along === "x" ? { through: x, across: y } : { through: y, across: x };
}

const boxOf = (along, [from, to], [start, end]) => (along === "x"
  ? { left: from, width: to - from, front: start, depth: end - start }
  : { front: from, depth: to - from, left: start, width: end - start });

function isNear(a, b, gap) {
  return a.left < b.left + b.width + gap && b.left < a.left + a.width + gap
    && a.front < b.front + b.depth + gap && b.front < a.front + a.depth + gap;
}

/** The walls of a compartment that a finger can go through, to a neighbor or to the outside */
function wallsAround(pocket, part, { wall, corner }) {
  return SIDES.flatMap(({ along, way }) => {
    const own = spanOf(pocket, along);
    const face = way > 0 ? own.through[1] : own.through[0];
    const inset = corner + SCOOP.inset;
    const beyond = [...part.pockets, null].flatMap((neighbor) => {
      if (neighbor === pocket) return [];
      const other = spanOf(neighbor ?? part, along);
      const towards = neighbor ? way < 0 : way > 0;
      const far = towards ? other.through[1] : other.through[0];
      const thick = (far - face) * way;
      return thick > 0 && thick <= wall + SCOOP.inset ? [{ neighbor, far, across: neighbor ? other.across : own.across }] : [];
    });
    return beyond.map(({ neighbor, far, across }) => ({
      along,
      neighbor,
      through: [Math.min(face, far) - SCOOP.past, Math.max(face, far) + SCOOP.past],
      room: [Math.max(own.across[0], across[0]) + inset, Math.min(own.across[1], across[1]) - inset],
      middle: Math.round((own.across[0] + own.across[1]) / 2),
    }));
  });
}

/** The part with one notch for each compartment that wants one. Two that lie side by side share it */
function withScoops(part, { wall, corner, height, floor }) {
  const downOf = (pocket) => Math.max(0, Math.min(pocket.down ?? height - floor, height - floor));
  const scoops = [];
  const opens = (scoop, pocket) => scoop.pockets.includes(pocket);
  const wants = (pocket) => pocket?.object?.hasScoop === true && !scoops.some((scoop) => opens(scoop, pocket));
  for (const pocket of part.pockets) {
    if (!wants(pocket)) continue;
    let best = null;
    for (const { along, neighbor, through, room, middle } of wallsAround(pocket, part, { wall, corner })) {
      const width = Math.floor(Math.min(SCOOP.width, room[1] - room[0]) / 2) * 2;
      const least = Math.min(downOf(pocket), neighbor ? downOf(neighbor) : Infinity);
      const deep = Math.min(SCOOP.most, Math.floor((least * 2) / 30) * 10);
      if (width < SCOOP.leastWidth || deep < SCOOP.least) continue;
      const [first, last] = [room[0] + width / 2, room[1] - width / 2];
      for (const center of [Math.min(last, Math.max(first, middle)), first, last]) {
        const cut = boxOf(along, through, [center - width / 2, center + width / 2]);
        if (scoops.some((other) => isNear(cut, other.cut, SCOOP.apart))) continue;
        // the drawer or the next tray stands right behind an outer wall
        const rank = [neighbor ? 0 : 1, wants(neighbor) ? 0 : 1, -width, -deep, Math.abs(center - middle)];
        if (!best || isLess(rank, best.rank)) best = { rank, scoop: { along, cut, width, deep, pockets: [pocket, neighbor] } };
      }
    }
    if (best) scoops.push(best.scoop);
  }
  return {
    ...part,
    pockets: part.pockets.map((pocket) => ({
      ...pocket,
      hasScoop: pocket.object?.hasScoop === true && scoops.some((scoop) => opens(scoop, pocket)),
    })),
    scoops: scoops.map(({ along, cut, width, deep }) => ({ along, cut, width, deep })),
  };
}

function scoopNote(parts) {
  const without = parts.flatMap((part) => part.pockets).filter((pocket) => pocket.object?.hasScoop && !pocket.hasScoop);
  const names = [...new Set(without.map((pocket) => pocket.object))].map((object) => quoted(object.name));
  if (names.length === 0) return null;
  return { code: "no-scoop", message: `No wall beside ${new Intl.ListFormat("en").format(names)} has room for a finger scoop.` };
}

const countOf = (pieces) => {
  const counts = new Map();
  for (const { object, count } of pieces) counts.set(object, (counts.get(object) ?? 0) + count);
  return counts;
};

/** The arrangement with only the spots that the objects still ask for, so no old one has a say in the layout */
function arrangementFor({ arrangement }, objects) {
  if (!arrangement) return null;
  const quantities = new Map(objects.map((object) => [object.index, object.quantity]));
  return { ...arrangement, spots: wantedSpots(arrangement.spots, (index) => quantities.get(index) ?? 0) };
}

const layOut = (config, objects, options) =>
  (config.mode === "grid" ? layOutBins : layOutTrays)({ ...config, arrangement: arrangementFor(config, objects) }, objects, options);

/** How much of an arrangement works out: every compartment that an edit moved, and what has no place */
export function tryLayout(config) {
  const objects = config.objects.filter((object) => !sizeProblem(object, config));
  const { parts, cuts, left, conflicts } = layOut(config, objects, {});
  return { spots: spotsOf({ mode: config.mode, parts, conflicts }), cuts, unplaced: missing({ left }) };
}

/**
 * Every compartment with an object, or every bin, as a spot of an arrangement with its box. `asked` is how the
 * arrangement wants it to lie, which can differ from what the printer, the drawer or the object allow for now
 */
export function spotsOf({ mode, parts, conflicts }) {
  const asShown = ({ w, d, isTurned }) => ({ isTurned, size: { w, d } });
  const placed = parts.flatMap((part) => {
    const own = part.pockets.filter((pocket) => pocket.object);
    if (mode === "grid") {
      const { cells: { x, y, across, back } } = part;
      const { object, isTurned, keeps, asked } = own[0];
      return [{ object, count: own.length, x, y, w: across, d: back, isTurned, keeps, asked, hasRoom: true }];
    }
    return own.map(({ object, left, front, width, depth, isTurned, keeps, asked }) =>
      ({ object, count: 1, x: left, y: front, w: width, d: depth, isTurned, keeps, asked, hasRoom: true }));
  }).map((spot) => ({ ...spot, asked: spot.asked ?? asShown(spot) }));
  return [...placed, ...conflicts.map(({ box, ...own }) => ({ ...own, ...box, hasRoom: false }))];
}

/** A box in the units of a spot, as it lies in the drawer */
export function boxInDrawer({ grid }, { x, y, w, d }) {
  return grid
    ? { left: grid.left + x * GRID_PITCH, front: grid.front + y * GRID_PITCH, width: outerOf(w), depth: outerOf(d) }
    : { left: x, front: y, width: w, depth: d };
}

/** How much one side of the drawer has to grow, found by trying it. Null if nothing in reach helps */
function extraNeeded(config, side) {
  const needed = neededArea(config);
  const fitsWith = (extra) => {
    const drawer = { ...config.drawer, [side]: config.drawer[side] + extra };
    return needed <= drawer.width * drawer.depth
      && layOut({ ...config, drawer, arrangement: null }, config.objects, { isQuick: true }).left.length === 0;
  };
  let low = 0;
  let high = units(8);
  while (!fitsWith(high)) {
    low = high;
    high *= 2;
    if (config.drawer[side] + high > units(LIMITS.drawerSide.max)) return null;
  }
  while (high - low > 1) {
    const middle = Math.floor((low + high) / 2);
    if (fitsWith(middle)) high = middle;
    else low = middle;
  }
  return high;
}

function neededArea({ objects, clearance, wall }) {
  return objects.reduce((sum, object) => {
    const { w, d } = pocketOf(object, clearance);
    return sum + (w + wall) * (d + wall) * object.quantity;
  }, 0);
}

function lockProblems(config, conflicts) {
  if (conflicts.length === 0) return [];
  const { size } = measure(config.unit);
  const objects = [...new Set(conflicts.map(({ object }) => object))];
  const names = objects.map((object) => quoted(object.name));
  const [{ box }] = conflicts;
  const own = config.mode === "grid" ? `${box.w} × ${box.d} bin` : `${size(box.w, box.d)} compartment`;
  return [{
    code: "lock-without-room",
    objects: objects.map((object) => object.id),
    message: conflicts.length === 1
      ? `${names[0]} is locked, but its ${own} no longer fits there. Move it or unlock it.`
      : `${[names.slice(0, -1).join(", "), names.at(-1)].filter(Boolean).join(" and ")} ${names.length === 1 ? "is" : "are"} locked where there is no longer room. Move or unlock ${names.length === 1 ? "it" : "them"}.`,
  }];
}

function overflowProblem(config, left, { isAlone }) {
  const counts = countOf(left);
  const total = config.objects.reduce((sum, object) => sum + object.quantity, 0);
  const behind = [...counts.values()].reduce((sum, count) => sum + count, 0);
  const names = [...counts].map(([object, count]) => `${object.name}${count > 1 ? ` ×${count}` : ""}`).join(", ");
  const start = `${behind} of ${total} ${total === 1 ? "object" : "objects"} did not fit: ${names}.`;
  const objects = [...counts.keys()].map((object) => object.id);
  if (config.arrangement && layOut({ ...config, arrangement: null }, config.objects, {}).left.length === 0) {
    return { code: "overflow", objects, message: `${start} Move or unlock some compartments, or reset the layout.` };
  }
  const { atLeast, area: areaText } = measure(config.unit);
  const wider = extraNeeded(config, "width");
  const deeper = extraNeeded(config, "depth");
  const ways = [wider && `${atLeast(wider)} more width`, deeper && `${atLeast(deeper)} more depth`].filter(Boolean);
  const { drawer } = config;
  const needed = neededArea(config);
  const room = drawer.width * drawer.depth;
  const short = needed > room
    ? ` The compartments take ${areaText(needed)} and the drawer has ${areaText(room)}, ${areaText(needed - room)} short.`
    : "";
  const advice = ways.length > 0
    ? ` A drawer with ${ways.join(" or ")} would ${isAlone ? "hold everything" : "have room for them"}.`
    : " Remove some objects or use a larger drawer.";
  return { code: "overflow", objects, message: start + short + advice };
}

/** Square objects clear the rounded corners, and the narrowest compartment keeps a flat side */
function cornerFor(clearance, parts) {
  const sides = parts.flatMap((part) => part.pockets.flatMap((pocket) => [pocket.width, pocket.depth]));
  const cleared = (clearance / 2) * (2 + Math.SQRT2);
  const least = Math.min(LARGEST_CORNER, cleared, Math.min(...sides) / 2 - units(0.1));
  return Math.floor(least / 10) * 10;
}

/**
 * Lays out a config from `parseConfig`.
 *
 * `{ fits: true, plan, notes }` has every object in a part that the printer can make.
 * `{ fits: false, plan, notes, problems }` says what is wrong, and its plan shows what did fit
 */
export function planLayout(config) {
  const { length: text, size } = measure(config.unit);
  const notes = [];
  const problems = heightProblems(config);
  const isTiny = config.mode === "grid" && (cellsWithin(config.drawer.width) === 0 || cellsWithin(config.drawer.depth) === 0);
  if (isTiny) {
    problems.push({
      code: "drawer-under-grid",
      objects: [],
      message: `One grid unit needs ${text(outerOf(1))} each way, and the drawer is ${size(config.drawer.width, config.drawer.depth)}.`,
    });
  }
  const oversize = isTiny ? [] : config.objects.map((object) => sizeProblem(object, config)).filter(Boolean);
  problems.push(...oversize);
  const isOversize = new Set(oversize.flatMap((own) => own.objects));
  const placeable = isTiny ? [] : config.objects.filter((object) => !isOversize.has(object.id));
  const layout = placeable.length > 0
    ? layOut(config, placeable, {})
    : { parts: [], left: [], conflicts: [], hasMoved: false, hasNewCuts: false, cuts: null, grid: null, split: null };
  problems.push(...lockProblems(config, layout.conflicts));
  if (layout.left.length > 0) problems.push(overflowProblem({ ...config, objects: placeable }, layout.left, { isAlone: problems.length === 0 }));

  const height = trayHeight(config, notes);
  if (!problems.some((own) => own.code === "tray-too-tall" || own.code === "tray-too-low")) problems.push(...pocketProblems(config, height));
  if (config.mode === "grid") notes.unshift(GRID_NOTE);
  const split = splitNote(config, layout);
  if (split) notes.unshift(split);
  if (layout.hasNewCuts) notes.push({ code: "new-cuts", message: "The trays have a new split, because the old one does not fit this drawer and printer." });
  if (layout.hasMoved) notes.push({ code: "moved", message: "Compartments that are not locked moved to make room." });
  const { printed, skipped } = sortOut(layout.parts, config);
  const empty = emptyNote(printed, skipped);
  if (empty) notes.push(empty);

  const { wall, floor } = config;
  const corner = cornerFor(config.clearance, printed);
  const withDepths = printed.map((part) => ({
    ...part,
    pockets: part.pockets.map((pocket) => ({ ...pocket, down: pocket.object?.pocketDepth ?? null })),
  }));
  const parts = withDepths.map((part) => withScoops(part, { wall, corner, height, floor }));
  const noScoop = scoopNote(parts);
  if (noScoop) notes.push(noScoop);
  const plan = {
    unit: config.unit,
    mode: config.mode,
    drawer: config.drawer,
    height,
    floor,
    wall,
    corner,
    bed: config.bed,
    parts,
    skipped,
    grid: layout.grid,
    cuts: layout.cuts,
    conflicts: layout.conflicts,
    unplaced: missing(layout),
  };
  return problems.length === 0 ? { fits: true, plan, notes } : { fits: false, plan, notes, problems };
}
