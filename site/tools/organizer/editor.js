import { isLocked } from "./arrangement.js";
import { entryText, measure, readCount, readLengthText } from "./config.js";
import {
  SIDES, canRotate, drop, edgeOfSide, moveCut, moveToTray, nudge, pullSide, rotate, setLock, setSize, sizeRange, spotAt, trayChoices, trayOf,
} from "./edits.js";
import { drawDrag, tintOf } from "./plan.js";

/** In pixels. A press that moves less is a click */
const LEAST_DRAG = 4;
const SNAP = 8;
const REACH = 40;
const LARGE_STEP = 10;
const ARROWS = { ArrowLeft: { x: -1, y: 0 }, ArrowRight: { x: 1, y: 0 }, ArrowUp: { x: 0, y: 1 }, ArrowDown: { x: 0, y: -1 } };

const byId = (id) => document.getElementById(id);

/**
 * Moves, turns, resizes and locks compartments in the plan. `onChange` gets each new arrangement, and has to come back
 * with `show` for the board and the drawing of it
 */
export function createEditor({ onChange, redraw }) {
  const host = byId("plan");
  let board = null;
  let view = null;
  let selected = null;
  /* one of
   *   idle
   *   pressed   a pointer is down on `target`, and has not moved far enough yet
   *   dragging  `made` is what letting go would do */
  let hold = { kind: "idle" };
  let hasTakenClick = false;

  const say = (text) => { byId("spot-status").textContent = text; };
  const sayPlace = () => say(selected && !selected.hasRoom ? "Does not fit here. Move or unlock it." : "");

  function apply(made) {
    if (made.ok) {
      selected = made.spot ?? selected;
      onChange(made.arrangement);
    }
    if (made.text) say(made.text);
  }

  const sizeText = (length) => (board.isGrid ? String(length) : entryText(length / 100, board.config.unit));

  function drawTools() {
    const own = selected;
    byId("spot").hidden = !own;
    byId("spot-hint").hidden = own !== null || board === null;
    if (!own) {
      if (board) byId("spot-hint").textContent = `Select a ${board.isGrid ? "bin" : "compartment"} to move, resize or lock it.`;
      return;
    }
    const number = byId("spot-number");
    number.textContent = String(own.object.index + 1);
    number.style.setProperty("--tint", tintOf(own.object.index));
    byId("spot-name").textContent = own.object.name;
    byId("spot-lock").textContent = isLocked(own) ? "Unlock" : "Lock";
    byId("spot-rotate").disabled = !canRotate(own);
    byId("spot-rotate").title = own.object.canTurn ? "" : "Turn is off for this object";
    byId("spot-sizes").hidden = !own.hasRoom;
    if (own.hasRoom) {
      for (const length of ["w", "d"]) {
        const { min, max } = sizeRange(board, own, length);
        byId(length === "w" ? "spot-width" : "spot-depth").value = sizeText(own[length]);
        byId("spot").querySelector(`[data-size="${length}"][data-step="-1"]`).disabled = own[length] <= min;
        byId("spot").querySelector(`[data-size="${length}"][data-step="1"]`).disabled = own[length] >= max;
      }
      for (const words of byId("spot-sizes").querySelectorAll("[data-unit]")) words.textContent = board.isGrid ? "units" : board.config.unit;
    }
    byId("spot-tray-field").hidden = board.trays.length < 2;
    if (board.trays.length > 1) {
      const at = trayOf(board, own);
      byId("spot-tray").replaceChildren(
        ...(at < 0 ? [new Option("Choose a tray", "-1", true, true)] : []),
        ...trayChoices(board).map((tray) => new Option(tray.text, String(tray.at), false, tray.at === at)),
      );
    }
  }

  function select(spot, { hasFocus = false } = {}) {
    if (spot === selected) return;
    selected = spot;
    sayPlace();
    redraw();
    if (hasFocus) host.querySelector(".plan-spot[aria-pressed=true]")?.focus({ preventScroll: true });
  }

  /* ---- a pointer */

  function targetOf(event, point) {
    const node = event.target.closest?.("[data-side], [data-cut], [data-spot]");
    if (!node) return null;
    if (node.dataset.side) {
      const side = SIDES[node.dataset.side];
      return { kind: "side", side: node.dataset.side, spot: selected, axis: side.axis, edge: edgeOfSide(selected, side), start: point };
    }
    if (node.dataset.cut) {
      const [axis, at] = [node.dataset.cut[0], Number(node.dataset.cut.slice(1))];
      return { kind: "cut", cut: { axis, at }, axis, edge: board.cuts[axis][at], start: point };
    }
    const spot = board.spots[Number(node.dataset.spot)];
    return { kind: "spot", spot, from: { x: point.x - spot.x, y: point.y - spot.y } };
  }

  /** Where the edge in hand goes. The pointer may hold it from some way off, so only how far it moves counts */
  const edgeAt = ({ axis, edge, start }, point) => edge + (point[axis] - start[axis]);

  function makeOf({ target }, point) {
    const snap = SNAP / view.pixels;
    if (target.kind === "side") {
      return pullSide(board, target.spot, target.side, edgeAt(target, point), { snap });
    }
    if (target.kind === "cut") return moveCut(board, target.cut, edgeAt(target, point));
    const wanted = { x: point.x - target.from.x, y: point.y - target.from.y };
    return drop(board, target.spot, wanted, point, { snap, reach: REACH / view.pixels });
  }

  function edgeOf({ cut }, made) {
    const edge = (made.ok ? made.arrangement : board).cuts[cut.axis][cut.at];
    const { area, pixels } = view;
    const x = area.x + edge * pixels;
    const y = area.y + area.h - edge * pixels;
    return cut.axis === "x" ? { x1: x, x2: x, y1: area.y, y2: area.y + area.h } : { x1: area.x, x2: area.x + area.w, y1: y, y2: y };
  }

  function drawHold() {
    if (hold.kind !== "dragging") return;
    const { target, point, made } = hold;
    const others = made.ok ? made.others : [];
    const { size } = measure(board.config.unit);
    if (target.kind === "spot") {
      const own = view.box(target.spot);
      const from = view.box({ ...target.spot, x: 0, y: 0 });
      const step = view.box({ ...target.spot, x: 1, y: 1 });
      const held = {
        ...own,
        x: from.x + (step.x - from.x) * (point.x - target.from.x),
        y: from.y + (step.y - from.y) * (point.y - target.from.y),
      };
      const isRefused = !made.ok && made.text !== "";
      drawDrag(view, { held, goal: made.ok ? made.spot : null, others, isRefused, words: isRefused ? "No room" : target.spot.object.name });
      host.dataset.drag = isRefused ? "refused" : "moving";
      return;
    }
    if (target.kind === "side") {
      const goal = made.ok ? made.spot : target.spot;
      const words = board.isGrid ? `${goal.w} × ${goal.d}` : size(goal.w, goal.d);
      drawDrag(view, { goal, others, words });
    } else drawDrag(view, { others, edge: edgeOf(target, made) });
    host.dataset.drag = "pulling";
  }

  function letGo() {
    if (hold.frame) cancelAnimationFrame(hold.frame);
    hold = { kind: "idle" };
    delete host.dataset.drag;
    view?.live.replaceChildren();
  }

  const distance = (point) => ({ x: point.at.x - hold.start.x, y: point.at.y - hold.start.y });
  const isClick = (point) => Math.hypot(distance(point).x, distance(point).y) < LEAST_DRAG;

  function follow(event) {
    const point = view.point(event);
    if (hold.kind === "pressed") {
      const { axis } = hold.target;
      // a side and a split only go one way
      if (axis ? Math.abs(distance(point)[axis]) < LEAST_DRAG : isClick(point)) return;
      say("");
      hold = { kind: "dragging", target: hold.target, pointer: hold.pointer, point, made: null, frame: 0 };
    }
    hold.point = point;
    hold.frame ||= requestAnimationFrame(() => {
      hold.frame = 0;
      hold.made = makeOf(hold, hold.point);
      drawHold();
    });
  }

  host.addEventListener("pointerdown", (event) => {
    hasTakenClick = false;
    if (!board || !event.isPrimary || event.button !== 0 || hold.kind !== "idle") return;
    const point = view.point(event);
    const target = targetOf(event, point);
    // a finger scrolls the page until it is on the selected compartment
    if (!target || (event.pointerType === "touch" && target.kind === "spot" && target.spot !== selected)) return;
    host.setPointerCapture(event.pointerId);
    hold = { kind: "pressed", target, pointer: event.pointerId, start: point.at };
  });
  // touch-action does not reach the shapes of a drawing in every browser
  host.addEventListener("touchstart", (event) => {
    if (hold.kind !== "idle") event.preventDefault();
  }, { passive: false });
  host.addEventListener("pointermove", (event) => {
    if (hold.pointer === event.pointerId) follow(event);
  });
  host.addEventListener("pointerup", (event) => {
    if (hold.pointer !== event.pointerId) return;
    hasTakenClick = true;
    const { kind, target } = hold;
    const point = view.point(event);
    const made = kind === "dragging" ? makeOf(hold, point) : null;
    const hasClicked = kind === "pressed" && isClick(point);
    letGo();
    if (made) {
      if (target.kind === "spot") selected = target.spot;
      apply(made);
      if (!made.ok) redraw();
    } else if (!hasClicked) return;
    else if (target.kind === "spot") select(target.spot, { hasFocus: true });
    else if (target.kind === "side") select(spotAt(board, point) ?? selected, { hasFocus: true });
  });
  host.addEventListener("pointercancel", letGo);
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || hold.kind === "idle") return;
    letGo();
    hasTakenClick = true;
  });
  host.addEventListener("click", (event) => {
    if (hasTakenClick || !board) {
      hasTakenClick = false;
      return;
    }
    const target = targetOf(event, view.point(event));
    select(target?.kind === "spot" ? target.spot : null, { hasFocus: true });
  });

  /* ---- keys */

  function pressOnCut(event, name) {
    const step = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const cut = { axis: name[0], at: Number(name.slice(1)) };
    apply(moveCut(board, cut, board.cuts[cut.axis][cut.at] + step * board.step * (event.shiftKey ? LARGE_STEP : 1)));
  }

  host.addEventListener("keydown", (event) => {
    if (!board || event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === "Escape") {
      if (hold.kind === "idle") select(null);
      return;
    }
    const node = event.target.closest("[data-spot], [data-cut]");
    if (!node || hold.kind !== "idle") return;
    if (node.dataset.cut) {
      pressOnCut(event, node.dataset.cut);
      return;
    }
    const spot = board.spots[Number(node.dataset.spot)];
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      select(spot === selected ? null : spot);
      return;
    }
    const way = ARROWS[event.key];
    if (!way || spot !== selected) return;
    event.preventDefault();
    apply(nudge(board, spot, way, event.shiftKey && !board.isGrid ? LARGE_STEP : 1, { maySwap: !event.repeat }));
  });

  /* ---- the tools beside the plan */

  byId("spot-lock").addEventListener("click", () => apply(setLock(board, selected, !isLocked(selected))));
  byId("spot-rotate").addEventListener("click", () => apply(rotate(board, selected)));
  byId("spot-tray").addEventListener("change", (event) => {
    apply(moveToTray(board, selected, Number(event.target.value)));
    drawTools();
  });
  for (const button of document.querySelectorAll("#spot [data-step]")) {
    button.addEventListener("click", () => {
      const { size, step } = button.dataset;
      apply(setSize(board, selected, size, selected[size] + Number(step) * board.step));
    });
  }
  for (const input of document.querySelectorAll("#spot input")) {
    const length = input.dataset.size;
    input.addEventListener("change", () => {
      const typed = board.isGrid ? readCount(input.value) : readLengthText(input.value, board.config.unit);
      if (typed !== null) apply(setSize(board, selected, length, typed));
      else say(board.isGrid ? "A size needs a whole number of units." : "That is not a size.");
      drawTools();
    });
    input.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
      event.preventDefault();
      apply(setSize(board, selected, length, selected[length] + (event.key === "ArrowUp" ? 1 : -1) * board.step));
    });
  }

  return {
    say,
    /** The compartment that stays selected on another board, which is the nearest of its object if it moved */
    selectedOn(next) {
      const far = (spot) => Math.hypot(spot.x - selected.x, spot.y - selected.y);
      selected = selected && (next.spots.filter((spot) => spot.object.id === selected.object.id).sort((a, b) => far(a) - far(b))[0] ?? null);
      return selected;
    },
    show(next, drawing) {
      if (next !== board) sayPlace();
      letGo();
      board = next;
      view = drawing;
      drawTools();
    },
    hide() {
      letGo();
      board = null;
      selected = null;
      say("");
      drawTools();
    },
  };
}
