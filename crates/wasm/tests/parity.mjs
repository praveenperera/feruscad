// run from the workspace root after building the CLI and the site module
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { brotliCompressSync, gunzipSync } from "node:zlib";
import { load, destination, withLazyFormats } from "../../../site/convert/wasm-loader.js";
import { triangles } from "../../../site/convert/preview.js";
import { assertMatchesCli, assemblyFiles, fusionFiles, plateFiles } from "./artifact.mjs";

const cli = resolve(process.argv[2] || "target/debug/feruscad");
const motor = readFileSync("crates/feruscad/tests/samples/motor.step", "utf8");
const incomplete = motor.replace("CYLINDRICAL_SURFACE", "OFFSET_SURFACE");
// reuse existing part definitions with new placements in the assembly
function placed(count, shape, product) {
  const placements = Array.from({ length: count }, (_, i) => 2000 + 7 * i);
  const extra = placements.map((id, i) => `#${id} = AXIS2_PLACEMENT_3D('',#${id + 1},#1367,#1368);
#${id + 1} = CARTESIAN_POINT('',(${50 * (i + 1)}.,8.,2.));
#${id + 2} = CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#${id + 3},#${id + 5});
#${id + 3} = ( REPRESENTATION_RELATIONSHIP('','',#${shape},#1364)
REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#${id + 4})
SHAPE_REPRESENTATION_RELATIONSHIP() );
#${id + 4} = ITEM_DEFINED_TRANSFORMATION('','',#11,#${id});
#${id + 5} = PRODUCT_DEFINITION_SHAPE('Placement','Placement of an item',#${id + 6});
#${id + 6} = NEXT_ASSEMBLY_USAGE_OCCURRENCE('${2 + i}','part','',#1359,#${product},$);
`).join("");
  return motor.replace("(#11,#1365)", "(#11,#1365,#" + placements.join(",#") + ")")
    .replace("#1723 =", extra + "#1723 =");
}
const repeated = placed(1, 1382, 1377);
const drawing = ("0 SECTION 2 HEADER 9 $INSUNITS 70 4 0 ENDSEC 0 SECTION 2 ENTITIES " +
  "0 CIRCLE 8 plate 10 0 20 0 40 10 0 CIRCLE 8 plate 10 0 20 0 40 2 " +
  "0 LINE 8 marks 10 0 20 15 11 10 21 15 0 TEXT 8 marks 1 abc 0 ENDSEC 0 EOF").replaceAll(" ", "\n") + "\n";
const dir = mkdtempSync(join(tmpdir(), "feruscad-"));

function native(args, refused = false) {
  const result = spawnSync(cli, [...args, "--json"], { cwd: dir, encoding: "utf8" });
  if (result.error) throw result.error;
  assert.equal(result.status === 0, !refused, result.stderr || result.stdout);
  const parsed = JSON.parse(result.stdout);
  assert.equal(typeof parsed.ok, "boolean", result.stdout);
  assert.equal(parsed.ok, !refused, result.stdout);
  const { ok: _ok, ...rest } = parsed;
  return rest;
}

async function suite(pathname, extended) {
  const wasm = readFileSync(pathname);
  const gzip = readFileSync(pathname + ".gz");
  assert.ok(gzip.length < 25 * 1024 * 1024 && gunzipSync(gzip).equals(wasm));
  assert.ok(gzip.equals(execFileSync("gzip", ["-9nc"], { input: wasm, maxBuffer: wasm.length })));
  console.log(pathname, { raw: wasm.length, gzip: gzip.length, brotli: brotliCompressSync(wasm).length });
  const module = await WebAssembly.compile(wasm);
  const imports = WebAssembly.Module.imports(module);
  console.log(pathname, "imports", imports);
  async function instance() {
    const engine = await load(module);
    return extended ? engine : withLazyFormats(engine);
  }

  async function compare(name, source, format, { look, ids, failure, unit } = {}) {
    const bytes = Buffer.from(source);
    writeFileSync(join(dir, name), bytes);
    const { call, memory } = await instance();
    const pages = () => memory.buffer.byteLength;
    const memoryBytes = [pages()];
    const times = [];
    function timed(request, file) {
      const start = performance.now();
      const reply = call(request, file);
      times.push(+(performance.now() - start).toFixed(3));
      memoryBytes.push(pages());
      return reply;
    }
    const opened = timed({ op: "open", name, unit }, bytes);
    const { inventory, handle } = opened;
    assert.ok(handle, name + ": " + opened.message);
    const selection = ids ? { kind: "subset", ids } : { kind: "whole" };
    const job = { handle, selection, target: { format, look } };
    const plan = timed({ op: "plan", ...job });
    const done = timed({ op: "convert", ...job });
    const { output, command } = destination(name, job, unit);
    const args = command.split(" ").slice(1);
    const path = join(dir, output);
    rmSync(path, { force: true });
    assert.deepEqual(inventory, native(["inspect", name, ...(unit ? ["--unit", unit] : [])]));
    assert.equal(plan.report.status, failure ? "refused" : "planned");
    assert.deepEqual(plan.report, native([...args, "--dry-run"], !!failure));
    assert.equal(existsSync(path), false);
    assert.deepEqual(done.report, native(args, !!failure));
    assert.equal(done.report.schema, "feruscad.exchange");
    assert.equal(done.report.version, 1);
    if (failure) {
      assert.equal(done.report.code, failure);
      assert.equal(done.artifact, undefined);
      assert.equal(existsSync(path), false);
    } else {
      assert.equal(done.report.status, "written");
      assert.equal(done.report.checks.output_readback, "passed");
      assertMatchesCli(done.artifact, path);
      // the same download and report without the second conversion
      const light = call({ op: "convert", ...job, preview: "none" });
      assert.deepEqual(light.report, done.report);
      assert.ok(Buffer.from(light.artifact).equals(Buffer.from(done.artifact)));
      assert.equal(light.preview, undefined);
      assert.equal(light.preview_format, undefined);
      if (format === "dxf") assert.match(new TextDecoder().decode(done.preview), /<svg/);
      if (["glb", "stl", "3mf", "obj", "step", "xt", "xb", "iges", "fcstd", "ipt"].includes(format)) {
        assert.equal(done.preview_error, undefined);
        if (["3mf", "step", "xt", "xb", "iges", "fcstd", "ipt"].includes(format)) assert.equal(done.preview_format, "glb");
        if (format === "obj") assert.equal(done.preview_format, "stl");
        const vertices = triangles(done.preview ?? done.artifact, done.preview_format ?? format);
        assert.ok(vertices.length > 0 && vertices.every(Number.isFinite));
        if (name === "repeated.step" && format === "glb") {
          assert.equal(inventory.occurrences.known, 3);
          const file = Buffer.from(done.artifact);
          const scene = JSON.parse(file.subarray(20, 20 + file.readUInt32LE(12)));
          const plugs = scene.nodes.filter(n => n.mesh === 1);
          assert.equal(scene.meshes.length, 2);
          assert.equal(plugs.length, 2);
          assert.notDeepEqual(plugs[0].translation, plugs[1].translation);
        }
      }
    }
    assert.equal(call({ op: "close", handle }).closed, handle);
    memoryBytes.push(pages());
    console.log(JSON.stringify({ name, format, ids, look, unit, failure, times, memoryBytes,
      bytes: done.artifact?.length, transfers: done.report.transfers.length }));
    return done.artifact;
  }

  if (imports.length) {
    // a new binding with the same prefix still needs review
    const changed = Buffer.from(wasm);
    const prefix = imports[0].name;
    const offset = changed.indexOf(prefix);
    assert.ok(offset >= 0);
    changed.write("0".repeat(8), offset + prefix.length - 8);
    await assert.rejects(load(changed), /Unexpected WASM import.*00000000/);
  }
  const { call, memory } = await instance();
  const limits = call({ op: "init" });
  const formats = native(["formats"]).formats;
  const supported = (await load(module)).call({ op: "init" }).formats;
  assert.deepEqual(supported, extended ? formats : formats
    .filter(({ source }) => !["f3d", "f3z", "ipt", "iam"].includes(source))
    .map(({ source, targets }) => ({ source, targets: targets.filter(t => t !== "ipt") })));
  const byName = (a, b) => a.source.localeCompare(b.source);
  assert.deepEqual(limits.formats.sort(byName), formats.sort(byName));
  assert.equal(limits.input_bytes, 25 * 1024 * 1024);
  assert.equal(limits.cli_input_bytes, 64 * 1024 * 1024);
  assert.equal(limits.expanded_bytes, 128 * 1024 * 1024);
  assert.equal(limits.triangles, 500000);
  const assemblies = assemblyFiles();
  for (const [name, data, code] of [
    ...(extended ? [["frame.IAM", assemblies.iam, "missing_members"],
      ["over.IAM", assemblies.overLimit, "limit_exceeded"]] : []),
    ["frame.SLDASM", assemblies.sldasm, "missing_members"],
    ["virtual.SLDASM", assemblies.virtualSldasm, "invalid_input"],
  ]) {
    writeFileSync(join(dir, name), data);
    const refused = call({ op: "open", name }, data);
    assert.equal(refused.report.code, code);
    if (code === "limit_exceeded") assert.equal(refused.open_limit, "shared");
    assert.deepEqual(refused.report, native(["inspect", name], true));
  }
  const plate = plateFiles(cli, dir);
  if (extended) {
    const fixed = await compare("block.step", plate.step, "ipt");
    await compare("block.ipt", fixed, "glb");
    await compare("plate.IPT", plate.ipt, "ipt");
    await compare("plate.sldprt", plate.sldprt, "ipt");
    await compare("motor.step", motor, "ipt", { failure: "one_solid_required" });
    for (const [name, bytes] of fusionFiles(plate)) {
      const { inventory } = call({ op: "open", name }, bytes);
      assert.equal(inventory?.format, name.split(".").pop(), name);
      assert.ok(inventory.definitions.known > 0);
      const ids = [inventory.items[0].occurrences[0]];
      for (const target of ["step", "glb", "stl", "3mf", "obj", "xt", "xb", "iges", "fcstd", "ipt"]) {
        await compare(name, bytes, target, target === "ipt" ? { ids } : {});
      }
      await compare(name, bytes, "glb", { ids });
    }
  }
  await compare("plate.sldprt", plate.sldprt, "step");
  assert.equal(destination("plate.IPT", { target: { format: "ipt" } }).output, "plate-converted.ipt");
  const mesh = ["glb", "stl", "3mf", "obj"];
  for (const source of mesh) {
    const input = await compare("motor.step", motor, source);
    const name = "mesh." + source;
    const unit = ["stl", "obj"].includes(source) ? "mm" : undefined;
    if (unit) {
      writeFileSync(join(dir, name), input);
      const refused = call({ op: "open", name }, input);
      assert.equal(refused.report.code, "unspecified_units");
      assert.deepEqual(refused.report, native(["inspect", name], true));
    }
    for (const format of mesh) {
      await compare(name, input, format, { unit });
    }
  }
  assert.equal(destination("gear.OBJ", { target: { format: "obj" } }, "mm").output, "gear-converted.obj");
  assert.equal(destination("motor.step", { target: { format: "xt" } }).output, "motor.x_t");
  assert.equal(destination("motor.x_t", { target: { format: "xt" } }).output, "motor-converted.x_t");
  assert.equal(destination("motor.step", { target: { format: "xb" } }).output, "motor.x_b");
  const xt = await compare("motor.step", motor, "xt");
  await compare("motor.x_t", xt, "step");
  const xb = await compare("motor.step", motor, "xb");
  await compare("motor.x_b", xb, "glb");
  const iges = await compare("motor.step", motor, "iges");
  await compare("motor.iges", iges, "step");
  const fcstd = await compare("motor.step", motor, "fcstd");
  await compare("motor.fcstd", fcstd, "step");
  const copies = await compare("repeated.step", repeated, "3mf");
  await compare("copies.3mf", copies, "obj", { ids: ["mesh-2.2"] });
  await compare("paint.3mf", readFileSync("crates/exchange/tests/fixtures/appearance.3mf"), "3mf");
  await compare("repeated.step", repeated, "glb");
  await compare("repeated.step", repeated, "stl", { ids: ["body-2.2"] });
  await compare("incomplete.step", incomplete, "stl", { failure: "incomplete_assembly" });
  await compare("incomplete.step", incomplete, "stl", { ids: ["body-2"] });
  const svg = await compare("plate.dxf", drawing, "svg", { look: "cut" });
  await compare("plate.svg", svg, "dxf");
  await compare("plate.dxf", drawing, "svg", { look: "picture" });
  const bare = drawing.replace(/2\nHEADER[\s\S]*?2\nENTITIES/, "2\nENTITIES");
  await compare("bare.dxf", bare, "svg", { look: "cut", failure: "unit_required" });
  await compare("bare.dxf", bare, "svg", { look: "cut", unit: "mm" });

  const sizes = [];
  const input = Buffer.from(motor);
  const job = { target: { format: "glb" }, selection: { kind: "whole" } };
  for (let i = 0; i < 30; i++) {
    const { handle } = call({ op: "open", name: "motor.step" }, input);
    assert.equal(call({ op: "plan", handle, ...job }).report.status, "planned");
    assert.ok(call({ op: "convert", handle, ...job }).artifact.length > 0);
    assert.equal(call({ op: "close", handle }).closed, handle);
    sizes.push(memory.buffer.byteLength);
  }
  console.log("After close", JSON.stringify(sizes));
  assert.equal(new Set(sizes.slice(-10)).size, 1);
  const tight = call({ op: "open", name: "motor.step", limits: { triangles: 1 } }, input);
  assert.equal(tight.report.code, "limit_exceeded");
  assert.equal(tight.open_limit, "browser_triangles");
  const assembly = call({ op: "open", name: "many.step" }, Buffer.from(placed(400, 10, 5)));
  assert.equal(assembly.inventory.occurrences.known, 401);
  const over = { ...job, handle: assembly.handle };
  assert.equal(call({ op: "plan", ...over }).report.code, "limit_exceeded");
  const refused = call({ op: "convert", ...over });
  assert.equal(refused.report.code, "limit_exceeded");
  assert.equal(refused.artifact, undefined);
  const one = { kind: "subset", ids: ["body-1.1"] };
  assert.equal(call({ op: "plan", ...over, selection: one }).report.status, "planned");
  const large = call({ op: "open", name: "large.step" }, new Uint8Array(limits.input_bytes + 1));
  assert.equal(large.report.code, "limit_exceeded");
  assert.equal(large.open_limit, "browser_input");
  assert.equal(destination("large.step", job).command, "feruscad convert large.step --to glb -o large.glb");
  console.log("CLI parity, memory reuse and admission checks passed");
}

try {
  await suite(process.argv[3] || "site/convert/feruscad_wasm.wasm", false);
  await suite(process.argv[4] || "site/convert/feruscad_wasm_cadmpeg.wasm", true);
} finally {
  rmSync(dir, { recursive: true, force: true });
}
