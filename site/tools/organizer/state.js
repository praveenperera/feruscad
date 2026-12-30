import { KEEPS, noArrangement, wantedSpots } from "./arrangement.js";
import {
  BEDS, CUSTOM_BED_ID, DRAWER_FIELDS, LIMITS, MAX_NAME_LENGTH, MAX_OBJECTS, MAX_ROWS, PRESETS, UNITS_PER_MM, exactEntry, formFor, isUnit, readCount, units,
} from "./config.js";

/* The form as text, for the link after the `#` and for the browser to keep, such as
 *   v=1&unit=in&drawer=762,330.2,101.6&printer=x1c&layout=exact&tray=1.6,1.6,2,auto&o=205,60,45,1,1,,0,Forks
 * An `o` is an object: length, width, height, quantity, turn, pocket depth, scoop and name.
 * Lengths are in millimeters in either unit. A `!` stands before text that is no number.
 *
 * A layout that somebody changed by hand makes it v=2, with the cuts between trays and one `c` for each compartment:
 *   v=2&…&across=253.3&back=165.1&c=1,1.6,1.6,0,1&c=2,69.2,1.6,1,2,80,190
 * A `c` is the number of its object, left, front, turned, and 0 for loose, 1 for locked or 2 for locked with a size,
 * which follows as width and depth. On the grid it counts cells, and always ends with width, depth and slots */

const PLAIN = "1";
const ARRANGED = "2";
const START_TRAY_HEIGHT = PRESETS[0].tray.height;
const MAX_TYPED = 40;

/** Text on one line. Half of an emoji has no place in a link, and becomes the sign for an unknown character */
const oneLine = (text) => text.replace(/[\p{Cc}\p{Z}]+/gu, " ").replace(/\p{Cs}/gu, "\uFFFD");

/** Invalid length/count text on one line without turning non-whitespace controls (such as U+0085) into spaces */
const oneLineEntry = (text) => text.replace(/[\t\n\v\f\r\p{Z}]+/gu, " ").replace(/[\p{Cc}\p{Cs}]/gu, "\uFFFD");

function written(value) {
  if (typeof value === "number") return String(value);
  const typed = [...oneLineEntry(value)].slice(0, MAX_TYPED).join("");
  return typed === "" ? "" : `!${encodeURIComponent(typed)}`;
}

const lengthText = (length) => String(length / UNITS_PER_MM);

function spotText({ object, count, x, y, isTurned, keeps, size }, mode) {
  const text = mode === "grid" ? String : lengthText;
  return [
    object + 1, text(x), text(y), Number(isTurned), KEEPS.indexOf(keeps),
    ...(size ? [text(size.w), text(size.d)] : []), ...(mode === "grid" ? [count] : []),
  ].join();
}

/** The spots of an arrangement that its objects still ask for. A quantity that is no number may come back */
function spotsFor({ objects }, arrangement) {
  return arrangement === null ? [] : wantedSpots(arrangement.spots, (at) => readCount(objects[at].quantity) ?? Infinity);
}

export function encodeForm(form) {
  const length = (entry) => written(exactEntry(entry, form.unit));
  const { drawer, tray, bed, objects } = form;
  const arrangement = form.arranged[form.mode];
  const spots = spotsFor(form, arrangement);
  const params = new URLSearchParams({
    v: spots.length > 0 ? ARRANGED : PLAIN,
    unit: form.unit,
    drawer: DRAWER_FIELDS.map((key) => length(drawer[key])).join(),
    printer: bed.id === CUSTOM_BED_ID ? [CUSTOM_BED_ID, ...DRAWER_FIELDS.map((key) => length(bed[key]))].join() : bed.id,
    layout: form.mode,
    tray: [length(tray.wall), length(tray.floor), length(tray.clearance), tray.heightMode === "custom" ? length(tray.height) : "auto"].join(),
  });
  if (!form.skipEmpty) params.set("empty", "print");
  for (const row of objects) {
    const quantity = written(readCount(row.quantity) ?? row.quantity);
    params.append("o", [
      length(row.length), length(row.width), length(row.height), quantity,
      Number(row.canTurn), length(row.pocketDepth), Number(row.hasScoop), oneLine(row.name),
    ].join());
  }
  if (spots.length > 0 && arrangement.cuts) {
    for (const [key, edges] of [["across", arrangement.cuts.x], ["back", arrangement.cuts.y]]) {
      if (edges.length > 0) params.set(key, edges.map(lengthText).join());
    }
  }
  for (const spot of spots) params.append("c", spotText(spot, form.mode));
  // these read well as they are, and a link may hold them
  return params.toString().replaceAll("%2C", ",").replaceAll("%21", "!");
}

class Unreadable extends Error {}

function refuse() {
  throw new Unreadable();
}

function entryFrom(text) {
  if (text === "") return "";
  if (text.startsWith("!")) {
    const typed = oneLineEntry(decodeURIComponent(text.slice(1)));
    return [...typed].length <= MAX_TYPED ? typed : refuse();
  }
  return /^-?\d{1,8}(?:\.\d{1,2})?$/.test(text) ? Number(text) : refuse();
}

const oneOf = (text, choices) => (Object.hasOwn(choices, text ?? "") ? choices[text] : refuse());
const listOf = (text, count) => {
  const list = (text ?? "").split(",");
  return list.length === count ? list : refuse();
};
const sidesFrom = (texts) => Object.fromEntries(DRAWER_FIELDS.map((key, at) => [key, entryFrom(texts[at])]));

function bedFrom(text = "") {
  if (BEDS.some((bed) => bed.id === text)) return { ...formFor(PRESETS[0]).bed, id: text };
  const [id, ...sides] = listOf(text, 4);
  return id === CUSTOM_BED_ID ? { id, ...sidesFrom(sides) } : refuse();
}

function trayFrom(text) {
  const [wall, floor, clearance, height] = listOf(text, 4);
  return {
    wall: entryFrom(wall),
    floor: entryFrom(floor),
    clearance: entryFrom(clearance),
    ...(height === "auto" ? { heightMode: "auto", height: START_TRAY_HEIGHT } : { heightMode: "custom", height: entryFrom(height) }),
  };
}

const FLAG = { 0: false, 1: true };

function objectFrom(text) {
  const [length, width, height, quantity, canTurn, pocketDepth, hasScoop, ...name] = text.split(",");
  if (name.length === 0 || name.join().length > MAX_NAME_LENGTH) refuse();
  return {
    name: oneLine(name.join()),
    length: entryFrom(length),
    width: entryFrom(width),
    height: entryFrom(height),
    quantity: entryFrom(quantity),
    canTurn: oneOf(canTurn, FLAG),
    pocketDepth: entryFrom(pocketDepth),
    hasScoop: oneOf(hasScoop, FLAG),
  };
}

/** A length of a layout, which only the page writes, so it has no text of its own */
function lengthFrom(text) {
  const length = /^\d{1,4}(?:\.\d{1,2})?$/.test(text) ? units(Number(text)) : refuse();
  return length <= units(LIMITS.drawerSide.max) ? length : refuse();
}
const wholeFrom = (text) => (/^\d{1,3}$/.test(text) ? Number(text) : refuse());

function edgesFrom(text) {
  if (text === null) return [];
  const edges = text.split(",").map(lengthFrom);
  return edges.every((edge, at) => edge > (edges[at - 1] ?? 0)) ? edges : refuse();
}

function spotFrom(text, mode) {
  const [object, x, y, isTurned, keeps, ...rest] = text.split(",");
  const isGrid = mode === "grid";
  const spot = { object: wholeFrom(object) - 1, isTurned: oneOf(isTurned, FLAG), keeps: oneOf(keeps, { ...KEEPS }) };
  const read = isGrid ? wholeFrom : lengthFrom;
  const hasSize = isGrid || spot.keeps === "size";
  if (rest.length !== (hasSize ? 2 : 0) + Number(isGrid)) refuse();
  const size = hasSize ? { w: read(rest[0]), d: read(rest[1]) } : null;
  const count = isGrid ? wholeFrom(rest[2]) : 1;
  if (count === 0 || (size && size.w * size.d === 0)) refuse();
  return { ...spot, count, x: read(x), y: read(y), size };
}

/** The layout by hand of a v=2 link, with no more spots than its objects ask for */
function arrangementFrom(params, mode, objects) {
  const texts = params.getAll("c");
  if (texts.length === 0 || texts.length > MAX_OBJECTS) refuse();
  const spots = texts.map((text) => spotFrom(text, mode));
  const counts = objects.map(() => 0);
  for (const { object, count } of spots) {
    if (object < 0 || object >= objects.length) refuse();
    counts[object] += count;
  }
  const isTooMany = counts.some((count, at) => count > (readCount(objects[at].quantity) ?? LIMITS.quantity.max));
  if (isTooMany) refuse();
  const [across, back] = [params.get("across"), params.get("back")];
  if (mode === "grid") return across === null && back === null ? { cuts: null, spots } : refuse();
  return { cuts: { x: edgesFrom(across), y: edgesFrom(back) }, spots };
}

/** The form that `encodeForm` wrote, or null for any other text */
export function decodeForm(text) {
  try {
    const params = new URLSearchParams(text);
    const rows = params.getAll("o");
    const version = params.get("v");
    if (![PLAIN, ARRANGED].includes(version) || !isUnit(params.get("unit")) || rows.length === 0 || rows.length > MAX_ROWS) return null;
    const mode = oneOf(params.get("layout"), { exact: "exact", grid: "grid" });
    const objects = rows.map(objectFrom);
    return {
      unit: params.get("unit"),
      drawer: sidesFrom(listOf(params.get("drawer"), 3)),
      tray: trayFrom(params.get("tray")),
      mode,
      skipEmpty: oneOf(params.get("empty") ?? "skip", { skip: true, print: false }),
      bed: bedFrom(params.get("printer") ?? ""),
      objects,
      arranged: version === ARRANGED ? { ...noArrangement(), [mode]: arrangementFrom(params, mode, objects) } : noArrangement(),
    };
  } catch (error) {
    // decodeURIComponent throws a URIError for a cut off escape
    if (error instanceof Unreadable || error instanceof URIError) return null;
    throw error;
  }
}

export const START_STATE = encodeForm(formFor(PRESETS[0]));

/** The preset that a form still equals, whatever its unit, printer and empty trays */
export function presetOf(form) {
  const own = encodeForm(form);
  return PRESETS.find((preset) => encodeForm(formFor(preset, form)) === own) ?? null;
}

/* ---- what the browser keeps. It can refuse, as in a private window, and then the page works without */

/** The form with both of its layouts by hand. The one out of sight takes a second line, as a link of its own */
export function keptText(form) {
  const other = { exact: "grid", grid: "exact" }[form.mode];
  return [encodeForm(form), ...(form.arranged[other] ? [encodeForm({ ...form, mode: other })] : [])].join("\n");
}

function readKept(text) {
  const [form, other] = text.split("\n").map(decodeForm);
  return form && other ? { ...form, arranged: { ...form.arranged, [other.mode]: other.arranged[other.mode] } } : form;
}

const KEYS = { current: "feruscad.organizer.design", replaced: "feruscad.organizer.replaced" };

function kept(key) {
  try {
    const text = localStorage.getItem(key);
    return text === null ? null : readKept(text);
  } catch {
    return null;
  }
}

export const loadKept = () => ({ current: kept(KEYS.current), replaced: kept(KEYS.replaced) });

export function keep({ current, replaced }) {
  try {
    localStorage.setItem(KEYS.current, keptText(current));
    if (replaced) localStorage.setItem(KEYS.replaced, keptText(replaced));
    else localStorage.removeItem(KEYS.replaced);
  } catch {
    // the link in the address bar still has everything
  }
}

/** What a hash asks for: nothing, a design, or a design that cannot be read. `#results` is a place on the page */
export function readHash(hash) {
  if (/^#?[\w-]*$/.test(hash)) return { kind: "none" };
  const form = decodeForm(hash.slice(1));
  return form ? { kind: "design", form } : { kind: "broken" };
}
