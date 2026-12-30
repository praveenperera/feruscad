import { OPENING_LENGTHS, SHAPES, WALLS, openingField } from "./config.js";

const node = (tag, properties = {}, ...children) => {
  const own = Object.assign(document.createElement(tag), properties);
  own.append(...children);
  return own;
};

const FIELD_NAMES = { width: "Width", height: "Height", diameter: "Diameter", depth: "Depth", at: "Position", above: "Above board" };
const wallOf = (id) => WALLS.find((own) => own.id === id);
const shapeOf = (id) => SHAPES.find((own) => own.id === id);

function choice(id, name, label, choices, onPick) {
  const labelId = openingField(id, `${name}-label`);
  const radios = choices.map((own) => {
    const radio = node("input", { type: "radio", name: openingField(id, name), value: own.id });
    radio.addEventListener("change", () => onPick(own.id));
    return radio;
  });
  const segments = node("div", { className: "gen-segments" }, ...radios.map((radio, i) => node("label", {}, radio, node("span", { textContent: choices[i].name }))));
  segments.setAttribute("role", "radiogroup");
  segments.setAttribute("aria-labelledby", labelId);
  return {
    element: node("div", { className: "gen-field" }, node("span", { id: labelId, textContent: label }), segments),
    pick: (value) => radios.forEach((radio) => { radio.checked = radio.value === value; }),
  };
}

function lengthField(id, key, onText) {
  const input = node("input", { id: openingField(id, key), type: "text" });
  // the keypad for decimals of a phone has no minus sign
  if (OPENING_LENGTHS[key].min >= 0) input.inputMode = "decimal";
  input.addEventListener("input", () => onText(key, input.value));
  const unit = node("i");
  const element = node("label", { className: "gen-field", htmlFor: input.id }, node("span", { textContent: FIELD_NAMES[key] }), node("span", { className: "gen-unit" }, input, unit));
  return { key, element, input, unit };
}

/** One opening of the list. Its fields stay in the page while somebody types, and only show what its shape needs */
function createRow(id, { onChoice, onText, onRemove }) {
  const number = node("b");
  const name = node("span");
  const sizes = node("small");
  const walls = choice(id, "wall", "Wall", WALLS, (wall) => onChoice(id, { wall }));
  const shapes = choice(id, "shape", "Shape", SHAPES, (shape) => onChoice(id, { shape }));
  const fields = Object.keys(FIELD_NAMES).map((key) => lengthField(id, key, (own, text) => onText(id, own, text)));
  const note = node("p", { className: "gen-note" });
  const remove = node("button", { type: "button", className: "wb-btn wb-reset", textContent: "Remove" });
  remove.addEventListener("click", () => onRemove(id));
  const grid = node("div", { className: "gen-fields two" }, ...fields.map((own) => own.element));
  const details = node("details", { className: "pb-opening", name: "opening" },
    node("summary", {}, number, name, sizes),
    node("div", { className: "pb-part" },
      walls.element, shapes.element,
      grid,
      node("div", { className: "pb-opening-end" }, note, remove)));
  const element = node("li", {}, details);

  function draw({ wall, shape, lengths }, { index, count, unit, size, reach }) {
    const kind = shapeOf(shape);
    const { positive } = wallOf(wall);
    number.textContent = String(index + 1);
    number.hidden = count === 1;
    name.textContent = `${wallOf(wall).name} wall`;
    const shown = kind.lengths.filter((key) => key !== "at" && key !== "above").map((key) => lengths[key].length);
    sizes.textContent = `${kind.name}${shown.includes(null) ? "" : `, ${size(...shown)}`}`;
    grid.className = `gen-fields ${kind.lengths.length === 3 ? "three" : "two"}`;
    walls.pick(wall);
    shapes.pick(shape);
    for (const { key, element: field, input, unit: suffix } of fields) {
      field.hidden = !kind.lengths.includes(key);
      if (input !== document.activeElement || input.value !== lengths[key].text) input.value = lengths[key].text;
      suffix.textContent = unit;
    }
    const height = shape === "notch"
      ? reach && ` It is cut from the rim ${reach}.`
      : " Above board is from the top of the board to the bottom edge of the opening.";
    note.textContent = `Position runs from the middle of the wall ${positive}.${height}`;
    remove.ariaLabel = count === 1 ? "Remove the opening" : `Remove opening ${index + 1}`;
  }

  return { element, details, draw };
}

/** The list of openings. `draw` keeps it in step with the form */
export function createOpenings(list, handlers) {
  const rows = new Map();

  function draw(openings, context) {
    for (const [id, row] of rows) {
      if (openings.some((own) => own.id === id)) continue;
      row.element.remove();
      rows.delete(id);
    }
    openings.forEach((opening, index) => {
      let row = rows.get(opening.id);
      if (!row) {
        row = createRow(opening.id, handlers);
        rows.set(opening.id, row);
        list.append(row.element);
      }
      row.draw(opening, { index, count: openings.length, unit: context.unit, size: context.size, reach: context.reachOf(opening.id) });
    });
    list.hidden = openings.length === 0;
  }

  /** Opens an opening, which closes the one that was open */
  function open(id) {
    for (const [own, { details }] of rows) details.open = own === id;
  }

  return { draw, open, focus: (id) => rows.get(id)?.details.querySelector("summary").focus() };
}
