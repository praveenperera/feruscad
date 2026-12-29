import assert from "node:assert/strict";
import { readFileSync, statSync } from "node:fs";
import { resolve } from "node:path";
import { gunzipSync } from "node:zlib";
import { loadModelWasm } from "../../../site/demos/model-worker.js";
import { SupersededError, createModelClient } from "../../../site/demos/model-client.js";

const wasmGzPath = resolve(process.argv[2] || "site/demos/feruscad_model.wasm.gz");
const gzBytes = readFileSync(wasmGzPath);
assert.ok(gzBytes.byteLength < 25 * 1024 * 1024, `WASM gzip exceeds 25 MiB Cloudflare limit: ${gzBytes.byteLength}`);
const wasmBytes = gunzipSync(gzBytes);
const engine = await loadModelWasm(wasmBytes);

// parses `part <name>: size (dxmm, dymm, dzmm), from (x0mm, y0mm, z0mm), volume Vmm3` from CLI check.txt
function parseCliCheck(slug) {
  const text = readFileSync(resolve(`site/demos/${slug}/check.txt`), "utf8");
  const lo = [Infinity, Infinity, Infinity];
  const hi = [-Infinity, -Infinity, -Infinity];
  let totalVol = 0;
  let partCount = 0;
  const re = /^part [^:]+: size \(([-\d.]+)mm, ([-\d.]+)mm, ([-\d.]+)mm\), from \(([-\d.]+)mm, ([-\d.]+)mm, ([-\d.]+)mm\), volume ([-\d.]+)mm3/gm;
  for (const m of text.matchAll(re)) {
    const size = [Number(m[1]), Number(m[2]), Number(m[3])];
    const from = [Number(m[4]), Number(m[5]), Number(m[6])];
    for (let i = 0; i < 3; i++) {
      lo[i] = Math.min(lo[i], from[i]);
      hi[i] = Math.max(hi[i], from[i] + size[i]);
    }
    totalVol += Number(m[7]);
    partCount += 1;
  }
  assert.ok(partCount > 0, `failed to parse CLI check.txt for ${slug}`);
  return {
    partCount,
    bounds: [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]],
    volume: totalVol,
  };
}

function assertClose(actual, expected, tol, label) {
  assert.ok(
    Math.abs(actual - expected) <= tol,
    `${label}: expected ${expected} ± ${tol}, got ${actual}`,
  );
}

function assertValid3mfZip(bytes, label) {
  assert.ok(bytes instanceof Uint8Array, `${label}: 3mf must be Uint8Array`);
  assert.ok(bytes.byteLength > 256, `${label}: 3mf too small (${bytes.byteLength} bytes)`);
  assert.equal(bytes[0], 0x50, `${label}: 3mf missing PK header`);
  assert.equal(bytes[1], 0x4b, `${label}: 3mf missing PK header`);
  const ascii = Buffer.from(bytes).toString("latin1");
  assert.ok(ascii.includes("[Content_Types].xml"), `${label}: 3mf missing [Content_Types].xml`);
  assert.ok(ascii.includes("3D/3dmodel.model"), `${label}: 3mf missing 3D/3dmodel.model`);
}

function assertValidViewerHtml(html, label) {
  assert.equal(typeof html, "string", `${label}: viewerHtml must be string`);
  assert.ok(html.length > 10_000, `${label}: viewerHtml too short (${html.length})`);
  assert.ok(html.includes("<!DOCTYPE html>") || html.includes("<!doctype html>"), `${label}: missing DOCTYPE`);
  assert.ok(html.includes("<canvas"), `${label}: missing WebGL canvas`);
}

const CASES = [
  {
    slug: "wall-bracket",
    expectedInputs: [
      { name: "width", kind: "length", unit: "mm", default_value: 44, min: 40, max: 100 },
      { name: "reach", kind: "length", unit: "mm", default_value: 55, min: 45, max: 80 },
      { name: "height", kind: "length", unit: "mm", default_value: 65, min: 55, max: 100 },
    ],
    override: { width: "80mm" },
    checkModified(nominal, modified) {
      assertClose(modified.summary.bounds_mm[0], 80.0, 0.05, "wall-bracket width=80mm bounds X");
      assert.ok(modified.summary.volume_mm3 > nominal.summary.volume_mm3 + 5000, "wall-bracket volume grew");
      assert.ok(modified.patchedSource.includes("input width: Length = 80mm in 40mm..=100mm"));
    },
  },
  {
    slug: "sensor-enclosure",
    expectedInputs: [
      { name: "board_x", kind: "length", unit: "mm", default_value: 50, min: 36, max: 100 },
      { name: "board_y", kind: "length", unit: "mm", default_value: 30, min: 26, max: 70 },
      { name: "room", kind: "length", unit: "mm", default_value: 20, min: 18, max: 40 },
    ],
    override: { board_x: "75mm" },
    checkModified(nominal, modified) {
      // shell width is board_x + 7mm
      assertClose(modified.summary.bounds_mm[0], 82.0, 0.05, "sensor-enclosure board_x=75mm bounds X");
      assert.ok(modified.summary.volume_mm3 > nominal.summary.volume_mm3 + 2000, "sensor-enclosure volume grew");
      assert.ok(modified.patchedSource.includes("input board_x: Length = 75mm in 36mm..=100mm"));
    },
  },
  {
    slug: "barrel-hinge",
    expectedInputs: [
      { name: "reach", kind: "length", unit: "mm", default_value: 32, min: 28, max: 60 },
    ],
    override: { reach: "48mm" },
    checkModified(nominal, modified) {
      // two symmetric leaves span 2 * reach
      assertClose(modified.summary.bounds_mm[0], 96.0, 0.05, "barrel-hinge reach=48mm bounds X");
      assert.ok(modified.summary.volume_mm3 > nominal.summary.volume_mm3 + 3000, "barrel-hinge volume grew");
      assert.ok(modified.patchedSource.includes("input reach: Length = 48mm in 28mm..=60mm"));
    },
  },
  {
    slug: "spur-gears",
    expectedInputs: [
      { name: "teeth", kind: "int", unit: "", default_value: 36, min: 24, max: 60 },
      { name: "thickness", kind: "length", unit: "mm", default_value: 8, min: 5, max: 15 },
    ],
    override: { teeth: "48" },
    checkModified(nominal, modified) {
      assert.ok(modified.summary.bounds_mm[0] > nominal.summary.bounds_mm[0] + 10, "spur-gears teeth=48 bounds X grew");
      assert.ok(modified.summary.volume_mm3 > nominal.summary.volume_mm3 + 5000, "spur-gears volume grew");
      assert.ok(modified.patchedSource.includes("input teeth: Int = 48 in 24..=60"));
    },
  },
];

for (const testCase of CASES) {
  const { slug, expectedInputs, override, checkModified } = testCase;
  const source = readFileSync(resolve(`site/demos/${slug}/model.fcad`), "utf8");
  const cli = parseCliCheck(slug);

  // 1. Inspect typed input declarations
  const inspected = engine.inspect(source);
  assert.equal(inspected.ok, true, `${slug}: inspect failed: ${JSON.stringify(inspected.errors)}`);
  assert.equal(inspected.inputs.length, expectedInputs.length, `${slug}: input count`);
  for (let i = 0; i < expectedInputs.length; i++) {
    const got = inspected.inputs[i];
    const want = expectedInputs[i];
    assert.equal(got.name, want.name, `${slug}: input[${i}].name`);
    assert.equal(got.kind, want.kind, `${slug}: input[${i}].kind`);
    assert.equal(got.unit, want.unit, `${slug}: input[${i}].unit`);
    assert.equal(got.default_value, want.default_value, `${slug}: input[${i}].default_value`);
    assert.equal(got.min, want.min, `${slug}: input[${i}].min`);
    assert.equal(got.max, want.max, `${slug}: input[${i}].max`);
    assert.ok(got.doc.length > 0, `${slug}: input[${i}].doc`);
  }

  // 2. Nominal rebuild matches CLI bounds & volume and emits valid 3MF + viewer HTML
  const t0 = performance.now();
  const nominal = engine.rebuild({ name: slug, overrides: {}, include_3mf: true, include_viewer: true }, source);
  const nominalMs = Math.round(performance.now() - t0);
  assert.equal(nominal.ok, true, `${slug}: nominal rebuild failed: ${JSON.stringify(nominal.summary?.errors)}`);
  assert.equal(nominal.summary.part_count, cli.partCount, `${slug}: part_count`);
  assert.ok(nominal.summary.triangle_count > 100, `${slug}: triangle_count`);
  assert.deepEqual(nominal.summary.warnings, [], `${slug}: unexpected warnings`);
  assert.deepEqual(nominal.summary.errors, [], `${slug}: unexpected errors`);
  assert.ok(nominal.summary.check_text.includes("\nok\n"), `${slug}: check_text should end with ok`);
  for (let i = 0; i < 3; i++) {
    assertClose(nominal.summary.bounds_mm[i], cli.bounds[i], 0.05, `${slug}: nominal bounds[${i}]`);
  }
  assertClose(nominal.summary.volume_mm3, cli.volume, 1.0, `${slug}: nominal volume`);
  assertValid3mfZip(nominal.threemfBytes, `${slug} nominal`);
  assertValidViewerHtml(nominal.viewerHtml, `${slug} nominal`);

  // 3. Modified parameter rebuild genuinely updates geometry, 3MF, viewer HTML, and patched_source
  const t1 = performance.now();
  const modified = engine.rebuild({ name: slug, overrides: override, include_3mf: true, include_viewer: true }, source);
  const modMs = Math.round(performance.now() - t1);
  assert.equal(modified.ok, true, `${slug}: modified rebuild failed: ${JSON.stringify(modified.summary?.errors)}`);
  assertValid3mfZip(modified.threemfBytes, `${slug} modified`);
  assertValidViewerHtml(modified.viewerHtml, `${slug} modified`);
  assert.ok(!Buffer.from(modified.threemfBytes).equals(Buffer.from(nominal.threemfBytes)), `${slug}: 3mf bytes must differ`);
  assert.notEqual(modified.viewerHtml, nominal.viewerHtml, `${slug}: viewer HTML must differ`);
  checkModified(nominal, modified);

  // 4. Patched .fcad round-trips identically when fed back with empty overrides
  const roundtrip = engine.rebuild({ name: slug, overrides: {}, include_3mf: false, include_viewer: false }, modified.patchedSource);
  assert.equal(roundtrip.ok, true, `${slug}: patched_source roundtrip failed: ${JSON.stringify(roundtrip.summary?.errors)}`);
  assert.deepEqual(roundtrip.summary.bounds_mm, modified.summary.bounds_mm, `${slug}: roundtrip bounds`);
  assert.equal(roundtrip.summary.volume_mm3, modified.summary.volume_mm3, `${slug}: roundtrip volume`);
  assert.equal(roundtrip.summary.triangle_count, modified.summary.triangle_count, `${slug}: roundtrip triangles`);

  console.log(
    `PASS ${slug}: nominal ${nominalMs}ms (${nominal.summary.triangle_count} tris, ${nominal.threemfBytes.byteLength}B 3mf), ` +
    `modified ${modMs}ms (${modified.summary.bounds_mm.join("x")}mm, ${modified.summary.volume_mm3.toFixed(1)}mm3)`
  );
}

// 5. Out-of-range refusal returns structured error without crashing WASM, and subsequent build succeeds
const bracketSource = readFileSync(resolve("site/demos/wall-bracket/model.fcad"), "utf8");
const refused = engine.rebuild(
  { name: "wall-bracket", overrides: { width: "999mm" }, include_3mf: true, include_viewer: true },
  bracketSource,
);
assert.equal(refused.ok, false, "out-of-range override must be refused");
assert.ok(refused.summary.errors.length > 0, "out-of-range refusal must list errors");
assert.equal(refused.threemfBytes.byteLength, 0, "refused build must not emit 3mf");
assert.equal(refused.viewerHtml, "", "refused build must not emit viewerHtml");

const invalidSyntax = engine.rebuild(
  { name: "wall-bracket", overrides: {}, include_3mf: true, include_viewer: true },
  "fn build() -> Result<Design> { ??? }",
);
assert.equal(invalidSyntax.ok, false, "invalid syntax must be refused");
assert.ok(invalidSyntax.summary.errors.length > 0, "invalid syntax must list errors");

const recovered = engine.rebuild(
  { name: "wall-bracket", overrides: { width: "60mm" }, include_3mf: true, include_viewer: false },
  bracketSource,
);
assert.equal(recovered.ok, true, "WASM instance must recover cleanly after refusal");
assertClose(recovered.summary.bounds_mm[0], 60.0, 0.05, "recovered width=60mm");
assertValid3mfZip(recovered.threemfBytes, "recovered wall-bracket");
console.log("PASS refusal & recovery checks");

// 6. Lazy client & latest-wins queue check (zero worker spawns until first rebuild)
let spawned = 0;
const client = createModelClient({
  createWorker() {
    spawned += 1;
    const mock = {
      onmessage: null,
      onerror: null,
      terminated: false,
      terminate() { this.terminated = true; },
      postMessage(msg) {
        setTimeout(() => {
          if (this.terminated || !this.onmessage) return;
          const result = msg.op === "inspect"
            ? engine.inspect(msg.source)
            : engine.rebuild(msg.request, msg.source);
          this.onmessage({ data: { protocol: msg.protocol, id: msg.id, op: msg.op, result } });
        }, 15);
      },
    };
    return mock;
  },
});

assert.equal(spawned, 0, "client must NOT spawn worker before first call");
assert.equal(client.isLoaded(), false, "client.isLoaded() must be false before first call");

const p1 = client.rebuild({ name: "wall-bracket", source: bracketSource, overrides: { width: "50mm" }, include3mf: false, includeViewer: false });
const p2 = client.rebuild({ name: "wall-bracket", source: bracketSource, overrides: { width: "65mm" }, include3mf: false, includeViewer: false });
const p3 = client.rebuild({ name: "wall-bracket", source: bracketSource, overrides: { width: "80mm" }, include3mf: false, includeViewer: false });
assert.equal(spawned, 1, "client spawns exactly one cached worker lazily");
assert.equal(client.isLoaded(), true);

const [r1, r2, r3] = await Promise.allSettled([p1, p2, p3]);
assert.equal(r1.status, "rejected");
assert.ok(r1.reason instanceof SupersededError);
assert.equal(r2.status, "rejected");
assert.ok(r2.reason instanceof SupersededError);
assert.equal(r3.status, "fulfilled");
assert.equal(r3.value.ok, true);
assertClose(r3.value.summary.bounds_mm[0], 80.0, 0.05, "latest-wins final slider value");
client.dispose();
console.log("PASS lazy client & latest-wins queue");

// 7. Worker creation failure must reject only the failing call and allow subsequent calls to recover
let attempts = 0;
const flakyClient = createModelClient({
  timeoutMs: 250,
  createWorker() {
    attempts += 1;
    if (attempts === 1) {
      throw new Error("simulated worker bootstrap failure");
    }
    return {
      onmessage: null,
      onerror: null,
      terminated: false,
      terminate() { this.terminated = true; },
      postMessage(msg) {
        setTimeout(() => {
          if (this.terminated || !this.onmessage) return;
          const result = msg.op === "inspect"
            ? engine.inspect(msg.source)
            : engine.rebuild(msg.request, msg.source);
          this.onmessage({ data: { protocol: msg.protocol, id: msg.id, op: msg.op, result } });
        }, 5);
      },
    };
  },
});

const failedCall = flakyClient.inspect(bracketSource);
const recoveredCall = flakyClient.rebuild({
  name: "wall-bracket",
  source: bracketSource,
  overrides: { width: "70mm" },
  include3mf: false,
  includeViewer: false,
});
const [flakyFirst, flakySecond] = await Promise.allSettled([failedCall, recoveredCall]);
assert.equal(flakyFirst.status, "rejected");
assert.match(flakyFirst.reason.message, /simulated worker bootstrap failure/);
assert.equal(flakySecond.status, "fulfilled");
assert.equal(flakySecond.value.ok, true);
assertClose(flakySecond.value.summary.bounds_mm[0], 70.0, 0.05, "recovered after worker creation failure");
assert.equal(attempts, 2, "client must retry worker creation on later requests");
flakyClient.dispose();
console.log("PASS worker creation failure recovery");

// 8. Preview and finish share one evaluated build and together give what one rebuild gives
{
  const request = { name: "wall-bracket", overrides: { width: "80mm" } };
  const whole = engine.rebuild(request, bracketSource);
  const shown = engine.preview(request, bracketSource);
  assert.equal(shown.ok, true);
  assert.equal(shown.viewerHtml, whole.viewerHtml, "the preview is the page of the checked model");
  assert.equal(shown.patchedSource, whole.patchedSource);
  assert.deepEqual(shown.summary.bounds_mm, [80, 55, 65]);
  assert.equal(shown.summary.check_text, undefined, "a preview must not claim checks");
  assert.equal(shown.threemfBytes.byteLength, 0, "a preview must not give files");

  const finished = engine.finish(shown.build);
  assert.equal(finished.ok, true);
  assert.deepEqual(finished.summary, whole.summary);
  assert.ok(Buffer.from(finished.threemfBytes).equals(Buffer.from(whole.threemfBytes)));

  assert.equal(engine.finish(shown.build).ok, false, "a build finishes once");
  const older = engine.preview(request, bracketSource);
  const newer = engine.preview({ ...request, overrides: { width: "70mm" } }, bracketSource);
  assert.equal(engine.finish(older.build).ok, false, "a newer preview replaces the build");
  assert.deepEqual(engine.finish(newer.build).summary.bounds_mm, [70, 55, 65]);
  const dropped = engine.preview(request, bracketSource);
  engine.discard(dropped.build);
  assert.equal(engine.finish(dropped.build).ok, false, "a discarded build is gone");

  const clash = `fn build() -> Result<Design> {
    let one = box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let two = box(width: 20mm, depth: 20mm, height: 10mm, center: (5mm, 0mm, 5mm))?
    design(parts: [part("one", one)?, part("two", two)?])
}
`;
  const clashing = engine.preview({ name: "clash" }, clash);
  assertValidViewerHtml(clashing.viewerHtml, "clash preview");
  const refusedClash = engine.finish(clashing.build);
  assert.equal(refusedClash.ok, false);
  assert.ok(refusedClash.summary.errors.length > 0);
  assert.equal(refusedClash.threemfBytes.byteLength, 0, "refused checks must not give files");
}
console.log("PASS preview & finish");

// 9. The client shows a preview first, and drops older previews and checks for a newer edit
{
  const workers = [];
  const twoStep = createModelClient({
    checkGraceMs: 20,
    createWorker() {
      const own = {
        sent: [],
        terminated: false,
        terminate() { this.terminated = true; },
        postMessage(message) { this.sent.push(message); },
        answer(result = { ok: true, build: this.sent.length }) {
          const { id, op } = this.sent.at(-1);
          this.onmessage({ data: { id, op, result } });
        },
        ops() { return this.sent.map((m) => m.op); },
      };
      workers.push(own);
      return own;
    },
  });
  const shown = [];
  const edit = (width) => {
    const settled = twoStep.rebuild({ overrides: { width }, onPreview: () => shown.push(width) });
    settled.catch(() => {});
    return settled;
  };
  const superseded = (settled) => assert.rejects(settled, SupersededError);

  // the preview arrives before the checks end, and the checks name its build
  const first = edit("1mm");
  const [worker] = workers;
  worker.answer({ ok: true, build: 41 });
  assert.deepEqual(shown, ["1mm"]);
  assert.deepEqual(worker.ops(), ["preview", "finish"]);
  assert.equal(worker.sent.at(-1).build, 41);
  worker.answer({ ok: true, summary: "first" });
  assert.equal((await first).summary, "first");

  // a newer edit during a preview skips its checks
  const second = edit("2mm");
  const third = edit("3mm");
  await superseded(second);
  worker.answer({ ok: true, build: 42 });
  assert.deepEqual(shown, ["1mm"], "an older preview must not show");
  assert.deepEqual(worker.ops().slice(2), ["preview", "discard", "preview"]);
  assert.equal(worker.sent.at(-2).build, 42);

  // checks that end in time keep the worker, and their result is dropped
  worker.answer();
  assert.deepEqual(shown, ["1mm", "3mm"]);
  const fourth = edit("4mm");
  await superseded(third);
  worker.answer({ ok: true, summary: "stale" });
  assert.equal(worker.sent.at(-1).request.overrides.width, "4mm");
  await new Promise((done) => setTimeout(done, 60));
  assert.equal(worker.terminated, false);

  // longer checks give way to a new worker, which gets the compiled module
  worker.onmessage({ data: { op: "module", module: "compiled" } });
  worker.answer();
  const fifth = edit("5mm");
  await superseded(fourth);
  await new Promise((done) => setTimeout(done, 60));
  assert.equal(worker.terminated, true);
  assert.equal(workers.length, 2);
  assert.equal(workers[1].sent[0].module, "compiled");
  assert.equal(workers[1].sent[0].request.overrides.width, "5mm");

  // cancel rejects at once and leaves nothing to show
  twoStep.cancelPending();
  await superseded(fifth);
  workers[1].answer({ ok: true, build: 7 });
  assert.deepEqual(shown, ["1mm", "3mm", "4mm"]);
  assert.deepEqual(workers[1].ops(), ["preview", "discard"]);

  // a model that makes no design ends after the preview step
  const failing = edit("6mm");
  workers[1].answer({ ok: false, summary: "refused" });
  assert.equal((await failing).summary, "refused");
  assert.equal(workers[1].ops().at(-1), "preview");
  twoStep.dispose();
}
console.log("PASS two-step client ordering & cancellation");

const rawPath = wasmGzPath.replace(/\.gz$/, "");
const rawSize = statSync(rawPath).size;
console.log(`WASM artifact size: ${rawSize} bytes raw, ${gzBytes.byteLength} bytes gzip -9 (${(gzBytes.byteLength / 1024 / 1024).toFixed(2)} MiB)`);
