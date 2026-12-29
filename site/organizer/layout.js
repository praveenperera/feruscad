import { LIMITS, mm, units } from "./config.js";

/** The largest part that the preview and its checks accept, along each axis */
export const LARGEST_PART = units(256);
/** Free on each side, so the organizer can go into the drawer */
export const DRAWER_GAP = units(0.5);
/** Between two trays that lie side by side */
export const TRAY_GAP = units(0.5);
/** Between two parts that print on the same plate */
export const PLATE_GAP = units(5);
export const GRID_PITCH = units(42);
export const GRID_GAP = units(0.5);
export const GRID_HEIGHT_STEP = units(7);

const LARGEST_CORNER = units(3);
const SMALLEST_SPARE = units(10);
const SMALLEST_TRAY = units(40);
const MOST_SPARES = 40;
const MOST_PLATES = 36;

const isInside = (a, b) =>
  a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.d <= b.y + b.d;
const isOver = (a, b) =>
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

/** Places as many pieces as it can. Each piece has one or more shapes, and takes the best one */
function pack(rooms, pieces, order, score) {
  const free = rooms.map((room) => [{ x: 0, y: 0, w: room.w, d: room.d }]);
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
  const pocket = pocketOf(object, clearance);
  return object.canTurn && pocket.w !== pocket.d ? [pocket, turned(pocket)] : [pocket];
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
      shapes.push({ w, d, cols, rows, cell: pocket, waste: cols * rows - count });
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
        shapes.push({ w, d, cols: slots.cols, rows: slots.rows, cell: slots.cell, waste: slots.cols * slots.rows - count });
      }
    }
  }
  return shapes.sort((a, b) => a.waste - b.waste);
}

const SPLITS = [1, 2, 4, Infinity];

/** Splits the slots of each object into blocks that fit in some room, and more blocks at each level */
function piecesAt(level, objects, shapesOf, rooms) {
  return objects.flatMap((object) => {
    for (let chunks = Math.min(object.quantity, SPLITS[level]); chunks <= object.quantity; chunks += 1) {
      const made = splitCount(object.quantity, chunks).map((count) =>
        ({ count, shapes: shapesOf(object, count).filter((shape) => rooms.some((room) => fitsRoom(shape, room))) }));
      if (made.some(({ shapes }) => shapes.length === 0)) continue;
      return made.map(({ count, shapes }) => asPiece(object, count, shapes));
    }
    // it has no place of its own size, and stays behind
    return [{ object, count: object.quantity, shapes: [], size: { area: Infinity, long: Infinity, short: Infinity } }];
  });
}

/** The first way to place everything, or the one that leaves the fewest objects behind */
function fill(roomSets, objects, shapesOf, options) {
  let best = null;
  for (const set of roomSets) {
    for (let level = 0; level < SPLITS.length; level += 1) {
      if (level > 0 && !objects.some((object) => object.quantity > SPLITS[level - 1])) break;
      const packed = bestPack(set.rooms, piecesAt(level, objects, shapesOf, set.rooms), options);
      if (missing(packed) === 0) return { set, packed };
      if (!best || missing(packed) < missing(best.packed)) best = { set, packed };
    }
  }
  return best;
}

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
    return Array.from({ length: among }, (_, i) => (i === among - 1 ? length - each * (among - 1) : each));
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

function slotsOf({ shape, piece }, corner, wall) {
  return Array.from({ length: shape.cols * shape.rows }, (_, i) => ({
    left: corner.left + (i % shape.cols) * (shape.cell.w + wall),
    front: corner.front + Math.floor(i / shape.cols) * (shape.cell.d + wall),
    width: shape.cell.w,
    depth: shape.cell.d,
    object: i < piece.count ? piece.object : null,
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
    });
    rooms = takeRoom(rooms, room);
  }
  return spares;
}

function bedFor(config) {
  return {
    w: Math.min(config.bed.width, LARGEST_PART),
    d: Math.min(config.bed.depth, LARGEST_PART),
    h: Math.min(config.bed.height, LARGEST_PART),
  };
}

function layOutTrays(config, objects, options) {
  const { drawer, wall, clearance } = config;
  const outer = { w: drawer.width - 2 * DRAWER_GAP, d: drawer.depth - 2 * DRAWER_GAP };
  const needs = objects
    .flatMap((object) => Array(object.quantity).fill(Math.max(object.length, object.width) + clearance + 2 * wall))
    .sort((a, b) => b - a);
  const sets = trayGrids(outer, bedFor(config), needs).map((grid) => {
    const trays = traysOf(grid, DRAWER_GAP);
    return { grid, trays, rooms: trays.map((tray) => ({ w: tray.width - wall, d: tray.depth - wall })) };
  });
  const { set, packed } = fill(sets, objects, (object, count) => blockShapes(object, count, config), options);
  const parts = set.trays.map((tray, at) => {
    const slots = packed.placed.filter((spot) => spot.at === at).flatMap((spot) =>
      slotsOf(spot, { left: tray.left + wall + spot.x, front: tray.front + wall + spot.y }, wall));
    return {
      ...tray,
      name: `tray-${at + 1}`,
      isTurned: set.grid.isTurned,
      pockets: [...slots.filter((slot) => slot.object || isUsefulSpare(slot)), ...sparesIn(packed.free[at], tray, wall)],
    };
  });
  return { parts, left: packed.left, grid: null, split: { across: set.grid.widths.length, back: set.grid.depths.length } };
}

/* ---- bins on the 42 mm grid */

function layOutBins(config, objects, options) {
  const { drawer, wall } = config;
  const cells = { w: cellsWithin(drawer.width), d: cellsWithin(drawer.depth) };
  const bed = bedFor(config);
  const fitsBed = (bin) => fitsRoom({ w: outerOf(bin.w), d: outerOf(bin.d) }, bed);
  const grid = { ...cells, canPrint: (bin) => fitsBed(bin) || fitsBed(turned(bin)) };
  const origin = {
    left: Math.floor((drawer.width - outerOf(cells.w)) / 2),
    front: Math.floor((drawer.depth - outerOf(cells.d)) / 2),
  };
  const known = new Map();
  const shapesOf = (object, count) => {
    const key = `${object.id}/${count}`;
    if (!known.has(key)) known.set(key, binShapes(object, count, config, grid));
    return known.get(key);
  };
  const { packed } = fill([{ rooms: [cells] }], objects, shapesOf, options);
  const parts = packed.placed.toSorted((a, b) => a.y - b.y || a.x - b.x).map((spot, at) => {
    const bin = {
      left: origin.left + spot.x * GRID_PITCH,
      front: origin.front + spot.y * GRID_PITCH,
      width: outerOf(spot.w),
      depth: outerOf(spot.d),
    };
    return {
      ...bin,
      name: `bin-${at + 1}`,
      isTurned: !fitsBed(spot),
      cells: { across: spot.w, back: spot.d },
      pockets: slotsOf(spot, { left: bin.left + wall, front: bin.front + wall }, wall),
    };
  });
  return { parts, left: packed.left, grid: { ...origin, across: cells.w, back: cells.d }, split: null };
}

/* ---- plates of the chosen printer */

/** Without a place of their own, parts share plates of `LARGEST_PART`, which a smaller bed does not hold */
function onPlates(parts, bed) {
  if (parts.length < 2 || (bed.w >= LARGEST_PART && bed.d >= LARGEST_PART)) return parts;
  const pieces = parts.map((part) => {
    const size = part.isTurned ? { w: part.depth, d: part.width } : { w: part.width, d: part.depth };
    return { ...asPiece(null, 1, [{ w: size.w + PLATE_GAP, d: size.d + PLATE_GAP, waste: 0 }]), part };
  });
  const plates = parts.map(() => ({ w: bed.w + PLATE_GAP, d: bed.d + PLATE_GAP }));
  const spots = new Map(pack(plates, pieces, ORDERS[0], SCORES[0]).placed.map((spot) => [spot.piece.part, {
    number: spot.at + 1,
    left: spot.x - Math.floor(bed.w / 2),
    front: spot.y - Math.floor(bed.d / 2),
  }]));
  return parts.map((part) => ({ ...part, plate: spots.get(part) }));
}

/* ---- what does not fit, in words */

const text = (length) => `${mm(length)} mm`;
const quoted = (name) => `“${name}”`;

/** How far a size reaches over a room, for the turn that comes closest */
function overBy(sizes, room) {
  const overs = sizes.map((size) => ({ w: Math.max(0, size.w - room.w), d: Math.max(0, size.d - room.d), size }));
  return overs.reduce((best, own) => (own.w + own.d < best.w + best.d ? own : best));
}

function overInWords({ w, d }, [across, back]) {
  const words = [];
  if (w > 0) words.push(`${text(w)} too ${across}`);
  if (d > 0) words.push(`${text(d)} too ${back}`);
  return words.join(" and ");
}

function sizeProblem(object, config) {
  const { drawer, wall, clearance, bed, mode } = config;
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
  const own = `${mm(object.length)} × ${text(object.width)}`;
  const holder = isGrid ? "bin" : "compartment";
  const walled = isGrid ? "" : " with walls";
  const over = overBy(outers, room);
  if (over.w > 0 || over.d > 0) {
    const turn = pockets.length > 1 ? ", even turned 90°" : object.canTurn ? "" : " without turning it";
    const where = isGrid
      ? `the ${cells.w} × ${cells.d} grid in this drawer`
      : `the ${mm(room.w)} × ${text(room.d)} of room in this drawer`;
    return {
      code: "object-over-drawer",
      objects: [object.id],
      message: `${quoted(object.name)} is ${own}. Its ${holder} needs ${mm(over.size.w)} × ${text(over.size.d)}${walled}, `
        + `${overInWords(over, ["wide", "deep"])} for ${where}${turn}.`,
    };
  }
  const printable = bedFor(config);
  // a tray can lie either way on the bed, whichever way the object lies in the drawer
  const onBed = overBy(outers.flatMap((size) => [size, turned(size)]), printable);
  if (onBed.w > 0 || onBed.d > 0) {
    return {
      code: "object-over-bed",
      objects: [object.id],
      message: `${quoted(object.name)} is ${own}. Its ${holder} needs ${mm(onBed.size.w)} × ${text(onBed.size.d)}${walled}, `
        + `${overInWords(onBed, ["wide", "deep"])} for ${printableInWords(bed)}. A ${holder} prints in one piece, so splitting the organizer does not help.`,
    };
  }
  return null;
}

function printableInWords(bed) {
  const isCut = bed.width > LARGEST_PART || bed.depth > LARGEST_PART;
  return isCut
    ? `the ${text(LARGEST_PART)} limit for one tray`
    : `the ${mm(bed.width)} × ${text(bed.depth)} bed (${bed.label})`;
}

function tooTall(objects, { drawer, floor }) {
  if (objects.length === 0) return [];
  const top = Math.max(...objects.map((object) => object.height)) + floor;
  const over = `${text(top)}, which is ${text(top - drawer.height)} more than the ${text(drawer.height)} drawer height.`;
  const names = objects.map((object) => `${quoted(object.name)} (${text(object.height)})`);
  const message = objects.length === 1
    ? `${quoted(objects[0].name)} is ${text(objects[0].height)} tall. With the ${text(floor)} floor it needs ${over}`
    : `${new Intl.ListFormat("en").format(names)} are too tall. With the ${text(floor)} floor the tallest needs ${over}`;
  return [{ code: "object-too-tall", objects: objects.map((object) => object.id), message }];
}

function heightProblems(config) {
  const { drawer, floor, objects, height, bed } = config;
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
    over(tallest, tallest < bed.height ? `the ${text(tallest)} limit for one tray` : `the ${text(tallest)} print height (${bed.label})`);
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

/** The height of the trays, with a note for each time that it is not the one that was asked for */
function trayHeight(config, notes) {
  const { drawer, floor, objects, mode, height } = config;
  const most = Math.min(drawer.height, bedFor(config).h);
  const tallest = Math.max(...objects.map((object) => object.height));
  const asked = height.kind === "custom" ? height.value : tallest + floor;
  let made = Math.min(asked, most);
  if (mode === "grid") {
    const up = Math.ceil(asked / GRID_HEIGHT_STEP) * GRID_HEIGHT_STEP;
    made = up <= most ? up : Math.floor(most / GRID_HEIGHT_STEP) * GRID_HEIGHT_STEP;
    if (height.kind === "custom" && made !== asked) {
      notes.push({ code: "height-step", message: `Bins are ${text(made)} high, because the grid uses ${text(GRID_HEIGHT_STEP)} height steps.` });
    }
  }
  const above = objects.filter((object) => object.height + floor > made && object.height + floor <= drawer.height);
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

const GRID_NOTE = {
  code: "grid",
  message: "Loose flat-bottomed bins on a 42 mm grid. They do not lock into a Gridfinity baseplate.",
};

function splitNote(config, layout) {
  const { drawer, bed } = config;
  if (!layout.split || layout.parts.length === 1) return null;
  const sides = [];
  if (layout.split.across > 1) sides.push(`${text(drawer.width - 2 * DRAWER_GAP)} wide`);
  if (layout.split.back > 1) sides.push(`${text(drawer.depth - 2 * DRAWER_GAP)} deep`);
  return {
    code: "split",
    message: `Split into ${layout.parts.length} trays: the organizer is ${sides.join(" and ")}, larger than ${printableInWords(bed)}. Each tray fits.`,
  };
}

export const partTitle = (name) => name.replace("-", " ").replace(/^./, (first) => first.toUpperCase());

function emptyNote(parts) {
  const empty = parts.filter((part) => part.pockets.every((pocket) => !pocket.object)).map((part) => partTitle(part.name));
  if (empty.length === 0) return null;
  const names = new Intl.ListFormat("en").format(empty);
  return { code: "empty-tray", message: `${names} ${empty.length === 1 ? "has" : "have"} only spare compartments.` };
}

const countOf = (pieces) => {
  const counts = new Map();
  for (const { object, count } of pieces) counts.set(object, (counts.get(object) ?? 0) + count);
  return counts;
};

const layOut = (config, objects, options) =>
  (config.mode === "grid" ? layOutBins : layOutTrays)(config, objects, options);

/** How much one side of the drawer has to grow, found by trying it. Null if nothing in reach helps */
function extraNeeded(config, side) {
  const needed = neededArea(config);
  const fitsWith = (extra) => {
    const drawer = { ...config.drawer, [side]: config.drawer[side] + extra };
    return needed <= drawer.width * drawer.depth
      && layOut({ ...config, drawer }, config.objects, { isQuick: true }).left.length === 0;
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

function overflowProblem(config, left, { isAlone }) {
  const counts = countOf(left);
  const total = config.objects.reduce((sum, object) => sum + object.quantity, 0);
  const behind = [...counts.values()].reduce((sum, count) => sum + count, 0);
  const names = [...counts].map(([object, count]) => `${object.name}${count > 1 ? ` ×${count}` : ""}`).join(", ");
  const start = `${behind} of ${total} ${total === 1 ? "object" : "objects"} did not fit: ${names}.`;
  const wider = extraNeeded(config, "width");
  const deeper = extraNeeded(config, "depth");
  const ways = [wider && `${text(wider)} more width`, deeper && `${text(deeper)} more depth`].filter(Boolean);
  const cm2 = (value) => Math.round(value / units(10) ** 2);
  const { drawer } = config;
  const needed = neededArea(config);
  const room = drawer.width * drawer.depth;
  const short = needed > room
    ? ` The compartments take ${cm2(needed)} cm² and the drawer has ${cm2(room)} cm², ${cm2(needed) - cm2(room)} cm² short.`
    : "";
  const advice = ways.length > 0
    ? ` A drawer with ${ways.join(" or ")} would ${isAlone ? "hold everything" : "have room for them"}.`
    : " Remove some objects or use a larger drawer.";
  return { code: "overflow", objects: [...counts.keys()].map((object) => object.id), message: start + short + advice };
}

function platesProblem(parts, bed) {
  const plates = Math.max(0, ...parts.map((part) => part.plate?.number ?? 0));
  if (plates <= MOST_PLATES) return null;
  return {
    code: "too-many-plates",
    objects: [],
    message: `The ${parts.length} trays take ${plates} plates on ${printableInWords(bed)}, ${plates - MOST_PLATES} more than the limit of ${MOST_PLATES}. Use a larger printer or a smaller drawer.`,
  };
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
  const notes = [];
  const problems = heightProblems(config);
  const isTiny = config.mode === "grid" && (cellsWithin(config.drawer.width) === 0 || cellsWithin(config.drawer.depth) === 0);
  if (isTiny) {
    problems.push({
      code: "drawer-under-grid",
      objects: [],
      message: `One grid unit needs ${text(outerOf(1))} each way, and the drawer is ${mm(config.drawer.width)} × ${text(config.drawer.depth)}.`,
    });
  }
  const oversize = isTiny ? [] : config.objects.map((object) => sizeProblem(object, config)).filter(Boolean);
  problems.push(...oversize);
  const isOversize = new Set(oversize.flatMap((own) => own.objects));
  const placeable = isTiny ? [] : config.objects.filter((object) => !isOversize.has(object.id));
  const layout = placeable.length > 0 ? layOut(config, placeable, {}) : { parts: [], left: [], grid: null, split: null };
  if (layout.left.length > 0) problems.push(overflowProblem({ ...config, objects: placeable }, layout.left, { isAlone: problems.length === 0 }));

  const parts = onPlates(layout.parts, bedFor(config));
  const crowded = platesProblem(parts, config.bed);
  if (crowded) problems.push(crowded);

  const height = trayHeight(config, notes);
  if (config.mode === "grid") notes.unshift(GRID_NOTE);
  const split = splitNote(config, layout);
  if (split) notes.unshift(split);
  const empty = emptyNote(layout.parts);
  if (empty) notes.push(empty);
  const plan = {
    mode: config.mode,
    drawer: config.drawer,
    height,
    floor: config.floor,
    wall: config.wall,
    corner: cornerFor(config.clearance, layout.parts),
    bed: config.bed,
    parts,
    grid: layout.grid,
  };
  return problems.length === 0 ? { fits: true, plan, notes } : { fits: false, plan, notes, problems };
}
