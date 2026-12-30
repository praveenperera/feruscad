// checks the dedicated converter pages end to end. Needs both built converter modules, the CLI and playwright-core:
//   node site/tests/convert-seo.mjs [path to feruscad]
import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { extname, join, resolve } from "node:path";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import { assertMatchesCli, assemblyFiles, plateFiles } from "../../crates/wasm/tests/artifact.mjs";

const run = promisify(execFile);
const { chromium } = createRequire(import.meta.url)("playwright-core");

const root = resolve(fileURLToPath(new URL("../..", import.meta.url)));
const site = join(root, "site");
const cli = resolve(process.argv[2] || join(root, "target/debug/feruscad"));
const shots = process.env.SCREENSHOT_DIR;
const canonicalOrigin = "https://feruscad.com";
const core = "/convert/feruscad_wasm.wasm.gz";
const extended = "/convert/feruscad_wasm_cadmpeg.wasm.gz";
const forbidden = /\b(?:webassembly|wasm|web\s*worker|worker|cadmpeg|readback|read-back|native_verified|allow-fixed|srcdoc|blob:|buffer\s+limit|protocol\s+mismatch|showcase\s+modeler|local\s+cli|physical(?:ly)?\s+(?:testing|tested)|\d+\s*ms|~\s*\d+\s*s)\b/i;
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".gz": "application/gzip",
  ".svg": "image/svg+xml", ".woff2": "font/woff2", ".xml": "application/xml", ".txt": "text/plain", ".webp": "image/webp" };

for (const module of [core, extended]) assert.ok(existsSync(site + module), `build ${module} with site/build-convert.sh first`);

const dir = mkdtempSync(join(tmpdir(), "feruscad-convert-seo-"));
const plate = plateFiles(cli, dir);
const motor = readFileSync(join(root, "crates/feruscad/tests/samples/motor.step"));
const flange = Buffer.from(("0 SECTION 2 HEADER 9 $INSUNITS 70 1 0 ENDSEC 0 SECTION 2 ENTITIES " +
  "0 CIRCLE 8 flange 10 0 20 0 40 2 0 CIRCLE 8 bore 10 0 20 0 40 1 0 TEXT 8 notes 10 0 20 0 40 1 1 M6 0 ENDSEC 0 EOF")
  .replaceAll(" ", "\n") + "\n");

const sample = path => readFileSync(join(root, path));
writeFileSync(join(dir, "motor.step"), motor);
execFileSync(cli, ["convert", "motor.step", "--to", "xt", "-o", "motor.x_t"], { cwd: dir });
execFileSync(cli, ["convert", "motor.step", "--to", "xb", "-o", "motor.x_b"], { cwd: dir });
execFileSync(cli, ["export", "plate.fcad", "--fcstd", "plate.FCStd"], { cwd: dir });
plate.fcstd = readFileSync(join(dir, "plate.FCStd"));
writeFileSync(join(dir, "pin.fcad"), `fn build() -> Result<Design> {
    let pin = cylinder(radius: 5mm, height: 10mm, at: (0mm, 0mm, 0mm))?
    design(parts: [part("pin", pin)?])
}`);
execFileSync(cli, ["export", "pin.fcad", "--step", "pin.step"], { cwd: dir });
execFileSync(cli, ["convert", "pin.step", "--to", "xb", "-o", "pin.x_b"], { cwd: dir });
const parasolid = { text: readFileSync(join(dir, "motor.x_t")), binary: readFileSync(join(dir, "motor.x_b")), pin: readFileSync(join(dir, "pin.x_b")) };
const rounded = sample("crates/files/src/fcstd/samples/allfillet3.FCStd");
const cylinder = sample("crates/files/src/fcstd/samples/cyl2.FCStd");
const drilled = sample("crates/files/tests/files/iges/drilled.trim.igs");
const ball = sample("crates/files/tests/files/iges/ball.brep.igs");
const mesh = sample("models/ladder/given/machine.stl");
const artwork = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="4in" height="4in" viewBox="0 0 4 4">
<g id="flange"><circle cx="2" cy="2" r="2" fill="red"/></g>
<g id="bore"><circle cx="2" cy="2" r="1"/><path d="M1.5 2C1.7 1.6 2.3 1.6 2.5 2"/></g>
<text x="1" y="1">M6</text><image href="photo.png" width="1" height="1"/></svg>
`);

// one circular edge runs the same way on both of its faces, as in crates/exchange/tests/parasolid_repair.rs
function reversedOutline(bytes) {
  const data = Buffer.from(bytes);
  for (let i = 0; i + 46 <= data.length; i++) {
    if (data.readUInt16BE(i) === 17 && data.readUInt16BE(i + 23) === 17 && data.readUInt16BE(i + 2) === data.readUInt16BE(i + 8) &&
        data.readUInt16BE(i + 25) === data.readUInt16BE(i + 31) && data[i + 22] === 0x2b && data[i + 45] === 0x2d) {
      data[i + 22] = 0x2d;
      return data;
    }
  }
  assert.fail("expected a pair of opposite ring fins");
}
// turns the first plane into a surface type that the converter does not read
function unsupportedSurface(bytes) {
  const lines = bytes.toString("latin1").split("\n");
  const entry = lines.findIndex(line => line[72] === "D" && line.slice(0, 8).trim() === "108");
  const record = lines.findIndex(line => line[72] === "P" && Number(line.slice(73)) === Number(lines[entry].slice(8, 16)));
  assert.ok(entry >= 0 && record >= 0);
  for (const at of [entry, entry + 1]) lines[at] = "140".padStart(8) + lines[at].slice(8);
  assert.ok(lines[record].startsWith("108,"));
  lines[record] = "140" + lines[record].slice(3);
  return Buffer.from(lines.join("\n"), "latin1");
}

const stepText = bytes => assert.match(bytes.toString("latin1"), /^ISO-10303-21;[^]*MANIFOLD_SOLID_BREP[^]*END-ISO-10303-21;\s*$/);
const checks = {
  stl(bytes) {
    const count = bytes.readUInt32LE(80);
    assert.ok(count > 0);
    assert.equal(bytes.length, 84 + 50 * count);
  },
  "3mf"(bytes) {
    assert.equal(bytes.subarray(0, 4).toString("latin1"), "PK\x03\x04");
    assert.ok(bytes.includes("3D/3dmodel.model"));
  },
  step: stepText,
  dxf(bytes) {
    const dxf = bytes.toString().replaceAll("\r", "");
    assert.match(dxf, /\$INSUNITS\n *70\n *4\n/);
    for (const entity of ["CIRCLE", "SPLINE"]) assert.match(dxf, new RegExp(`^${entity}$`, "m"));
    for (const layer of ["flange", "bore"]) assert.match(dxf, new RegExp(`^${layer}$`, "m"));
    assert.match(dxf, /^50\.8$/m);
  },
  svg(bytes) {
    const svg = bytes.toString();
    assert.match(svg, /<svg [^>]*width="101\.6mm" height="101\.6mm"/);
    assert.match(svg, /<g id="flange"/);
    assert.match(svg, /<g id="bore"/);
  },
};
const routes = [
  { slug: "step-to-stl", siblings: ["step-to-3mf", "solidworks-to-step", "fusion-to-step", "inventor-to-step", "dxf-to-svg", "fusion-to-stl", "solidworks-to-stl", "stl-to-3mf"],
    target: "stl", files: [["motor.step", motor], ["motor.stp", motor]], modules: [core],
    facts: [/millimeters/, /names and colors are dropped/, /triangles/] },
  { slug: "step-to-3mf", siblings: ["step-to-stl", "solidworks-to-step", "fusion-to-step", "inventor-to-step", "dxf-to-svg", "stl-to-3mf"],
    target: "3mf", files: [["motor.step", motor]], modules: [core],
    facts: [/keeps its name/, /face colors/, /millimeters recorded/] },
  { slug: "solidworks-to-step", siblings: ["solidworks-to-stl", "step-to-stl", "step-to-3mf", "fusion-to-step", "inventor-to-step", "dxf-to-svg", "parasolid-to-step", "iges-to-step"],
    target: "step", files: [["plate.sldprt", plate.sldprt]], modules: [core],
    facts: [/feature tree/, /\.sldasm/, /command line/, /Accept listed geometry repairs/] },
  { slug: "fusion-to-step", siblings: ["fusion-to-stl", "step-to-stl", "step-to-3mf", "solidworks-to-step", "inventor-to-step", "dxf-to-svg", "freecad-to-step"],
    target: "step", files: [["plate.f3d", plate.f3d], ["plate.f3z", plate.f3z]], modules: [core, extended],
    facts: [/timeline/, /parameters/, /25 MiB and 500,000 triangles/, /64 MiB/] },
  { slug: "inventor-to-step", siblings: ["step-to-stl", "step-to-3mf", "solidworks-to-step", "fusion-to-step", "dxf-to-svg", "parasolid-to-step", "iges-to-step"],
    target: "step", files: [["plate.ipt", plate.ipt]], modules: [core, extended],
    facts: [/Feature history/, /\.iam/, /command line/] },
  { slug: "dxf-to-svg", siblings: ["svg-to-dxf", "step-to-stl", "step-to-3mf", "solidworks-to-step", "fusion-to-step", "inventor-to-step"],
    target: "svg", files: [["flange.dxf", flange]], modules: [core], sample: true,
    facts: [/Source unit/, /Cut/, /Picture/, /named group/] },
  { slug: "fusion-to-stl", siblings: ["fusion-to-step", "solidworks-to-stl", "step-to-stl", "step-to-3mf", "stl-to-3mf"],
    target: "stl", files: [["plate.f3d", plate.f3d], ["plate.f3z", plate.f3z]], modules: [core, extended], size: [20, 16, 10],
    facts: [/timeline/, /3MF/, /25 MiB and 500,000 triangles/, /64 MiB/, /filament/] },
  { slug: "solidworks-to-stl", siblings: ["solidworks-to-step", "fusion-to-stl", "step-to-stl", "step-to-3mf", "stl-to-3mf"],
    target: "stl", files: [["plate.sldprt", plate.sldprt]], modules: [core], size: [20, 16, 10],
    facts: [/feature tree/, /\.sldasm/, /command line/, /Accept listed geometry repairs/, /3MF/] },
  { slug: "freecad-to-step", siblings: ["parasolid-to-step", "iges-to-step", "solidworks-to-step", "fusion-to-step", "step-to-stl", "step-to-3mf"],
    target: "step", files: [["rounded.FCStd", rounded], ["cylinder.fcstd", cylinder]], modules: [core], solids: /CYLINDRICAL_SURFACE/,
    facts: [/Sketches/, /Body history/, /Spreadsheets, expressions/, /Recompute/] },
  { slug: "parasolid-to-step", siblings: ["iges-to-step", "solidworks-to-step", "freecad-to-step", "inventor-to-step", "step-to-stl", "step-to-3mf"],
    target: "step", files: [["motor.x_t", parasolid.text], ["motor.x_b", parasolid.binary]], modules: [core], solids: /CYLINDRICAL_SURFACE/,
    facts: [/\.x_t/, /\.x_b/, /cylinders, cones/, /Accept listed geometry repairs/] },
  { slug: "iges-to-step", siblings: ["parasolid-to-step", "freecad-to-step", "solidworks-to-step", "inventor-to-step", "step-to-stl", "step-to-3mf"],
    target: "step", files: [["drilled.igs", drilled], ["ball.iges", ball]], modules: [core], solids: /(?:CYLINDRICAL|SPHERICAL)_SURFACE/,
    facts: [/gap or a missing face/, /unsupported surface type/, /doesn't fill gaps/, /Use all available items/] },
  { slug: "stl-to-3mf", siblings: ["step-to-3mf", "step-to-stl", "fusion-to-stl", "solidworks-to-stl"],
    target: "3mf", files: [["bracket.stl", mesh, "mm"], ["bracket.stl", mesh, "in"]], modules: [core],
    facts: [/no unit/, /25\.4 times too small/, /compressed/, /does not rebuild smooth CAD surfaces/] },
  { slug: "svg-to-dxf", siblings: ["dxf-to-svg", "step-to-stl", "stl-to-3mf"],
    target: "dxf", files: [["flange.svg", artwork]], modules: [core], sample: true,
    facts: [/Photos and other embedded images/, /Source unit/, /pixels/, /effects/, /splines/] },
];
const partners = [["fusion-to-step", "fusion-to-stl"], ["solidworks-to-step", "solidworks-to-stl"],
  ["dxf-to-svg", "svg-to-dxf"], ["step-to-3mf", "stl-to-3mf"]];
for (const [a, b] of partners) {
  for (const [from, to] of [[a, b], [b, a]]) assert.ok(routes.find(route => route.slug === from).siblings.includes(to));
}
const paths = ["/convert/", ...routes.map(route => `/convert/${route.slug}/`)];


const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: ["--disable-gpu"] });

// a site origin, browser context and request log of its own, so lanes can run side by side
async function openLane() {
  const requests = [], errors = [];
  const server = createServer((req, res) => {
    const { pathname } = new URL(req.url, "http://localhost");
    requests.push(pathname);
    const file = join(site, pathname.endsWith("/") ? pathname + "index.html" : pathname);
    if (!file.startsWith(site + "/") || !types[extname(file)] || !existsSync(file)) {
      res.writeHead(404).end();
      return;
    }
    res.setHeader("Content-Type", types[extname(file)]);
    res.setHeader("Cache-Control", "no-store");
    res.end(readFileSync(file));
  });
  await new Promise(done => server.listen(0, "127.0.0.1", done));
  const origin = "http://127.0.0.1:" + server.address().port;
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  context.on("request", req => {
    if (!req.url().startsWith(origin + "/") && !req.url().startsWith("blob:" + origin + "/")) errors.push("external " + req.url());
  });
  context.on("response", res => { if (res.status() >= 400) errors.push(res.status() + " " + res.url()); });
  const page = await context.newPage();
  page.setDefaultTimeout(30000);
  page.on("console", msg => { if (msg.type() === "error") errors.push(msg.text()); });
  page.on("pageerror", error => errors.push(error.message));

  const goto = async path => {
    requests.length = 0;
    await page.goto(origin + path);
    await page.waitForSelector("#choose:enabled");
  };
  const modules = () => requests.filter(path => path.endsWith(".wasm.gz"));
  const upload = (name, buffer) => page.setInputFiles("#file", { name, mimeType: "application/octet-stream", buffer });
  const planned = async name => {
    await page.waitForFunction(n => document.querySelector("#name").textContent === n, name);
    await page.waitForSelector("#convert:enabled");
  };
  const command = () => page.innerText("#command");
  // STL has no unit, so nothing can be planned until the visitor names one
  const chooseUnit = async unit => {
    await status("Choose the source unit for this mesh.");
    assert.ok(await page.isVisible("#unit"));
    assert.equal(await page.inputValue("#unit"), "");
    assert.ok(await page.isDisabled("#convert"));
    assert.ok(await page.isHidden("#terminal"));
    await page.selectOption("#unit", unit);
  };
  const status = value => page.waitForFunction(s => document.querySelector("#status").textContent.includes(s), value)
    .catch(async error => { throw new Error(`expected "${value}", but the page says "${await page.innerText("#status")}"`, { cause: error }); });
  const drop = (name, buffer) => page.evaluate(({ name, encoded }) => {
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([Uint8Array.from(atob(encoded), c => c.charCodeAt(0))], name));
    window.dispatchEvent(new DragEvent("drop", { cancelable: true, dataTransfer }));
  }, { name, encoded: buffer.toString("base64") });
  const shot = async (name, fullPage = false) => {
    if (shots) await page.screenshot({ path: join(shots, name + ".png"), fullPage });
  };
  async function assertPublicCopy(label) {
    const copy = await page.evaluate(() => [document.title, document.querySelector('meta[name="description"]').content,
      document.querySelector("noscript").textContent, document.body.innerText].join("\n"));
    assert.equal(forbidden.exec(copy)?.[0], undefined, `${label}: forbidden public copy`);
  }
  async function assertLayout(label) {
    const layout = await page.evaluate(() => {
      const visible = el => el.checkVisibility() && el.getClientRects().length;
      const outside = [...document.querySelectorAll("main *, header *, footer *")].filter(el => {
        if (!visible(el) || el.closest("svg, #command, legend, #items, #transfers")) return false;
        const box = el.getBoundingClientRect();
        return box.width && (box.left < -1 || box.right > innerWidth + 1);
      }).map(el => el.outerHTML.slice(0, 120));
      const bars = [...document.querySelectorAll("main *")].filter(el => {
        const style = getComputedStyle(el);
        return parseFloat(style.borderLeftWidth) > 2 && style.borderLeftStyle !== "none";
      }).map(el => el.outerHTML.slice(0, 120));
      const small = [...document.querySelectorAll("main p, main li, main td, main button, main select")]
        .filter(el => visible(el) && !el.closest("#transfers, #inventory") && parseFloat(getComputedStyle(el).fontSize) < 14)
        .map(el => el.outerHTML.slice(0, 120));
      return { overflow: document.documentElement.scrollWidth - innerWidth, outside, bars, small };
    });
    assert.ok(layout.overflow <= 0, `${label}: page overflows by ${layout.overflow}px`);
    assert.deepEqual(layout.outside, [], `${label}: elements outside the viewport`);
    assert.deepEqual(layout.bars, [], `${label}: thick left borders`);
    assert.deepEqual(layout.small, [], `${label}: text under 14px`);
  }
  async function assertPreview(target) {
    const surface = ["svg", "dxf"].includes(target) ? "#view img" : "#view canvas";
    await page.waitForSelector(surface);
    if (["svg", "dxf"].includes(target)) {
      assert.ok(await page.locator(surface).evaluate(async img => { await img.decode(); return img.naturalWidth > 0; }));
      return;
    }
    await page.waitForFunction(selector => {
      const canvas = document.querySelector(selector);
      const { data } = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
      let painted = 0;
      for (let i = 3; i < data.length; i += 4) if (data[i]) painted++;
      return painted > 100;
    }, surface);
  }

  async function close() {
    await context.close();
    server.close();
    assert.deepEqual(errors, []);
  }
  return { origin, context, page, goto, modules, upload, planned, status, command, chooseUnit, drop, shot,
    assertPublicCopy, assertLayout, assertPreview, close };
}
if (shots) mkdirSync(shots, { recursive: true });

async function checkMetadata({ origin, context, page, goto, assertPublicCopy, assertLayout }) {
  // metadata, structure and links
  const seen = { title: new Map(), description: new Map(), h1: new Map(), guidance: new Map() };
  const links = new Set();
  let converterIds;
  for (const path of paths) {
    await goto(path);
    const route = routes.find(r => path === `/convert/${r.slug}/`);
    const info = await page.evaluate(() => {
      const main = document.querySelector("main");
      return {
        title: document.title,
        description: document.querySelector('meta[name="description"]').content,
        canonicals: [...document.querySelectorAll('link[rel="canonical"]')].map(l => l.getAttribute("href")),
        csp: document.querySelector('meta[http-equiv="Content-Security-Policy"]').content,
        h1: [...document.querySelectorAll("h1")].map(h => h.textContent.trim()),
        inline: document.querySelectorAll("style, script:not([src]), [style], [onclick]").length,
        guidance: [...document.querySelectorAll(".guide li, .guide p, .guide td")].map(el => el.textContent.trim()),
        ids: [...main.querySelectorAll("[id]")].map(el => el.id).filter(id => id !== "sample"),
        links: [...document.querySelectorAll("a[href]")].map(a => a.href),
        accept: document.querySelector("#file").accept,
      };
    });
    assert.deepEqual(info.canonicals, [canonicalOrigin + path]);
    assert.ok(info.links.includes("https://github.com/praveenperera/feruscad/issues/new?template=bug_report.yml"),
      `${path}: missing preselected bug report link`);
    assert.equal(info.h1.length, 1);
    assert.equal(info.inline, 0, `${path}: inline script or style`);
    assert.equal(info.csp, "default-src 'self'; connect-src 'self'; img-src 'self' blob: data:; worker-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self';");
    assert.ok(info.title.length >= 15 && info.title.length <= 65, `${path}: title is ${info.title.length} characters`);
    if (route) assert.ok(info.description.length >= 90 && info.description.length <= 170, `${path}: description is ${info.description.length} characters`);
    for (const [kind, value] of [["title", info.title], ["description", info.description], ["h1", info.h1[0]],
      ...info.guidance.filter(line => line.length > 40).map(line => ["guidance", line])]) {
      assert.equal(seen[kind].get(value), undefined, `${path}: repeated ${kind} "${value}"`);
      seen[kind].set(value, path);
    }
    // every page carries the same converter controls
    converterIds ??= info.ids;
    assert.deepEqual(info.ids, converterIds, `${path}: converter markup differs from /convert/`);
    for (const extension of [".step", ".stp", ".sldprt", ".f3d", ".f3z", ".ipt", ".dxf", ".svg", ".3mf",
      ".fcstd", ".x_t", ".x_b", ".iges", ".igs", ".stl"]) {
      assert.ok(info.accept.split(",").includes(extension));
    }
    assert.equal(await page.locator("#sample").count(), !route || route.sample ? 1 : 0);
    if (route) {
      const guidance = (await page.locator(".guide").allInnerTexts()).join("\n");
      assert.ok(guidance.split(/\s+/).length > 180, `${path}: thin guidance`);
      for (const fact of route.facts) assert.match(guidance, fact, path);
      assert.ok(info.links.includes(origin + "/") && info.links.includes(origin + "/convert/"));
    }
    // the converter page links to every route, and each route to the ones a visitor may want next
    const linked = await page.locator(".routes a").evaluateAll(links => links.map(link => link.href));
    assert.equal(new Set(linked).size, linked.length, `${path}: repeated links`);
    const expected = route ? route.siblings : routes.map(r => r.slug);
    assert.deepEqual(linked.filter(link => /\/convert\/./.test(new URL(link).pathname)).sort(),
      expected.map(slug => `${origin}/convert/${slug}/`).sort(), `${path}: links to other converters`);
    for (const link of info.links) if (link.startsWith(origin)) links.add(link);
    await assertPublicCopy(path + " initial");
    await assertLayout(path + " desktop");
  }
  for (const link of links) {
    const { pathname, hash } = new URL(link);
    const html = await context.request.get(origin + pathname);
    assert.equal(html.status(), 200, link);
    if (hash) assert.match(await html.text(), new RegExp(`id="${hash.slice(1)}"`), link);
  }
  console.log(paths.length, "pages have unique metadata and guidance,", links.size, "internal links work");

  const sitemap = await context.request.get(origin + "/sitemap.xml");
  const locations = await page.evaluate(xml => {
    const doc = new DOMParser().parseFromString(xml, "application/xml");
    if (doc.querySelector("parsererror")) return null;
    return [...doc.querySelectorAll("urlset > url > loc")].map(loc => loc.textContent);
  }, await sitemap.text());
  assert.deepEqual(locations, ["/", "/agents/", "/tools/", "/tools/organizer/", "/tools/drill-guide/", "/tools/hose-adapter/", "/tools/project-box/", ...paths].map(path => canonicalOrigin + path));
  const robots = await (await context.request.get(origin + "/robots.txt")).text();
  assert.match(robots, /^User-agent: \*$/m);
  assert.match(robots, /^Sitemap: https:\/\/feruscad\.com\/sitemap\.xml$/m);
  assert.doesNotMatch(robots, /^Disallow: \S/m);
}

function stlSize(bytes) {
  const low = [Infinity, Infinity, Infinity], high = [-Infinity, -Infinity, -Infinity];
  for (let at = 84; at < bytes.length; at += 50) {
    for (let i = 0; i < 9; i++) {
      const value = bytes.readFloatLE(at + 12 + 4 * i);
      low[i % 3] = Math.min(low[i % 3], value);
      high[i % 3] = Math.max(high[i % 3], value);
    }
  }
  return high.map((value, axis) => value - low[axis]);
}

// real conversions, compared byte for byte with the command line
async function checkConversions(lane, route) {
  const { page, goto, modules, upload, drop, planned, status, command, chooseUnit, shot, assertPublicCopy, assertLayout, assertPreview } = lane;
  const path = `/convert/${route.slug}/`;
  const outputs = [];
  for (const [index, [name, bytes, unit]] of route.files.entries()) {
    const label = [path, name, unit].filter(Boolean).join(" ");
    const cwd = mkdtempSync(join(dir, route.slug + "-"));
    await goto(path);
    assert.deepEqual(modules(), [core]);
    await (index ? drop(name, bytes) : upload(name, bytes));
    if (unit) {
      await page.waitForFunction(n => document.querySelector("#name").textContent === n, name);
      await status("Choose the source unit for this mesh.");
      await assertPublicCopy(label + " needs a unit");
      await assertLayout(label + " needs a unit");
      if (!index) await shot(route.slug + "-unit-desktop");
      await chooseUnit(unit);
    }
    await planned(name);
    if (unit) assert.match(await page.innerText("#scale"), new RegExp(`1 source unit = ${unit === "in" ? "25\\.4" : 1} mm`));
    assert.equal(await page.inputValue("#target"), route.target);
    assert.deepEqual(modules(), route.modules);
    await assertPublicCopy(label + " planned");
    await assertLayout(label + " planned");
    await page.click("#convert");
    await status("Converted and checked");
    await assertPreview(route.target);
    await assertPublicCopy(label + " converted");
    await assertLayout(label + " converted");
    if (!index) await shot(`${route.slug}-converted-desktop`);
    const waiting = page.waitForEvent("download");
    await page.click("#download");
    const download = await waiting;
    const output = download.suggestedFilename();
    assert.equal(output, name.replace(/\.[^.]*$/, "." + route.target));
    const result = readFileSync(await download.path());
    checks[route.target](result);
    if (route.solids) assert.match(result.toString("latin1"), route.solids);
    if (route.size) assert.deepEqual(stlSize(result), route.size);
    writeFileSync(join(cwd, name), bytes);
    const args = ["convert", name, "--to", route.target, "-o", output];
    if (unit) args.push("--unit", unit);
    if (route.target === "svg") args.push("--svg-look", "cut");
    assert.equal(await command(), "feruscad " + args.join(" "));
    await run(cli, args, { cwd });
    assertMatchesCli(result, join(cwd, output));
    outputs.push(join(cwd, output));
    console.log(label, "->", output, result.length, "bytes, preview visible, matches the command line");
  }
  if (route.slug === "stl-to-3mf") {
    const [millimeters, inches] = await Promise.all(outputs.map(async file => {
      const { stdout } = await run("unzip", ["-p", file, "3D/3dmodel.model"], { maxBuffer: 1 << 26 });
      assert.match(stdout, /<model unit="millimeter"/);
      const xs = [...stdout.matchAll(/<vertex x="([^"]+)"/g)].map(match => Number(match[1]));
      return { width: Math.max(...xs) - Math.min(...xs), triangles: stdout.match(/<triangle /g).length };
    }));
    assert.equal(millimeters.triangles, mesh.readUInt32LE(80));
    assert.equal(inches.triangles, millimeters.triangles);
    assert.ok(Math.abs(inches.width / millimeters.width - 25.4) < 1e-4);
  }
}

async function checkTargets({ page, goto, upload, planned, status, assertPublicCopy }) {
  // the preset is a starting point, never a lock
  await goto("/convert/step-to-stl/");
  await upload("motor.step", motor);
  await planned("motor.step");
  await page.selectOption("#target", "glb");
  await page.waitForSelector("#convert:enabled");
  assert.equal(await page.inputValue("#target"), "glb");
  await page.click("#convert");
  await status("Converted and checked");
  assert.equal(await page.innerText("#download"), "Download motor.glb");
  await upload("flange.dxf", flange);
  await planned("flange.dxf");
  assert.equal(await page.inputValue("#target"), "svg");
  await upload("plate.sldprt", plate.sldprt);
  await planned("plate.sldprt");
  assert.equal(await page.inputValue("#target"), "stl");

  await goto("/convert/dxf-to-svg/");
  await upload("motor.step", motor);
  await planned("motor.step");
  assert.equal(await page.inputValue("#target"), "glb");
  await goto("/convert/dxf-to-svg/");
  await page.click("#sample");
  await planned("flange.dxf");
  assert.equal(await page.inputValue("#target"), "svg");
  assert.ok(await page.isVisible("#look"));
  assert.ok(await page.isVisible("#unit"));
  await page.selectOption("#look", "picture");
  await page.waitForSelector("#convert:enabled");
  await page.selectOption("#unit", "in");
  await status("Plan ready");
  assert.equal(await page.innerText("#command"), "feruscad convert flange.dxf --to svg -o flange.svg --unit in --svg-look cut");
  assert.ok(await page.isHidden("#whole"));
  await page.locator("#items input").first().uncheck();
  await status("Plan ready");
  assert.ok(await page.isVisible("#whole"));
  assert.match(await page.innerText("#command"), / --select layer-\d/);

  await goto("/convert/");
  await upload("motor.step", motor);
  await planned("motor.step");
  assert.equal(await page.inputValue("#target"), "glb");
  assert.equal(await page.innerText("#summary"), "Whole file · 2 parts · 1 change to review");
  assert.equal(await page.innerText("#transfers article:visible"), "motor, plug · surface geometry\napproximated · curved faces become small flat triangles");
  assert.ok(await page.isHidden("#counts"), "a complete file needs no table of missing items");
  await page.click("#transfers summary");
  assert.match(await page.innerText("#transfers details"), /^6 kept or translated\n[^]*document · units\ntranslated · mm to m/);

  const assemblies = assemblyFiles();
  for (const [slug, name, bytes, member] of [
    ["solidworks-to-step", "frame.sldasm", assemblies.sldasm, "pin.sldprt"],
    ["inventor-to-step", "frame.iam", assemblies.iam, "pin.ipt"],
    ["solidworks-to-stl", "frame.sldasm", assemblies.sldasm, "pin.sldprt"],
  ]) {
    const { target } = routes.find(route => route.slug === slug);
    await goto(`/convert/${slug}/`);
    await upload(name, bytes);
    await status(member);
    assert.ok(await page.isDisabled("#convert"));
    assert.equal(await page.innerText("#command"), `feruscad convert ${name} --to ${target} -o frame.${target}`);
    await assertPublicCopy(`${slug} missing part`);
  }

  console.log("Targets can change, other formats fall back and assemblies show the right command");
}

// what the guides say about files that are damaged, incomplete or have no scale
async function checkRefusals({ page, goto, upload, planned, status, command, shot, assertPublicCopy, assertLayout, assertPreview }) {
  const converted = async (name, args) => {
    await page.click("#convert");
    await status("Converted and checked");
    assert.equal(await command(), "feruscad " + args.join(" "));
    const waiting = page.waitForEvent("download");
    await page.click("#download");
    const result = readFileSync(await (await waiting).path());
    const cwd = mkdtempSync(join(dir, "refused-"));
    writeFileSync(join(cwd, name), inputs[name]);
    await run(cli, args, { cwd });
    assertMatchesCli(result, join(cwd, args[args.indexOf("-o") + 1]));
  };
  const inputs = {
    "partial.igs": unsupportedSurface(sample("crates/files/tests/files/iges/boss.trim.igs")),
    "reversed.x_b": reversedOutline(parasolid.pin),
    "pixels.svg": Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40"/></svg>'),
  };

  await goto("/convert/iges-to-step/");
  await upload("partial.igs", inputs["partial.igs"]);
  await status("Some parts are missing");
  assert.ok(await page.isDisabled("#convert"));
  assert.ok(await page.isVisible("#counts"));
  assert.match(await page.innerText("#items"), /type 140/);
  assert.match(await page.innerText("#items"), /open, invalid or non-manifold shell/);
  await assertPublicCopy("open IGES surfaces");
  await assertLayout("open IGES surfaces");
  await shot("iges-to-step-incomplete-desktop");
  await page.click("#available");
  await planned("partial.igs");
  await converted("partial.igs", ["convert", "partial.igs", "--to", "step", "-o", "partial.step", "--select", "body-1"]);

  await goto("/convert/parasolid-to-step/");
  await upload("motor.x_b", parasolid.binary);
  await planned("motor.x_b");
  assert.ok(await page.isHidden("#repairs"));
  await upload("reversed.x_b", inputs["reversed.x_b"]);
  await status("Accept listed geometry repairs");
  assert.ok(await page.isDisabled("#convert"));
  assert.ok(await page.isVisible("#repairs"));
  await assertLayout("Parasolid repair");
  await shot("parasolid-to-step-repair-desktop");
  await page.check("#repair");
  await planned("reversed.x_b");
  await converted("reversed.x_b", ["convert", "reversed.x_b", "--to", "step", "-o", "reversed.step", "--allow-repairs"]);

  await goto("/convert/freecad-to-step/");
  await upload("plate.FCStd", plate.fcstd);
  await status("None of the items in this file can be converted.");
  assert.match(await page.innerText("#items"), /Recompute and save the file in FreeCAD/);

  await goto("/convert/stl-to-3mf/");
  await upload("open.stl", sample("proofs/language/semantics/cases/open.stl"));
  await status("Choose the source unit for this mesh.");
  assert.equal(await page.getAttribute("#unit", "aria-invalid"), "true");
  assert.ok(await page.isHidden("#plan"), "nothing is refused before the unit is known");
  await page.selectOption("#unit", "mm");
  await status("None of the items in this file can be converted.");
  assert.match(await page.innerText("#transfers"), /3 open/);

  await goto("/convert/svg-to-dxf/");
  await upload("pixels.svg", inputs["pixels.svg"]);
  await status("Choose a drawing unit to set the file scale.");
  assert.ok(await page.isDisabled("#convert"));
  await assertPublicCopy("SVG in pixels");
  await page.selectOption("#unit", "mm");
  await planned("pixels.svg");
  await converted("pixels.svg", ["convert", "pixels.svg", "--to", "dxf", "-o", "pixels.dxf", "--unit", "mm"]);
  await goto("/convert/svg-to-dxf/");
  await page.click("#sample");
  await planned("flange.svg");
  for (const layer of ["flange", "bore", "bolts"]) assert.match(await page.innerText("#items"), new RegExp(layer));
  assert.equal(await page.inputValue("#target"), "dxf");
  await page.click("#convert");
  await status("Converted and checked");
  await assertPreview("dxf");
  await upload("words.svg", Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="4mm" height="4mm"><text>M6</text><image href="photo.png"/></svg>'));
  await status("no shape");
  console.log("Damaged, incomplete and unscaled files explain what to do");
}

const viewports = [["desktop", { width: 1280, height: 900 }], ["mobile", { width: 390, height: 664 }], ["small", { width: 375, height: 667 }]];
async function checkLayouts({ page, goto, shot, assertLayout }, [label, viewport], colorScheme) {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ colorScheme });
  for (const path of paths) {
    await goto(path);
    const name = `${path === "/convert/" ? "convert" : path.split("/")[2]}-${label}-${colorScheme}`;
    await assertLayout(name);
    if (label !== "desktop") {
      const box = await page.locator("#choose").boundingBox();
      assert.ok(box.height >= 40 && box.width >= 150, `${name}: choose button is ${box.width}x${box.height}`);
      if (path !== "/convert/") {
        assert.ok(box.y + box.height <= viewport.height, `${name}: choose button starts below the first screen`);
      }
    }
    if (label !== "small") {
      await shot(name);
      await shot(name + "-full", true);
    }
    if (path !== "/convert/") {
      const guide = page.locator(".guide").first();
      await guide.scrollIntoViewIfNeeded();
      assert.ok(await guide.isVisible());
    }
  }
}

async function checkPhoneConversions({ page, goto, upload, planned, status, chooseUnit, shot, assertLayout, assertPreview },
  [label, viewport], group) {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ colorScheme: "dark" });
  for (const { slug, target, files: [[name, bytes, unit]] } of group) {
    await goto(`/convert/${slug}/`);
    await upload(name, bytes);
    if (unit) {
      await status("Choose the source unit for this mesh.");
      await assertLayout(`${slug} ${label} needs a unit`);
      if (label === "mobile") await shot(`${slug}-unit-mobile`);
      await chooseUnit(unit);
    }
    await planned(name);
    await assertLayout(`${slug} ${label} planned`);
    for (const control of ["#target", "#convert", "#change"]) assert.ok(await page.isVisible(control));
    await page.click("#convert");
    await status("Converted and checked");
    await assertPreview(target);
    await assertLayout(`${slug} ${label} converted`);
    if (label === "mobile") await shot(`${slug}-converted-mobile`, true);
  }
}

// each job starts from a fresh lane. A few at a time keep the extended module within the memory cap
const phones = viewports.filter(([label]) => label !== "desktop");
const halves = [routes.filter((_, i) => i % 2 === 0), routes.filter((_, i) => i % 2 === 1)];
const jobs = [
  checkMetadata, checkTargets, checkRefusals,
  ...routes.map(route => lane => checkConversions(lane, route)),
  ...phones.flatMap(viewport => halves.map(group => lane => checkPhoneConversions(lane, viewport, group))),
  ...viewports.flatMap(viewport => ["light", "dark"].map(scheme => lane => checkLayouts(lane, viewport, scheme))),
];
const failures = [];
async function work() {
  for (let job = jobs.shift(); job; job = jobs.shift()) {
    const lane = await openLane();
    try {
      await job(lane);
      await lane.close();
    } catch (error) {
      failures.push(error);
      await lane.close().catch(closing => failures.push(closing));
    }
  }
}
try {
  await Promise.all(Array.from({ length: Number(process.env.LANES || 5) }, work));
} finally {
  await browser.close();
  rmSync(dir, { recursive: true, force: true });
}
if (failures.length) throw new AggregateError(failures, failures.map(failure => failure.stack).join("\n\n"));
console.log(`${routes.length} routes convert, and layouts fit at 1280x900, 390x664 and 375x667 with no page or network errors`);
