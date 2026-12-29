// checks the dedicated converter pages end to end. Needs both built converter modules, the CLI and playwright-core:
//   node site/tests/convert-seo.mjs [path to feruscad]
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { assertMatchesCli, assemblyFiles, plateFiles } from "../../crates/wasm/tests/artifact.mjs";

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
  svg(bytes) {
    const svg = bytes.toString();
    assert.match(svg, /<svg [^>]*width="101\.6mm" height="101\.6mm"/);
    assert.match(svg, /<g id="flange"/);
    assert.match(svg, /<g id="bore"/);
  },
};
const routes = [
  { slug: "step-to-stl", target: "stl", files: [["motor.step", motor], ["motor.stp", motor]], modules: [core],
    facts: [/millimeters/, /names and colors are dropped/, /triangles/] },
  { slug: "step-to-3mf", target: "3mf", files: [["motor.step", motor]], modules: [core],
    facts: [/keeps its name/, /face colors/, /millimeters recorded/] },
  { slug: "solidworks-to-step", target: "step", files: [["plate.sldprt", plate.sldprt]], modules: [core],
    facts: [/feature tree/, /\.sldasm/, /command line/, /Accept listed geometry repairs/] },
  { slug: "fusion-to-step", target: "step", files: [["plate.f3d", plate.f3d], ["plate.f3z", plate.f3z]], modules: [core, extended],
    facts: [/timeline/, /parameters/, /25 MiB and 500,000 triangles/, /64 MiB/] },
  { slug: "inventor-to-step", target: "step", files: [["plate.ipt", plate.ipt]], modules: [core, extended],
    facts: [/Feature history/, /\.iam/, /command line/] },
  { slug: "dxf-to-svg", target: "svg", files: [["flange.dxf", flange]], modules: [core], sample: true,
    facts: [/Source unit/, /Cut/, /Picture/, /named group/] },
];
const paths = ["/convert/", ...routes.map(route => `/convert/${route.slug}/`)];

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
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: ["--disable-gpu"] });

try {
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
  const status = value => page.waitForFunction(s => document.querySelector("#status").textContent.includes(s), value);
  const drop = (name, buffer) => page.evaluate(({ name, encoded }) => {
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([Uint8Array.from(atob(encoded), c => c.charCodeAt(0))], name));
    window.dispatchEvent(new DragEvent("drop", { cancelable: true, dataTransfer }));
  }, { name, encoded: buffer.toString("base64") });
  const shot = async (name, fullPage = false) => {
    if (shots) await page.screenshot({ path: join(shots, name + ".png"), fullPage });
  };
  if (shots) mkdirSync(shots, { recursive: true });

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
    const surface = target === "svg" ? "#view img" : "#view canvas";
    await page.waitForSelector(surface);
    if (target === "svg") {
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
    for (const extension of [".step", ".stp", ".sldprt", ".f3d", ".f3z", ".ipt", ".dxf", ".svg", ".3mf"]) {
      assert.ok(info.accept.split(",").includes(extension));
    }
    assert.equal(await page.locator("#sample").count(), !route || route.sample ? 1 : 0);
    if (route) {
      const guidance = (await page.locator(".guide").allInnerTexts()).join("\n");
      assert.ok(guidance.split(/\s+/).length > 180, `${path}: thin guidance`);
      for (const fact of route.facts) assert.match(guidance, fact, path);
      assert.ok(info.links.includes(origin + "/") && info.links.includes(origin + "/convert/"));
    }
    for (const other of routes) {
      if (other !== route) assert.ok(info.links.includes(`${origin}/convert/${other.slug}/`), `${path} links to ${other.slug}`);
    }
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
  assert.deepEqual(locations, ["/", ...paths].map(path => canonicalOrigin + path));
  const robots = await (await context.request.get(origin + "/robots.txt")).text();
  assert.match(robots, /^User-agent: \*$/m);
  assert.match(robots, /^Sitemap: https:\/\/feruscad\.com\/sitemap\.xml$/m);
  assert.doesNotMatch(robots, /^Disallow: \S/m);

  // real conversions, compared byte for byte with the command line
  for (const route of routes) {
    const path = `/convert/${route.slug}/`;
    for (const [index, [name, bytes]] of route.files.entries()) {
      await goto(path);
      assert.deepEqual(modules(), [core]);
      await (index ? drop(name, bytes) : upload(name, bytes));
      await planned(name);
      assert.equal(await page.inputValue("#target"), route.target);
      assert.deepEqual(modules(), route.modules);
      await assertPublicCopy(`${path} ${name} planned`);
      await assertLayout(`${path} ${name} planned`);
      await page.click("#convert");
      await status("Converted and checked");
      await assertPreview(route.target);
      await assertPublicCopy(`${path} ${name} converted`);
      await assertLayout(`${path} ${name} converted`);
      if (!index) await shot(`${route.slug}-converted-desktop`);
      const waiting = page.waitForEvent("download");
      await page.click("#download");
      const download = await waiting;
      const output = download.suggestedFilename();
      assert.equal(output, name.replace(/\.[^.]*$/, "." + route.target));
      const result = readFileSync(await download.path());
      checks[route.target](result);
      writeFileSync(join(dir, name), bytes);
      const args = ["convert", name, "--to", route.target, "-o", output];
      if (route.target === "svg") args.push("--svg-look", "cut");
      assert.equal(await page.innerText("#command"), "feruscad " + args.join(" "));
      execFileSync(cli, args, { cwd: dir });
      assertMatchesCli(result, join(dir, output));
      console.log(path, name, "->", output, result.length, "bytes, preview visible, matches the command line");
    }
  }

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
  await page.locator("#items input").first().uncheck();
  await status("Plan ready");
  assert.match(await page.innerText("#command"), / --select layer-\d/);

  await goto("/convert/");
  await upload("motor.step", motor);
  await planned("motor.step");
  assert.equal(await page.inputValue("#target"), "glb");

  const assemblies = assemblyFiles();
  for (const [slug, name, bytes, member] of [
    ["solidworks-to-step", "frame.sldasm", assemblies.sldasm, "pin.sldprt"],
    ["inventor-to-step", "frame.iam", assemblies.iam, "pin.ipt"],
  ]) {
    await goto(`/convert/${slug}/`);
    await upload(name, bytes);
    await status(member);
    assert.ok(await page.isDisabled("#convert"));
    assert.equal(await page.innerText("#command"), `feruscad convert ${name} --to step -o frame.step`);
    await assertPublicCopy(`${slug} missing part`);
  }
  console.log("Targets can change, other formats fall back and assemblies show the right command");

  // phone and desktop layouts in both color schemes
  for (const [label, viewport] of [["desktop", { width: 1280, height: 900 }],
    ["mobile", { width: 390, height: 664 }], ["small", { width: 375, height: 667 }]]) {
    await page.setViewportSize(viewport);
    for (const colorScheme of ["light", "dark"]) {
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
    if (label === "desktop") continue;
    for (const { slug, target, files: [[name, bytes]] } of routes) {
      await goto(`/convert/${slug}/`);
      await upload(name, bytes);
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
  assert.deepEqual(errors, []);
  console.log("Layouts fit at 1280x900, 390x664 and 375x667 with no page or network errors");
} finally {
  await browser.close();
  server.close();
  rmSync(dir, { recursive: true, force: true });
}
