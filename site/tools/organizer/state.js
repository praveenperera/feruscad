import {
  BEDS, CUSTOM_BED_ID, DRAWER_FIELDS, MAX_NAME_LENGTH, MAX_ROWS, PRESETS, exactEntry, formFor, isUnit, readCount,
} from "./config.js";

/* The form as text, for the link after the `#` and for the browser to keep, such as
 *   v=1&unit=in&drawer=762,330.2,101.6&printer=x1c&layout=exact&tray=1.6,1.6,2,auto&o=205,60,45,1,1,,0,Forks
 * An `o` is an object: length, width, height, quantity, turn, pocket depth, scoop and name.
 * Lengths are in millimeters in either unit. A `!` stands before text that is no number */

const VERSION = "1";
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

export function encodeForm(form) {
  const length = (entry) => written(exactEntry(entry, form.unit));
  const { drawer, tray, bed, objects } = form;
  const params = new URLSearchParams({
    v: VERSION,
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

/** The form that `encodeForm` wrote, or null for any other text */
export function decodeForm(text) {
  try {
    const params = new URLSearchParams(text);
    const rows = params.getAll("o");
    if (params.get("v") !== VERSION || !isUnit(params.get("unit")) || rows.length === 0 || rows.length > MAX_ROWS) return null;
    return {
      unit: params.get("unit"),
      drawer: sidesFrom(listOf(params.get("drawer"), 3)),
      tray: trayFrom(params.get("tray")),
      mode: oneOf(params.get("layout"), { exact: "exact", grid: "grid" }),
      skipEmpty: oneOf(params.get("empty") ?? "skip", { skip: true, print: false }),
      bed: bedFrom(params.get("printer") ?? ""),
      objects: rows.map(objectFrom),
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

const KEYS = { current: "feruscad.organizer.design", replaced: "feruscad.organizer.replaced" };

function kept(key) {
  try {
    const text = localStorage.getItem(key);
    return text === null ? null : decodeForm(text);
  } catch {
    return null;
  }
}

export const loadKept = () => ({ current: kept(KEYS.current), replaced: kept(KEYS.replaced) });

export function keep({ current, replaced }) {
  try {
    localStorage.setItem(KEYS.current, encodeForm(current));
    if (replaced) localStorage.setItem(KEYS.replaced, encodeForm(replaced));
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
