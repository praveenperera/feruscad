// run after building the site module and CLI, with playwright-core available
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, resolve } from "node:path";
import { chromium } from "playwright-core";
import { assertMatchesCli, assemblyFiles, denseGlb, fusionFiles, plateFiles } from "./artifact.mjs";

const cli = resolve(process.argv[2] || "target/debug/feruscad");
const motor = readFileSync("crates/feruscad/tests/samples/motor.step", "utf8");
const none = motor.replaceAll("CYLINDRICAL_SURFACE", "OFFSET_SURFACE").replaceAll(" = PLANE(", " = OFFSET_SURFACE(");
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
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css",
  ".gz": "application/gzip", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const requests = [], errors = [];
const modules = () => requests.filter(r => r.endsWith(".wasm.gz"));
const coreRequest = "GET /convert/feruscad_wasm.wasm.gz";
const extendedRequest = "GET /convert/feruscad_wasm_cadmpeg.wasm.gz";
const server = createServer((req, res) => {
  requests.push(req.method + " " + req.url);
  const file = req.url === "/convert/" ? "/convert/index.html" : req.url;
  if (!/^\/(convert\/[\w.-]+|fonts\/[\w.-]+|style\.css|icon\.svg)$/.test(file) || !types[extname(file)]) {
    res.writeHead(404).end();
    return;
  }
  res.setHeader("Content-Type", types[extname(file)]);
  res.setHeader("Cache-Control", "no-store");
  res.end(readFileSync("site" + file));
});
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: ["--disable-gpu"] });
const dir = mkdtempSync(join(tmpdir(), "feruscad-browser-"));

try {
  await new Promise(done => server.listen(0, "127.0.0.1", done));
  const origin = "http://127.0.0.1:" + server.address().port;
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  context.on("request", req => {
    if (!req.url().startsWith(origin + "/") && !req.url().startsWith("blob:" + origin + "/")) errors.push(req.url());
  });
  const page = await context.newPage();
  page.setDefaultTimeout(20000);
  page.on("console", msg => { if (msg.type() === "error") errors.push(msg.text()); });
  page.on("pageerror", error => errors.push(error.message));
  const ready = () => page.waitForSelector("#convert:enabled");
  async function fresh() {
    const start = modules().length;
    await page.reload();
    await page.waitForSelector("#choose:enabled");
    assert.deepEqual(modules().slice(start), [coreRequest]);
    return start;
  }
  const status = value => page.waitForFunction(s => document.querySelector("#status").textContent.includes(s), value);
const FORBIDDEN_PUBLIC_COPY = /\b(?:webassembly|wasm|web\s*worker|worker|cadmpeg|readback|read-back|native_verified|allow-fixed|srcdoc|blob:|buffer\s+limit|protocol\s+mismatch|showcase\s+modeler|local\s+cli)\b/i;
async function assertCleanPublicCopy(label) {
  const prose = await page.evaluate(() => {
    const chunks = [];
    const metaDesc = document.querySelector('meta[name="description"]')?.getAttribute("content");
    if (metaDesc) chunks.push(metaDesc);
    const noscript = document.querySelector("noscript")?.textContent;
    if (noscript) chunks.push(noscript);
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) {
      const el = node.parentElement;
      if (!el) continue;
      if (el.closest("script, style, noscript, pre, code, .cmd")) continue;
      if (el.closest("[hidden]")) continue;
      const text = node.textContent.trim();
      if (text) chunks.push(text);
    }
    return chunks.join("\n");
  });
  const match = FORBIDDEN_PUBLIC_COPY.exec(prose);
  assert.equal(match, null, `${label}: forbidden implementation jargon "${match?.[0]}" in rendered public copy`);
}
  const upload = (name, bytes) => page.setInputFiles("#file", { name, mimeType: "application/octet-stream", buffer: Buffer.from(bytes) });
  async function drop(name, data, size) {
    const prevented = await page.evaluate(({ name, data, size }) => {
      const dataTransfer = new DataTransfer();
      dataTransfer.items.add(new File([size ? new Uint8Array(size) : data], name));
      return ["dragover", "drop"].map(type => {
        const event = new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer });
        document.body.dispatchEvent(event);
        return event.defaultPrevented;
      });
    }, { name, data, size });
    assert.deepEqual(prevented, [true, true]);
    await page.waitForFunction(n => document.querySelector("#name").textContent === n, name);
  }
  async function darkPixels() {
    // measure a screenshot of the rendered image, excluding the frame
    const png = await page.locator("#view").screenshot();
    return page.evaluate(async encoded => {
      const blob = new Blob([Uint8Array.from(atob(encoded), c => c.charCodeAt(0))]);
      const image = await createImageBitmap(blob);
      const { width, height } = image;
      const canvas = new OffscreenCanvas(width, height).getContext("2d");
      canvas.drawImage(image, 0, 0);
      const { data } = canvas.getImageData(4, 4, width - 8, height - 8);
      let count = 0;
      for (let i = 0; i < data.length; i += 4) {
        if (Math.max(data[i], data[i + 1], data[i + 2]) < 100) count++;
      }
      return count;
    }, png.toString("base64"));
  }

  await page.goto(origin + "/convert/");
  await page.waitForSelector("#choose:enabled");
  await assertCleanPublicCopy("convert initial ready");
  await page.click("#sample");
  await ready();
  await assertCleanPublicCopy("convert sample planned");
  await page.click("#convert");
  await page.waitForSelector("#download");
  await assertCleanPublicCopy("convert sample written");
  await upload("motor.step", motor);
  await ready();
  assert.deepEqual(modules(), [coreRequest]);
  assert.ok(await page.isHidden("#cancel"));
  await page.setViewportSize({ width: 375, height: 812 });
  assert.ok(await page.locator("#command").evaluate(el =>
    getComputedStyle(el).whiteSpace === "pre" && el.scrollWidth > el.clientWidth &&
    el.scrollHeight === el.clientHeight && document.documentElement.scrollWidth <= innerWidth));
  await page.setViewportSize({ width: 1280, height: 900 });

  // replace a running conversion before its reply can reach the page
  const running = await page.evaluate(source => {
    document.querySelector("#convert").click();
    const visible = !document.querySelector("#cancel").hidden;
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([source], "replacement.step"));
    window.dispatchEvent(new DragEvent("drop", { cancelable: true, dataTransfer }));
    return visible;
  }, motor);
  assert.ok(running);
  await ready();
  assert.equal(await page.innerText("#name"), "replacement.step");
  assert.ok(await page.isHidden("#download"));
  assert.ok(await page.isHidden("#cancel"));
  assert.deepEqual(modules(), [coreRequest, coreRequest]);
  await page.selectOption("#target", "ipt");
  await status("select one solid");
  assert.deepEqual(modules(), [coreRequest, coreRequest, extendedRequest]);
  assert.ok(await page.isDisabled("#convert"));
  assert.ok(await page.isHidden("#download"));

  for (const ext of ["step", "stp", "x_t", "x_b", "iges", "igs", "fcstd", "f3d", "f3z", "ipt", "sldprt", "iam", "sldasm", "3mf", "glb", "stl", "obj", "dxf", "svg"]) {
    assert.ok((await page.getAttribute("#file", "accept")).split(",").includes("." + ext));
  }
  async function mesh(name, bytes, target, unit, { expectRed, subset, upgrade } = {}) {
    await upload(name, bytes);
    if (unit) {
      await status("Choose the source unit");
      assert.ok(await page.isVisible("#unit"));
      assert.ok(await page.isDisabled("#convert"));
      await page.selectOption("#unit", unit);
    }
    await ready();
    assert.equal(await page.isVisible("#unit"), !!unit);
    assert.equal(await page.innerText("#items-heading"), "Parts");
    assert.match(await page.innerText("#counts"), /Placements/);
    let selected;
    if (subset) {
      const boxes = page.locator("#items input:enabled");
      await boxes.first().uncheck();
      await page.waitForSelector("#options:enabled");
      const places = page.locator("#items .place input:enabled");
      const choice = await places.count() ? places.first() : boxes.first();
      selected = await choice.inputValue();
      await choice.check();
      await ready();
    }
    if (upgrade !== undefined) assert.deepEqual(modules().slice(upgrade), [coreRequest]);
    await page.selectOption("#target", target);
    await ready();
    if (target === "ipt") assert.equal(await page.innerText("#target option:checked"), "Inventor IPT");
    await page.click("#convert");
    await page.waitForSelector("#view canvas");
    await status("Converted and checked");
    await page.waitForFunction(red => {
      const surface = document.querySelector("#view canvas");
      const pixels = surface.getContext("2d").getImageData(0, 0, surface.width, surface.height).data;
      let count = 0;
      for (let i = 0; i < pixels.length; i += 4) {
        if (pixels[i+3] && (!red || pixels[i] > pixels[i+1] + 30)) count++;
      }
      return count > 100;
    }, expectRed);
    assert.match(await page.innerText("#hint"), /orbit/);
    const download = page.waitForEvent("download");
    await page.click("#download");
    const file = await download;
    const output = file.suggestedFilename();
    assert.notEqual(output, name);
    const result = readFileSync(await file.path());
    writeFileSync(join(dir, name), bytes);
    const args = ["convert", name, "--to", target, "-o", output];
    if (unit) args.push("--unit", unit);
    if (subset) args.push("--select", selected);
    if (target === "ipt" || /\.f3[dz]$/i.test(name)) {
      assert.equal(await page.innerText("#command"), "feruscad " + args.join(" "));
    }
    const { ok, ...report } = JSON.parse(execFileSync(cli, [...args, "--json"], { cwd: dir }));
    assert.equal(ok, true);
    assertMatchesCli(result, join(dir, output));
    if (target === "ipt" || /\.f3[dz]$/i.test(name)) {
      const saved = page.waitForEvent("download");
      await page.click("#report");
      const json = await saved;
      assert.equal(json.suggestedFilename(), "report.json");
      assert.deepEqual(JSON.parse(readFileSync(await json.path())), report);
      if (subset) assert.equal(report.selection.kind, "subset");
      if (/\.f3[dz]$/i.test(name)) assert.match(await page.innerText("#scale"), /Fusion 360 F3[DZ]/);
    }
    console.log(name, "to", target, "preview visible and download matches CLI");
    return result;
  }
  const plate = plateFiles(cli, dir);
  const standard = await fresh();
  await mesh("plate.sldprt", plate.sldprt, "step");
  const core = await mesh("motor.step", motor, "3mf");
  const xt = await mesh("motor.step", motor, "xt");
  await mesh("motor.x_t", xt, "step");
  await mesh("motor.x_b", await mesh("motor.step", motor, "xb"), "glb");
  await mesh("motor.iges", await mesh("motor.step", motor, "iges"), "glb");
  await mesh("motor.fcstd", await mesh("motor.step", motor, "fcstd"), "glb");
  const obj = await mesh("motor.3mf", core, "obj");
  const glb = await mesh("motor.obj", obj, "glb", "mm");
  const stl = await mesh("motor.glb", glb, "stl");
  await mesh("motor.stl", stl, "3mf", "mm");
  await mesh("paint.3mf", readFileSync("crates/exchange/tests/fixtures/appearance.3mf"), "3mf", null, { expectRed: true });

  for (const diameter of [60, 1000]) {
    const name = "disc-" + diameter + ".dxf";
    const dxf = ("0 SECTION 2 HEADER 9 $INSUNITS 70 4 0 ENDSEC 0 SECTION 2 ENTITIES " +
      `0 CIRCLE 8 disc 10 0 20 0 40 ${diameter / 2} 0 ENDSEC 0 EOF`).replaceAll(" ", "\n") + "\n";
    writeFileSync(join(dir, name), dxf);
    await drop(name, dxf);
    await ready();
    assert.ok(await page.isVisible("#unit"));
    for (const look of ["cut", "picture"]) {
      if (look === "picture") await page.selectOption("#look", look);
      await ready();
      await page.click("#convert");
      await page.locator("#view img").evaluate(img => img.decode());
      assert.ok(await page.isHidden("#cancel"));
      for (const colorScheme of ["light", "dark"]) {
        await page.emulateMedia({ colorScheme });
        const count = await darkPixels();
        console.log(diameter, look, colorScheme, count, "dark pixels");
        assert.ok(count > 300);
      }
      const download = page.waitForEvent("download");
      await page.click("#download");
      const bytes = readFileSync(await (await download).path());
      const output = look + ".svg";
      execFileSync(cli, ["convert", name, "--to", "svg", "--svg-look", look, "-o", output], { cwd: dir });
      assertMatchesCli(bytes, join(dir, output));
    }
  }
  await upload("disc.svg", readFileSync(join(dir, "cut.svg")));
  await ready();
  assert.equal(await page.inputValue("#target"), "dxf");
  const assemblies = assemblyFiles();
  await upload("frame.SLDASM", assemblies.sldasm);
  await status("pin.sldprt");
  await upload("none.step", none);
  await status("None of the items");
  assert.doesNotMatch(await page.innerText("body"), /select (available|complete)/i);
  assert.equal(await page.locator("#items input:disabled").count(), 2);
  assert.ok(await page.isDisabled("#convert"));
  for (const ext of ["stl", "obj"]) {
    const name = "scan." + ext;
    await drop(name, null, 26 * 1024 * 1024);
    await status("Choose the source unit to get the local command");
    assert.ok(await page.isHidden("#terminal"));
    assert.ok(await page.isDisabled("#convert"));
    await page.selectOption("#unit", "in");
    await status("Use the local command");
    assert.ok(await page.isVisible("#terminal"));
    assert.equal(await page.innerText("#command"), "feruscad convert " + name + " --to glb -o scan.glb --unit in");
  }
  await drop("limit.step", null, 64 * 1024 * 1024);
  await status("Use the local command");
  assert.equal(await page.innerText("#command"), "feruscad convert limit.step --to glb -o limit.glb");
  await drop("over.step", null, 64 * 1024 * 1024 + 1);
  await status("64 MiB command-line limit");
  assert.match(await page.innerText("#status"), /25 MiB/);
  await assertCleanPublicCopy("convert over-64MiB refusal");
  assert.ok(await page.isHidden("#terminal"));

  // dense mesh under 25 MiB exceeding browser 500,000-triangle limit keeps local CLI command
  const dense = denseGlb();
  writeFileSync(join(dir, "dense.glb"), dense);
  execFileSync(cli, ["inspect", "dense.glb", "--json"], { cwd: dir });
  await upload("dense.glb", dense);
  await status("500,000 triangles");
  assert.match(await page.innerText("#status"), /local command/);
  assert.ok(await page.isVisible("#terminal"));
  assert.equal(await page.innerText("#command"), "feruscad convert dense.glb --to glb -o dense-converted.glb");
  assert.ok(await page.isDisabled("#convert"));
  assert.ok(await page.isHidden("#download"));

  await upload("dense.dat", dense);
  await status("Export a smaller mesh");
  assert.doesNotMatch(await page.innerText("#status"), /below|local command/i);
  assert.ok(await page.isHidden("#terminal"));
  assert.ok(await page.isDisabled("#convert"));
  assert.deepEqual(modules().slice(standard), [coreRequest]);
  console.log("Core only for standard conversions and dense GLB refusals");

  for (const [name, data] of [["block.step", plate.step], ["plate.sldprt", plate.sldprt]]) {
    const upgrade = await fresh();
    await mesh(name, data, "ipt", null, { subset: true, upgrade });
    await mesh("plate.IPT", plate.ipt, "ipt");
    assert.deepEqual(modules().slice(upgrade), [coreRequest, extendedRequest]);
  }
  for (const [name, data] of fusionFiles(plate)) {
    const start = await fresh();
    await mesh(name, data, "step");
    await mesh(name, data, "glb", null, { subset: true });
    assert.deepEqual(modules().slice(start), [coreRequest, extendedRequest]);
  }
  for (const [name, data] of [
    ["part.IPT", plate.ipt], ["part.dat", plate.ipt], ["design.dat", plate.f3d], ["package.dat", plate.f3z],
  ]) {
    const start = await fresh();
    await mesh(name, data, "glb");
    assert.deepEqual(modules().slice(start), [coreRequest, extendedRequest]);
  }

  // real assembly refusals through the real engine: missing siblings vs damaged/unsupported
  const start = await fresh();
  await upload("over.iam", assemblies.overLimit);
  await status("also applies to the local converter");
  assert.deepEqual(modules().slice(start), [coreRequest, extendedRequest]);
  assert.ok(await page.isHidden("#terminal"));
  assert.ok(await page.isDisabled("#convert"));
  assert.doesNotMatch(await page.innerText("#status"), /below|local command|500,000/i);
  console.log("Shared placement limit shows no CLI command");
  for (const [name, data, part] of [
    ["frame.IAM", assemblies.iam, "pin.ipt"],
    ["frame.SLDASM", assemblies.sldasm, "pin.sldprt"],
  ]) {
    await upload(name, data);
    await status(part);
    assert.match(await page.innerText("#status"), /Put all referenced files beside the assembly/);
    assert.ok(await page.isDisabled("#convert"));
    assert.ok(await page.isHidden("#download"));
    assert.ok(await page.isVisible("#copy"));
    assert.equal(await page.innerText("#command"), `feruscad convert ${name} --to glb -o frame.glb`);
    await page.selectOption("#target", "ipt");
    assert.equal(await page.innerText("#command"), `feruscad convert ${name} --to ipt -o frame.ipt`);
  }
  for (const [name, data, expected] of [
    ["virtual.SLDASM", assemblies.virtualSldasm, "virtual"],
    ["notes.sldasm", "hello", "unrecognized source format"],
  ]) {
    await upload(name, data);
    await status(expected);
    assert.doesNotMatch(await page.innerText("#status"), /Put all referenced files/);
    assert.ok(await page.isHidden("#terminal"));
    assert.ok(await page.isDisabled("#convert"));
  }

  // STEP repairs checkbox must hide and reset when a subsequent file fails before inventory
  let flippedRepairFace = false;
  const repairableStep = plate.step
    .toString("utf8")
    .split("\n")
    .map(line => {
      if (!flippedRepairFace && line.includes("FACE_OUTER_BOUND(") && line.endsWith(",.T.);")) {
        flippedRepairFace = true;
        return line.replace(",.T.);", ",.F.);");
      }
      return line;
    })
    .join("\n");
  assert.ok(flippedRepairFace, "expected FACE_OUTER_BOUND in plate STEP");
  async function openRepairableStep() {
    await upload("repairable.step", repairableStep);
    await status("Accept listed geometry repairs");
    assert.ok(await page.isVisible("#repairs"));
    await page.check("#repair");
    await ready();
    assert.match(await page.innerText("#command"), /--allow-repairs/);
  }
  await openRepairableStep();
  await upload("needs-unit.stl", stl);
  await status("Choose the source unit");
  assert.ok(await page.isHidden("#repairs"));
  assert.equal(await page.isChecked("#repair"), false);
  await page.selectOption("#unit", "mm");
  await ready();
  assert.ok(await page.isHidden("#repairs"));
  assert.doesNotMatch(await page.innerText("#command"), /--allow-repairs/);

  await openRepairableStep();
  await upload("bad.glb", "not-a-glb");
  await status("unrecognized source format");
  assert.ok(await page.isHidden("#repairs"));
  assert.equal(await page.isChecked("#repair"), false);

  await openRepairableStep();
  await drop("big.glb", null, 26 * 1024 * 1024);
  await status("25 MiB");
  assert.ok(await page.isHidden("#repairs"));
  assert.equal(await page.isChecked("#repair"), false);
  assert.doesNotMatch(await page.innerText("#command"), /--allow-repairs/);

  // post-open plan triangle limit on 401-placement STEP must mention 500,000 triangles and CLI fallback
  await upload("many.step", placed(400, 10, 5));
  await status("500,000 triangles");
  assert.match(await page.innerText("#status"), /local command below/);
  assert.ok(await page.isVisible("#terminal"));
  assert.equal(await page.innerText("#command"), "feruscad convert many.step --to glb -o many.glb");
  assert.ok(await page.isDisabled("#convert"));

  // exercise lazy WASM load failure: local CLI fallback stays available (with or without extension)
  const failCadmpeg = route => route.fulfill({ status: 200, contentType: "application/gzip", body: "not-gzip" });
  await context.route("**/convert/feruscad_wasm_cadmpeg.wasm.gz", failCadmpeg);
  await page.reload();
  await page.waitForSelector("#choose:enabled");
  await upload("plate.IPT", plate.ipt);
  await status("Could not load Inventor and Fusion 360 support");
  await assertCleanPublicCopy("convert lazy-load failure");
  assert.match(await page.innerText("#status"), /local command below/);
  assert.ok(await page.isVisible("#terminal"));
  assert.equal(await page.innerText("#command"), "feruscad convert plate.IPT --to glb -o plate.glb");
  await upload("plate", plate.ipt);
  await status("Could not load Inventor and Fusion 360 support");
  await assertCleanPublicCopy("convert lazy-load failure");
  assert.match(await page.innerText("#status"), /local command below/);
  assert.ok(await page.isVisible("#terminal"));
  assert.equal(await page.innerText("#command"), "feruscad convert plate --to glb -o plate.glb");
  await context.unroute("**/convert/feruscad_wasm_cadmpeg.wasm.gz", failCadmpeg);

  // exercise worker traps at the WASM boundary
  await context.route("**/convert/wasm-loader.js", async route => {
    const source = readFileSync("site/convert/wasm-loader.js", "utf8");
    const body = source.replace("dispatch_v1(json.length);", `
      if ((request.op === "convert" && request.target.format === "stl") || request.name === "trap.step")
        throw new WebAssembly.RuntimeError("unreachable");
      dispatch_v1(json.length);`);
    await route.fulfill({ contentType: "text/javascript", body });
  });
  await page.reload();
  await page.waitForSelector("#choose:enabled");
  await upload("motor.step", motor);
  await ready();
  await page.selectOption("#target", "stl");
  await ready();
  await page.uncheck("input[value='body-1']");
  await ready();
  await page.click("#convert");
  await status("ran out of memory");
  await assertCleanPublicCopy("convert crash recovery");
  assert.ok(await page.isVisible("#status.alert"));
  assert.ok(await page.isVisible("#terminal"));
  assert.equal(await page.innerText("#command"), "feruscad convert motor.step --to stl -o motor.stl --select body-2");
  assert.doesNotMatch(await page.innerText("body"), /unreachable/);
  await upload("trap.step", motor);
  await status("ran out of memory");
  await page.waitForFunction(() => document.querySelector("#command").textContent.includes("trap.step"));
  assert.equal(await page.innerText("#command"), "feruscad convert trap.step --to glb -o trap.glb");
  await page.click("#sample");
  await ready();
  await page.click("#convert");
  await page.waitForSelector("#download");
  assert.deepEqual(errors, []);
  assert.ok(requests.includes("GET /convert/feruscad_wasm.wasm.gz"));
  assert.ok(requests.every(r => /^GET \/(convert\/(|[a-z-]+\.js|style\.css|feruscad_wasm(_cadmpeg)?\.wasm\.gz)|style\.css|icon\.svg|fonts\/[a-z-]+\.woff2)$/.test(r)));
  console.log(browser.version(), requests.length, "local GETs, no external requests or errors");
} finally {
  await browser.close();
  server.close();
  rmSync(dir, { recursive: true, force: true });
}
