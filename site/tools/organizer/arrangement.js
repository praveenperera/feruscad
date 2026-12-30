/* The layout that somebody made by hand, one for each way to lay out a drawer:
 *   form.arranged = { exact: Arrangement | null, grid: Arrangement | null }     null packs everything
 *   Arrangement   = { cuts: { x, y } | null, spots: Spot[] }
 *   Spot          = { object, count, x, y, isTurned, keeps, size: { w, d } | null }
 *
 * `cuts` are the far edges of all trays but the last one, and only exact fit has them. `object` counts the rows of
 * the form from 0. A spot is the inside of one compartment, in hundredths of a millimeter from the front left corner
 * of the drawer, or a bin with `count` slots, in cells of the grid. A bin always has a size. A compartment has one only
 * with `size`, and otherwise gets it from its object */

/**
 * What stays when the rest of the design changes.
 * `nothing` stays as long as nobody needs its room. The other two are locked: `spot` in its place, and `size` with
 * the size that somebody gave it as well
 */
export const KEEPS = ["nothing", "spot", "size"];
export const isLocked = ({ keeps }) => keeps !== "nothing";

export const noArrangement = () => ({ exact: null, grid: null });

/** The spots that the quantities still ask for. The locked ones go first */
export function wantedSpots(spots, quantityOf) {
  const left = new Map();
  return [...spots.filter(isLocked), ...spots.filter((spot) => !isLocked(spot))].flatMap((spot) => {
    const room = left.get(spot.object) ?? quantityOf(spot.object);
    const count = Math.min(spot.count, room);
    left.set(spot.object, room - count);
    return count > 0 ? [{ ...spot, count }] : [];
  });
}

/** The same arrangement after the row `at` left the list of objects */
export function withoutObject(arrangement, at) {
  if (!arrangement) return null;
  const spots = arrangement.spots.filter((spot) => spot.object !== at)
    .map((spot) => (spot.object > at ? { ...spot, object: spot.object - 1 } : spot));
  return spots.length > 0 ? { ...arrangement, spots } : null;
}

/** Steps back and forward through the arrangements of one way to lay out */
const MOST_STEPS = 60;
export const emptyHistory = () => ({ past: [], future: [] });
export const remember = ({ past }, now) => ({ past: [...past, now].slice(-MOST_STEPS), future: [] });
export function stepBack({ past, future }, now) {
  return past.length === 0 ? null : { arrangement: past.at(-1), history: { past: past.slice(0, -1), future: [now, ...future] } };
}
export function stepForward({ past, future }, now) {
  return future.length === 0 ? null : { arrangement: future[0], history: { past: [...past, now], future: future.slice(1) } };
}
export const historyWithout = ({ past, future }, at) => ({
  past: past.map((own) => withoutObject(own, at)),
  future: future.map((own) => withoutObject(own, at)),
});
