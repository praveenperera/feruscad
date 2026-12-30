// What the page of the 3D viewer computes without a screen. `cargo test` runs it where there is a Node

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";

const file = fileURLToPath(new URL("../src/viewer/state.js", import.meta.url));
const FCAD = new Function(`${readFileSync(file, "utf8")}\nreturn FCAD;`)();

const near = (one, other) => {
  assert.equal(one.length, other.length);
  one.forEach((value, i) => assert.ok(Math.abs(value - other[i]) < 1e-6, `${one} is not ${other}`));
};

const crank = {
  kind: "motion", name: "crank", unit: "deg", from: 0, to: 90,
  movers: [{ parts: [1, 2], moves: [{ turn: { through: [10, 0, 0], axis: [0, 0, 1], ratio: 1 } }] }]
};
const order = {
  kind: "assembly", name: "Assembly order",
  steps: [
    { name: "inner", parts: [1], toward: [0, 0, -1], distance: 40 },
    { name: "lid", parts: [2], toward: [0, 0, -1], distance: 20 }
  ]
};

test("names behind the # split at the commas before they are decoded", () => {
  const own = FCAD.readHash("#hide=lid%2C%20left,base&ghost=a%26b,c%3Dd");
  assert.deepEqual(own.hide, ["lid, left", "base"]);
  assert.deepEqual(own.ghost, ["a&b", "c=d"]);
});

test("what the page writes behind the # is what it reads", () => {
  const names = ["lid, left", "base", "50%", "a&b=c#d", "größe"];
  const own = {
    mode: "plate", plate: 3, look: "front", up: "y", explode: 42.5,
    cut: { axis: 1, keeps: "+", percent: 30 }, track: { number: 2, percent: 12.5 }, hide: names, ghost: ["x,y"]
  };
  assert.deepEqual(FCAD.readHash(FCAD.writeHash(own)), own);
  assert.equal(FCAD.writeHash({ mode: "assembled", look: "iso", up: "z", explode: 0, hide: [], ghost: [] }), "");
});

test("old positions and fractions stay distinct from playback percentages", () => {
  const old = FCAD.readHash("#cut=z:12&explode=0.4&hide=lid&hide=base");
  assert.deepEqual(old, { cut: { axis: 2, at: 12 }, explode: 40, hide: ["lid", "base"] });
  const percent = FCAD.readHash("#cut=z:12%&explode=0.4%&track=1:25");
  assert.deepEqual(percent, { cut: { axis: 2, keeps: null, percent: 12 }, explode: 0.4, track: { number: 1, percent: 25 } });
  for (const state of [old, percent]) assert.deepEqual(FCAD.readHash(FCAD.writeHash(state)), state);
});

test("an address that makes no sense changes nothing", () => {
  assert.deepEqual(FCAD.readHash(""), {});
  assert.deepEqual(FCAD.readHash("#view=nowhere&cut=w:3&cut=x:much&explode=lots&up=x&track=0&what&=5"), {});
  assert.deepEqual(FCAD.readHash("#hide=100%"), { hide: ["100%"] });
  assert.deepEqual(FCAD.readHash("#cut=z&explode=900"), { cut: { axis: 2, keeps: null, percent: 50 }, explode: 100 });
});

test("a part turns around its own axis, and all pieces of it do", () => {
  const start = FCAD.placesAt(crank, 0);
  near(start[1], FCAD.identity());
  const end = FCAD.placesAt(crank, 1);
  near(FCAD.pointAt(end[1], [15, 0, 3]), [10, 5, 3]);
  assert.deepEqual(end[1], end[2]);
  assert.equal(end[0], undefined);
  assert.equal(FCAD.toldAt(crank, 0.5), "45°");
});

test("moves go one after the other", () => {
  const screw = {
    ...crank, movers: [{ parts: [0], moves: [
      { slide: { along: [1, 0, 0], ratio: 0.1 } }, { turn: { through: [0, 0, 0], axis: [0, 0, 1], ratio: 1 } }
    ] }]
  };
  near(FCAD.pointAt(FCAD.placesAt(screw, 1)[0], [1, 0, 0]), [0, 10, 0]);
});

test("a path goes through its places, and evenly between them, whichever way the drive goes", () => {
  const quarter = [0, 1, 0, 0, -1, 0, 0, 0, 0, 0, 1, 0, 4, 0, 0, 1];
  const places = [{ at: 0, mat: FCAD.identity() }, { at: 10, mat: quarter }];
  const there = { ...crank, unit: "mm", from: 0, to: 10, movers: [{ parts: [0], path: { middle: [0, 0, 0], places } }] };
  const back = { ...there, from: 10, to: 0, movers: [{ parts: [0], path: { middle: [0, 0, 0], places: [...places].reverse() } }] };
  near(FCAD.placesAt(there, 1)[0], quarter);
  near(FCAD.placesAt(back, 0)[0], quarter);
  for (const track of [there, back]) {
    const mid = FCAD.placesAt(track, 0.5)[0];
    near(FCAD.pointAt(mid, [0, 0, 0]), [2, 0, 0]);
    near(FCAD.pointAt(mid, [1, 0, 0]), [2 + Math.SQRT1_2, Math.SQRT1_2, 0]);
  }
  assert.equal(FCAD.toldAt(there, 0.25), "2.5 mm");
});

test("places at one and the same value of the drive never lose a part", () => {
  const moved = (x) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, 0, 0, 1];
  const along = (from, to, ...places) =>
    ({ ...crank, unit: "mm", from, to, movers: [{ parts: [0], path: { middle: [0, 0, 0], places } }] });
  const at = (at, x) => ({ at, mat: moved(x) });
  const x = (track, time) => {
    const mat = FCAD.placesAt(track, time)[0];
    assert.ok(mat.every(Number.isFinite), `${mat}`);
    return mat[12];
  };
  const doubled = along(0, 2, at(0, 0), at(0, 1), at(1, 3), at(1, 4), at(2, 6), at(2, 7));
  near([0, 0.25, 0.5, 0.75, 1].map((time) => x(doubled, time)), [0, 2, 3, 5, 6]);
  const back = along(2, 0, at(2, 7), at(2, 6), at(1, 4), at(1, 3), at(0, 1), at(0, 0));
  [0, 0.25, 0.5, 0.75, 1].forEach((time) => x(back, time));
  // a range that is too short to tell its ends apart, and a path of one place
  near([0, 0.5, 1].map((time) => x(along(1, 1 + 1e-9, at(1, 2), at(1, 2)), time)), [2, 2, 2]);
  assert.equal(x(along(0, 1, at(0, 5)), 0.5), 5);
});

test("a drive that goes nowhere is at home only at 0", () => {
  assert.equal(FCAD.homeOf({ ...crank, from: 0, to: 0 }), 0);
  assert.equal(FCAD.homeOf({ ...crank, from: 5, to: 5 }), null);
});

test("parts go in one after the other, each along its own way", () => {
  const heights = (time) => [1, 2].map((part) => FCAD.placesAt(order, time)[part][14]);
  near(heights(0), [40, 32]);
  near(heights(0.5), [20, 26]);
  near(heights(1), [0, 20]);
  near(heights(1.5), [0, 10]);
  near(heights(2), [0, 0]);
  assert.equal(FCAD.toldAt(order, 0), "Step 1/2 · inner");
  assert.equal(FCAD.toldAt(order, 1), "Step 2/2 · lid");
  assert.equal(FCAD.toldAt(order, 2), "Assembled");
});

test("a motion comes back, a whole turn goes on, and an assembly ends", () => {
  const back = FCAD.advance(crank, 0.9, 1, 1);
  near([back.time, back.way], [0.85, -1]);
  const on = FCAD.advance({ ...crank, to: 720 }, 0.9, 1, 1);
  near([on.time, on.way], [0.15, 1]);
  const geared45 = {
    kind: "motion", name: "gears", unit: "deg", from: 0, to: 360,
    movers: [
      { parts: [1], moves: [{ turn: { through: [0, 0, 0], axis: [0, 0, 1], ratio: 1 } }] },
      { parts: [2], moves: [{ turn: { through: [63, 0, 0], axis: [0, 0, 1], ratio: -18 / 45 } }] },
    ],
  };
  const gearedBack = FCAD.advance(geared45, 0.9, 1, 1);
  near([gearedBack.time, gearedBack.way], [0.85, -1]);
  const gearedMatched = {
    ...geared45,
    movers: [
      geared45.movers[0],
      { parts: [2], moves: [{ turn: { through: [63, 0, 0], axis: [0, 0, 1], ratio: -1 } }] },
    ],
  };
  const gearedOn = FCAD.advance(gearedMatched, 0.9, 1, 1);
  near([gearedOn.time, gearedOn.way], [0.15, 1]);
  assert.deepEqual(FCAD.advance(order, 1.9, 1, 1), { time: 2, way: 1, ends: true });
  assert.equal(FCAD.homeOf({ ...crank, from: -30, to: 90 }), 0.25);
  assert.equal(FCAD.homeOf({ ...crank, from: 30, to: 90 }), null);
  assert.equal(FCAD.homeOf(order), 2);
});

test("a camera for Y up turns the whole view, and a ghost shows only its creases", () => {
  assert.deepEqual(FCAD.oriented([1, 2, 3], "z"), [1, 2, 3]);
  near(FCAD.oriented([0, 0, 1], "y"), [0, 1, 0]);
  near(FCAD.oriented([0, -1, 0], "y"), [0, 0, 1]);
  // two triangles of one square share the edge from 0 to 2
  const edges = FCAD.creases([0, 1, 2, 0, 2, 3]);
  assert.equal(edges.length, 8);
  assert.ok(!edges.some((own, i) => i % 2 === 0 && own === 0 && edges[i + 1] === 2));
});

test("returning explode to assembled clears explode from the hash while keeping other view state", () => {
  assert.equal(FCAD.clampExplode(-10), 0);
  assert.equal(FCAD.clampExplode(140), 100);
  assert.equal(FCAD.clampExplode("bad"), 0);
  const exploded = FCAD.readHash("#view=front&explode=65%&track=1:60&hide=lid");
  assert.equal(exploded.explode, 65);
  assert.deepEqual(exploded.track, { number: 1, percent: 60 });
  const clearedExplode = FCAD.withExplode(exploded, 0);
  assert.equal(clearedExplode.explode, undefined);
  assert.equal(FCAD.writeHash(clearedExplode), "#view=front&track=1:60&hide=lid");
  const assembled = FCAD.reassembled(exploded);
  assert.equal(assembled.explode, undefined);
  assert.equal(assembled.track, undefined);
  assert.equal(FCAD.writeHash(assembled), "#view=front&hide=lid");
  assert.deepEqual(FCAD.readHash(FCAD.writeHash(assembled)), { look: "front", hide: ["lid"] });
  const reexploded = FCAD.withExplode(assembled, 40);
  assert.equal(FCAD.writeHash(reexploded), "#view=front&explode=40%&hide=lid");
});

test("the numbers beside the model are in the link only when they show", () => {
  assert.equal(FCAD.writeHash({ mode: "assembled", look: "iso", up: "z", explode: 0, dims: true, hide: [], ghost: [] }), "#dims=on");
  assert.deepEqual(FCAD.readHash("#dims=on&view=top"), { dims: true, look: "top" });
  assert.deepEqual(FCAD.readHash("#dims=perhaps"), {});
});

test("a box fits its view, touches one side of it, and has as much room above as below", () => {
  const box = [-90, -60, 0, 90, 60, 45];
  const basis = FCAD.basisOf(-0.6, 0.45, "z");
  const seen = ({ target, dist }) => {
    const sides = [Infinity, -Infinity, Infinity, -Infinity];
    for (const x of [box[0], box[3]]) for (const y of [box[1], box[4]]) for (const z of [box[2], box[5]]) {
      const own = [x - target[0], y - target[1], z - target[2]];
      const away = dist - FCAD.dot(own, basis.back);
      const at = [FCAD.dot(own, basis.right) / away, FCAD.dot(own, basis.up) / away];
      sides[0] = Math.min(sides[0], at[0]); sides[1] = Math.max(sides[1], at[0]);
      sides[2] = Math.min(sides[2], at[1]); sides[3] = Math.max(sides[3], at[1]);
    }
    return sides;
  };
  const wide = seen(FCAD.fitBox(box, basis, 0.8, 0.2));
  near(wide.slice(2), [-0.2, 0.2]);
  assert.ok(wide[1] < 0.8 && Math.abs(wide[0] + wide[1]) < 1e-6);
  const slim = seen(FCAD.fitBox(box, basis, 0.2, 0.8));
  near(slim.slice(0, 2), [-0.2, 0.2]);
  assert.ok(slim[3] < 0.8 && Math.abs(slim[2] + slim[3]) < 1e-6);
  const far = FCAD.fitBox(box, basis, 0.8, 0.2, 5000);
  assert.equal(far.dist, 5000);
  const small = seen(far);
  near([small[0] + small[1], small[2] + small[3]], [0, 0]);
});

test("sizes are width, depth and height as they stand, and a box around boxes holds them all", () => {
  const lying = [0, 0, 0, 180, 45, 120];
  assert.deepEqual(FCAD.sizeOf(FCAD.standing(lying, "y")), [180, 120, 45]);
  assert.deepEqual(FCAD.sizeOf(FCAD.standing(lying, "z")), [180, 45, 120]);
  assert.deepEqual(FCAD.joined([[0, 0, 0, 1, 2, 3], [-4, 1, 1, 0, 9, 2]]), [-4, 0, 0, 1, 9, 3]);
});

test("the view turns the short way around", () => {
  near([FCAD.turnTo(3, -3)], [2 * Math.PI - 6]);
  near([FCAD.turnTo(0.5, 0.5 + 4 * Math.PI)], [0]);
});

test("a page gives its model to another, and a page without one gives nothing", () => {
  const data = { title: "box", parts: [{ name: "lid; \"left\"" }], plates: [], tracks: [], assembledBounds: [0, 0, 0, 1, 1, 1] };
  const page = (own) => `<script>\n  var DATA = ${own};\n  var BIN_B64 = "AAEC";\n</script>`;
  assert.deepEqual(FCAD.readPage(page(JSON.stringify(data))), { data, bin: "AAEC" });
  assert.equal(FCAD.readPage("<p>No viewer</p>"), null);
  assert.equal(FCAD.readPage(page("{broken")), null);
  assert.equal(FCAD.readPage(page(JSON.stringify({ ...data, parts: [] }))), null);
});
