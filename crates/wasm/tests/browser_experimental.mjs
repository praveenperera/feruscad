// run after site/build-convert.sh, with playwright-core available. The optional folder
// keeps every download, so that other programs can check the files
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, resolve } from "node:path";
import { chromium } from "playwright-core";
import { load } from "../../../site/convert/wasm-loader.js";

const keep = process.argv[2] && resolve(process.argv[2]);
const out = keep || mkdtempSync(join(tmpdir(), "feruscad-experimental-"));
mkdirSync(out, { recursive: true });
const sample = name => readFileSync(`crates/feruscad/tests/samples/${name}.step`);
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css",
  ".wasm": "application/wasm", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const requests = [], errors = [];
const server = createServer((req, res) => {
  requests.push(req.method + " " + req.url);
  const file = req.url === "/convert/" ? "/convert/index.html" : req.url;
  if (!/^\/(convert\/[\w.-]+|fonts\/[\w.-]+|style\.css|icon\.svg)$/.test(file) || !types[extname(file)]) {
    res.writeHead(404).end();
    return;
  }
  res.setHeader("Content-Type", types[extname(file)]);
  res.end(readFileSync("site" + file));
});
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: ["--disable-gpu"] });

/** Makes the first straight edge of a text file a curve of a kind without a reader */
function withUnknownCurve(xt) {
  const start = xt.indexOf("T51 : TRANSMIT");
  const raw = xt.slice(start).replaceAll("\n", "");
  const line = / 30 (\d+ (?:-?\d+ ){6})\+(?:\S+ ){6}/;
  assert.match(raw, line);
  return raw.replace(line, " 137 $1+0 0 0 0 ");
}

/** Reads the numbers of a binary STL and the volume inside it */
function stlVolume(bytes) {
  const count = bytes.readUInt32LE(80);
  assert.equal(bytes.length, 84 + 50 * count);
  let volume = 0;
  for (let t = 0; t < count; t++) {
    const [a, b, c] = [0, 1, 2].map(p => [0, 1, 2].map(k => bytes.readFloatLE(96 + 50 * t + 12 * p + 4 * k)));
    volume += (a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) +
      a[2] * (b[0] * c[1] - b[1] * c[0])) / 6;
  }
  return volume;
}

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
  /** The modules that the page asked for since the last look */
  function modules() {
    const loaded = requests.slice(seen).map(r => /feruscad_(\w+)\.wasm$/.exec(r)?.[1]).filter(Boolean);
    seen = requests.length;
    return loaded;
  }
  let seen = 0;
  const ready = () => page.waitForSelector("#convert:enabled");
  const status = value => page.waitForFunction(s => document.querySelector("#status").textContent.includes(s), value);
  const upload = (name, bytes) =>
    page.setInputFiles("#file", { name, mimeType: "application/octet-stream", buffer: Buffer.from(bytes) });
  const targets = () => page.locator("#target option").evaluateAll(all => all.map(o => o.value));
  const picture = name => keep && page.screenshot({ path: join(out, name + ".png"), fullPage: true });
  async function download(selector) {
    const waiting = page.waitForEvent("download");
    await page.click(selector);
    const file = await waiting;
    return { name: file.suggestedFilename(), bytes: readFileSync(await file.path()) };
  }
  /** Converts the open file, and checks its preview, its report and the name of its download */
  async function convert(target, expected, schema) {
    await page.selectOption("#target", target);
    if (schema) await page.selectOption("#schema", schema);
    await ready();
    await page.click("#convert");
    await page.waitForSelector("#result:not([hidden]) #view canvas");
    assert.ok(await page.isHidden("#cancel"));
    // the picture comes with the next frame. A box has three sides beside the background
    const shades = await (await page.waitForFunction(() => {
      const canvas = document.querySelector("#view canvas");
      const flat = new OffscreenCanvas(canvas.width, canvas.height).getContext("2d");
      flat.drawImage(canvas, 0, 0);
      const { buffer } = flat.getImageData(0, 0, canvas.width, canvas.height).data;
      const count = new Set(new Uint32Array(buffer)).size;
      return count > 3 && count;
    })).jsonValue();
    assert.match(await page.textContent("#hint"), /^Drag to orbit/, `the preview of ${expected} is not a 3D view`);
    const made = await download("#download");
    assert.equal(made.name, expected);
    const { bytes } = await download("#report");
    const report = JSON.parse(bytes);
    assert.equal(report.status, "written");
    assert.equal(report.checks.output_readback, "passed");
    console.log(expected, schema ?? "", made.bytes.length, "bytes,", shades, "shades");
    return { bytes: made.bytes, report };
  }
  const save = (name, bytes) => writeFileSync(join(out, name), bytes);

  await page.goto(origin + "/convert/");
  await page.waitForSelector("#choose:enabled");

  // no switch, and no module before there is a file
  const accept = await page.getAttribute("#file", "accept");
  assert.equal(accept, ".step,.stp,.x_t,.xt,.x_b,.xb,.3mf,.glb,.stl,.obj,.dxf,.svg");
  assert.equal(await page.getByRole("switch").count(), 0);
  for (const box of await page.locator("input[type=checkbox]").all()) assert.equal(await box.getAttribute("id"), "repair");
  assert.match(await page.innerText("#parasolid"), /Experimental \(tested subset\).*Unverified by a licensed Parasolid kernel/);
  await page.waitForLoadState("networkidle");
  assert.deepEqual(modules(), []);
  await picture("page");

  // a standard job never loads the other module
  const motor = sample("motor");
  await upload("motor.step", motor);
  await ready();
  assert.deepEqual(await targets(), ["glb", "stl", "3mf", "obj", "xt", "xb"]);
  assert.deepEqual(await page.locator("#target optgroup").evaluateAll(all => all.map(g => g.label)),
    ["Standard formats", "Experimental (tested subset)"]);
  assert.equal(await page.inputValue("#target"), "glb");
  assert.ok(await page.isHidden("#experimental-note"));
  const standard = (await convert("glb", "motor.glb")).bytes;
  assert.deepEqual(modules(), ["wasm"]);

  // the choice of an output loads it once and keeps the chosen parts
  await page.uncheck("input[value='body-1']");
  await ready();
  const plug = await convert("xt", "motor.x_t");
  assert.deepEqual([plug.report.selection.kind, plug.report.selection.definitions], ["subset", 1]);
  assert.ok(await page.isVisible("#experimental-note"));
  assert.deepEqual(modules(), ["parasolid"]);
  await page.click("#whole");
  await ready();
  assert.ok((await convert("glb", "motor.glb")).bytes.equals(standard), "the other module changed a standard output");
  assert.ok(await page.isHidden("#experimental-note"));

  // the page and the module agree about every ending and output
  const { call } = await load(readFileSync("site/convert/feruscad_parasolid.wasm"));
  const offered = call({ op: "init" }).experimental_formats;
  assert.deepEqual(offered.map(f => f.source), ["xt", "xb", "step"]);
  for (const { source, extensions, targets } of offered) {
    assert.ok(extensions.every(e => accept.split(",").includes("." + e)), source);
    if (source === "step") assert.deepEqual(targets, ["xt", "xb"]);
    else assert.deepEqual(targets, ["step", "glb", "stl"]);
  }

  // STEP to both forms in both schemas
  const parasolid = {};
  for (const name of ["motor", "clamp-ap242"]) {
    await upload(name + ".step", sample(name));
    await ready();
    for (const schema of ["13006", "12006"]) {
      for (const target of ["xt", "xb"]) {
        const ending = target === "xt" ? "x_t" : "x_b";
        const { bytes, report } = await convert(target, `${name}.${ending}`, schema);
        assert.match(await page.innerText("#experimental-note"),
          /Experimental \(tested subset\)[^]*Unverified by a licensed Parasolid kernel.*No parametric history\/mates\/PMI.*Processed 100% locally/);
        assert.ok(await page.isHidden("#terminal"));
        assert.equal(report.stability, "experimental");
        assert.equal(report.target.schema, schema);
        assert.equal(report.checks.native_kernel, "not_run");
        const head = bytes.subarray(0, 1000).toString("latin1");
        assert.match(head, /STATUS=unverified by a licensed Parasolid kernel/);
        assert.match(head, new RegExp(`SCH_\\d+_${schema}`));
        parasolid[`${name}-${schema}.${ending}`] = bytes;
        save(`${name}-${schema}.${ending}`, bytes);
      }
    }
    await picture(name + "-to-xb");
  }

  // both forms to STEP and to meshes
  let volume;
  for (const [name, bytes] of Object.entries(parasolid)) {
    const stem = name.replace(/\.\w+$/, "");
    const form = name.endsWith("x_t") ? "xt" : "xb";
    await upload(name, bytes);
    await ready();
    assert.deepEqual(await targets(), ["step", "glb", "stl"]);
    const { bytes: step, report } = await convert("step", stem + ".step");
    assert.match(step.subarray(0, 1000).toString(), /AP242_MANAGED_MODEL_BASED_3D_ENGINEERING/);
    assert.equal(report.source.format, form);
    assert.equal(report.source.stability, "experimental");
    assert.ok(report.source.omissions.length > 0);
    assert.ok(report.transfers.some(t => t.reason === "exact_closed_solid"));
    save(`${stem}-from-${form}.step`, step);
    if (!stem.startsWith("motor-13006")) continue;
    await picture(`motor-${form}-to-step`);
    const glb = (await convert("glb", stem + ".glb")).bytes;
    assert.equal(glb.toString("latin1", 0, 4), "glTF");
    save(`${stem}-from-${form}.glb`, glb);
    const stl = (await convert("stl", stem + ".stl")).bytes;
    save(`${stem}-from-${form}.stl`, stl);
    const own = stlVolume(stl);
    assert.ok(own > 0 && Math.abs(own - (volume ?? own)) < 1e-3 * own, `${own} instead of ${volume}`);
    volume = own;
  }

  // a body with an unknown curve stays out, by name and only after a choice
  await upload("mixed.x_t", withUnknownCurve(parasolid["motor-13006.x_t"].toString("latin1")));
  await status("Some parts are missing");
  assert.ok(await page.isDisabled("#convert"));
  assert.match(await page.innerText("#work"), /no supported shared curve/);
  await picture("mixed-refused");
  await page.click("#available");
  await ready();
  const { bytes: rest, report } = await convert("step", "mixed.step");
  assert.deepEqual([report.source.definitions.known, report.source.definitions.incomplete], [1, 1]);
  assert.equal(report.selection.definitions, 1);
  assert.ok(report.selection.excluded.some(id => /^body-\d$/.test(id)));
  save("mixed-rest.step", rest);

  // a file that ends early has no usable part
  await upload("cut.x_b", parasolid["motor-13006.x_b"].subarray(0, 4000));
  await status("invalid Parasolid data");
  assert.ok(await page.isHidden("#download"));

  // Cancel stops the worker, and the next job still works
  await upload("motor.step", motor);
  await ready();
  await page.selectOption("#target", "xt");
  await ready();
  assert.ok(await page.evaluate(() => {
    document.querySelector("#convert").click();
    const isBusy = !document.querySelector("#cancel").hidden;
    document.querySelector("#cancel").click();
    return isBusy;
  }));
  await status("Cancelled");
  await page.setViewportSize({ width: 375, height: 812 });
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await picture("page-phone");
  // an XT or XB file needs its own module alone
  modules();
  await upload("motor.x_b", parasolid["motor-13006.x_b"]);
  await ready();
  await convert("step", "motor.step");
  assert.deepEqual(modules(), ["parasolid"]);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await picture("motor-phone");

  // a module that cannot load is no crash, and the page can try again
  await context.route("**/feruscad_parasolid.wasm", route => route.fulfill({ status: 503 }));
  await page.reload();
  await page.waitForSelector("#choose:enabled");
  await upload("motor.x_t", parasolid["motor-13006.x_t"]);
  await status("could not load");
  await context.unroute("**/feruscad_parasolid.wasm");
  await upload("motor.x_t", parasolid["motor-13006.x_t"]);
  await ready();

  assert.deepEqual(errors, []);
  assert.ok(requests.every(r => /^GET \/(convert\/(|[a-z-]+\.js|style\.css|feruscad_(wasm|parasolid)\.wasm)|style\.css|icon\.svg|fonts\/[a-z-]+\.woff2)$/.test(r)));
  console.log(browser.version(), requests.length, "local GETs, no external requests or errors");
} finally {
  await browser.close();
  server.close();
  if (!keep) rmSync(out, { recursive: true, force: true });
}
