// run after building the site module and CLI, with playwright-core available
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, resolve } from "node:path";
import { chromium } from "playwright-core";
import { assertMatchesCli, assemblyFiles, denseGlb, plateFiles } from "./artifact.mjs";

const cli = resolve(process.argv[2] || "target/debug/feruscad");
const motor = readFileSync("crates/feruscad/tests/samples/motor.step", "utf8");
const none = motor.replaceAll("CYLINDRICAL_SURFACE", "OFFSET_SURFACE").replaceAll(" = PLANE(", " = OFFSET_SURFACE(");
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css",
  ".gz": "application/gzip", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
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
const dir = mkdtempSync(join(tmpdir(), "feruscad-browser-"));

try {
  await new Promise(done => server.listen(0, "127.0.0.1", done));
  const origin = "http://127.0.0.1:" + server.address().port;
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  context.on("request", req => {
    if (!req.url().startsWith(origin + "/") && !req.url().startsWith("blob:" + origin + "/")) errors.push(req.url());
  });
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  page.on("console", msg => { if (msg.type() === "error") errors.push(msg.text()); });
  page.on("pageerror", error => errors.push(error.message));
  const ready = () => page.waitForSelector("#convert:enabled");
  const status = value => page.waitForFunction(s => document.querySelector("#status").textContent.includes(s), value);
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
  await upload("motor.step", motor);
  await ready();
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
  await page.selectOption("#target", "ipt");
  await status("select one solid");
  assert.ok(await page.isDisabled("#convert"));
  assert.ok(await page.isHidden("#download"));

  for (const ext of ["step", "stp", "x_t", "x_b", "iges", "igs", "fcstd", "ipt", "sldprt", "iam", "sldasm", "3mf", "glb", "stl", "obj", "dxf", "svg"]) {
    assert.ok((await page.getAttribute("#file", "accept")).split(",").includes("." + ext));
  }
  async function mesh(name, bytes, target, unit, expectRed = false) {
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
    await page.selectOption("#target", target);
    await ready();
    if (target === "ipt") assert.equal(await page.innerText("#target option:checked"), "Inventor IPT");
    await page.click("#convert");
    await page.waitForSelector("#view canvas");
    await status("verified by reading the output back");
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
    if (target === "ipt") {
      assert.equal(await page.innerText("#command"), `feruscad convert ${name} --to ipt -o ${output}`);
    }
    const result = readFileSync(await file.path());
    writeFileSync(join(dir, name), bytes);
    const args = ["convert", name, "--to", target, "-o", output];
    if (unit) args.push("--unit", unit);
    execFileSync(cli, args, { cwd: dir });
    assertMatchesCli(result, join(dir, output));
    console.log(name, "to", target, "preview visible and download matches CLI");
    return result;
  }
  const plate = plateFiles(cli, dir);
  const ipt = await mesh("block.step", plate.step, "ipt");
  await mesh("block.ipt", ipt, "glb");
  await mesh("plate.IPT", plate.ipt, "ipt");
  await mesh("plate.sldprt", plate.sldprt, "step");
  const core = await mesh("motor.step", motor, "3mf");
  const xt = await mesh("motor.step", motor, "xt");
  await mesh("motor.x_t", xt, "step");
  await mesh("motor.step", motor, "iges");
  await mesh("motor.step", motor, "fcstd");
  const obj = await mesh("motor.3mf", core, "obj");
  const glb = await mesh("motor.obj", obj, "glb", "mm");
  const stl = await mesh("motor.glb", glb, "stl");
  await mesh("motor.stl", stl, "3mf", "mm");
  await mesh("paint.3mf", readFileSync("crates/exchange/tests/fixtures/appearance.3mf"), "3mf", null, true);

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
  await status("64 MiB local CLI limit");
  assert.match(await page.innerText("#status"), /25 MiB/);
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

  // real assembly refusals through the real engine: missing siblings vs damaged/unsupported
  const assemblies = assemblyFiles();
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
  assert.ok(requests.every(r => /^GET \/(convert\/(|[a-z-]+\.js|style\.css|feruscad_wasm\.wasm\.gz)|style\.css|icon\.svg|fonts\/[a-z-]+\.woff2)$/.test(r)));
  console.log(browser.version(), requests.length, "local GETs, no external requests or errors");
} finally {
  await browser.close();
  server.close();
  rmSync(dir, { recursive: true, force: true });
}
