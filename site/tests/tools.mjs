// Verify the Tools menu on every page and the /tools/ gallery in a browser
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { dirname, extname, join, normalize, resolve } from "node:path";

const { chromium } = createRequire(import.meta.url)("playwright-core");

const SITE_DIR = resolve("site");
const SCREENSHOT_DIR = process.env.SCREENSHOT_DIR ? resolve(process.env.SCREENSHOT_DIR) : "";
if (SCREENSHOT_DIR) mkdirSync(SCREENSHOT_DIR, { recursive: true });

const TOOLS = [
  { path: "/tools/organizer/", name: "Drawer organizer", h1: "Custom drawer organizer." },
  { path: "/tools/drill-guide/", name: "Cabinet pull drill guide", h1: "Cabinet pull drill guide." },
  { path: "/tools/hose-adapter/", name: "Vacuum hose adapter", h1: "Vacuum hose adapter." },
  { path: "/tools/project-box/", name: "Electronics project box", h1: "Electronics project box." },
  { path: "/convert/", name: "CAD converter", h1: "Convert CAD files" },
];
const CONVERSION_ROUTES = [
  "/convert/step-to-stl/",
  "/convert/step-to-3mf/",
  "/convert/fusion-to-stl/",
  "/convert/solidworks-to-stl/",
  "/convert/stl-to-3mf/",
  "/convert/solidworks-to-step/",
  "/convert/fusion-to-step/",
  "/convert/inventor-to-step/",
  "/convert/freecad-to-step/",
  "/convert/parasolid-to-step/",
  "/convert/iges-to-step/",
  "/convert/dxf-to-svg/",
  "/convert/svg-to-dxf/",
];
const GALLERY = { path: "/tools/", name: "All tools", h1: "Tools for CAD and 3D\u00a0printing." };
const MENU = [...TOOLS, GALLERY];
const VIEWPORTS = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "phone", width: 390, height: 664, isPhone: true },
  { name: "small-phone", width: 375, height: 667, isPhone: true },
];
const EDGE_WIDTHS = [320, 480, 481, 784, 785, 1024];
const FORBIDDEN_COPY = /\b(?:webassembly|wasm|web\s*worker|worker|cadmpeg|readback|allow-fixed|local cli|milestone|placeholder|coming soon|soon|planned|upcoming|beta)\b/i;

const passed = (name) => console.log(`ok ${name}`);

/* ---- every page carries the same menu */

const sitePages = readdirSync(SITE_DIR, { recursive: true })
  .filter((file) => file.endsWith("index.html"))
  .map((file) => ({ path: `/${dirname(file)}/`.replace("/./", "/"), html: readFileSync(join(SITE_DIR, file), "utf8") }))
  .filter(({ html }) => html.includes('<header class="top wrap">'));
const pathsWithMenu = sitePages.map(({ path }) => path);
for (const path of ["/", "/agents/", "/tools/organizer/", "/tools/drill-guide/", "/tools/hose-adapter/", "/tools/project-box/", "/convert/", "/convert/step-to-stl/", "/tools/"]) assert.ok(pathsWithMenu.includes(path), path);

const menuOf = (html) => /<details class="tools-menu">[^]*?<\/details>/.exec(html)?.[0];
const sharedMenu = menuOf(sitePages.find(({ path }) => path === "/agents/").html);
for (const { path, html } of sitePages) {
  const menu = menuOf(html);
  assert.equal(menu?.replaceAll(' aria-current="page"', ""), sharedMenu, `${path}: the menu differs from the one on /agents/`);
  const current = [...menu.matchAll(/href="([^"]+)" aria-current="page"/g)].map((match) => match[1]);
  const [closest] = MENU.map((item) => item.path).filter((tool) => path.startsWith(tool)).sort((a, b) => b.length - a.length);
  assert.deepEqual(current, closest ? [closest] : [], `${path}: current page in the menu`);
}
for (const { path, html } of sitePages) {
  const scripts = [...html.matchAll(/<script [^>]*src="([^"]+)"/g)].map((match) => match[1]);
  assert.match(scripts.at(-1), /^(?:\.\.\/)*nav\.js$/, `${path}: nav.js has to load last, so it does not delay the page`);
  if (path.startsWith("/convert/")) {
    assert.equal(html.match(/Runs on your device/g)?.length, 1, `${path}: privacy note`);
    assert.match(html, /href="https:\/\/github\.com\/praveenperera\/feruscad\/issues\/new\?template=bug_report\.yml"/, `${path}: preselected bug report link`);
  }
}
assert.match(readFileSync(join(SITE_DIR, "sitemap.xml"), "utf8"), /<loc>https:\/\/feruscad\.com\/tools\/<\/loc>/);
passed(`the same menu on ${sitePages.length} pages`);

/* ---- browser */

function findChromium() {
  if (process.env.CHROMIUM) return process.env.CHROMIUM;
  if (existsSync(chromium.executablePath())) return chromium.executablePath();
  const cache = join(homedir(), ".cache", "ms-playwright");
  const builds = existsSync(cache) ? readdirSync(cache).filter((name) => name.startsWith("chromium")).sort().reverse() : [];
  return builds
    .flatMap((name) => ["chrome-headless-shell-linux64/chrome-headless-shell", "chrome-linux/chrome", "chrome-linux64/chrome"]
      .map((path) => join(cache, name, path)))
    .find(existsSync);
}

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".woff2": "font/woff2",
  ".webp": "image/webp",
  ".gz": "application/gzip",
};
const missingBuilds = [];
const server = createServer((request, response) => {
  const path = normalize(decodeURIComponent(new URL(request.url, "http://localhost").pathname));
  const file = join(SITE_DIR, path.endsWith("/") ? `${path}index.html` : path);
  if (!file.startsWith(SITE_DIR) || !existsSync(file) || !statSync(file).isFile()) {
    if (path.endsWith(".wasm.gz") || path.endsWith("/downloads.json")) missingBuilds.push(path);
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { "Content-Type": MIME[extname(file)] ?? "application/octet-stream" });
  response.end(readFileSync(file));
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const ORIGIN = `http://127.0.0.1:${server.address().port}`;
const browser = await chromium.launch({ executablePath: findChromium(), args: ["--disable-gpu"] });

async function openPage({ width, height, isPhone = false }, { path = "/", colorScheme = "light", javaScriptEnabled = true } = {}) {
  const context = await browser.newContext({ viewport: { width, height }, colorScheme, hasTouch: isPhone, isMobile: isPhone, javaScriptEnabled });
  context.setDefaultTimeout(20_000);
  const page = await context.newPage();
  const errors = [];
  page.on("console", (message) => { if (message.type() === "error") errors.push(`${message.text()} ${message.location().url}`); });
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(ORIGIN + path);
  return {
    page,
    close: async () => {
      const own = errors.filter((text) => !missingBuilds.some((build) => text.includes(build)));
      assert.deepEqual(own, [], `${path}: errors on the page`);
      await context.close();
    },
  };
}

const trigger = (page) => page.locator(".tools-menu > summary");
const list = (page) => page.locator(".tools-list");
const press = (locator, { isPhone }) => (isPhone ? locator.tap() : locator.click());

async function assertMenuFits(page, label) {
  const boxes = await page.evaluate(() => {
    const box = (element) => { const { left, right, top, bottom, height } = element.getBoundingClientRect(); return { left, right, top, bottom, height }; };
    return {
      overflow: document.documentElement.scrollWidth - innerWidth,
      width: innerWidth,
      height: innerHeight,
      list: box(document.querySelector(".tools-list")),
      header: [...document.querySelector("header nav").children].filter((item) => item.checkVisibility()).map(box),
      brand: box(document.querySelector("header .brand")),
      items: [...document.querySelectorAll(".tools-list a")].map((link) => {
        const { left, right, top, height } = link.getBoundingClientRect();
        const hit = document.elementFromPoint((left + right) / 2, top + height / 2);
        return { height, isOnTop: link.contains(hit), isClipped: link.scrollWidth > link.clientWidth };
      }),
    };
  });
  assert.ok(boxes.overflow <= 0, `${label}: the page scrolls sideways by ${boxes.overflow}px`);
  assert.ok(boxes.list.left >= 0 && boxes.list.right <= boxes.width, `${label}: the menu leaves the window sideways`);
  assert.ok(boxes.list.top >= 0 && boxes.list.bottom <= boxes.height, `${label}: the menu leaves the window at the bottom`);
  assert.equal(boxes.items.length, MENU.length);
  for (const [index, item] of boxes.items.entries()) {
    assert.ok(item.height >= 44, `${label}: ${MENU[index].name} is ${item.height}px tall`);
    assert.ok(item.isOnTop, `${label}: something covers ${MENU[index].name}`);
    assert.ok(!item.isClipped, `${label}: ${MENU[index].name} is cut off`);
  }
  const row = [boxes.brand, ...boxes.header];
  for (let i = 1; i < row.length; i += 1) assert.ok(row[i].left >= row[i - 1].right, `${label}: header items ${i - 1} and ${i} overlap`);
  const middles = boxes.header.map(({ top, bottom }) => (top + bottom) / 2);
  assert.ok(Math.max(...middles) - Math.min(...middles) < 3, `${label}: the header wraps`);
}

const START_PAGES = ["/", "/agents/", "/convert/", "/convert/step-to-stl/", "/tools/organizer/", "/tools/"];

async function checkMenu(viewport, colorScheme) {
  for (const path of START_PAGES) {
    const label = `${viewport.name} ${colorScheme} ${path}`;
    const { page, close } = await openPage(viewport, { path, colorScheme });
    assert.equal(await list(page).isVisible(), false, `${label}: starts closed`);
    if (viewport.isPhone) assert.ok((await trigger(page).boundingBox()).height >= 44, `${label}: Tools is too small to tap`);

    await press(trigger(page), viewport);
    assert.ok(await list(page).isVisible(), `${label}: opens`);
    assert.deepEqual(await list(page).locator("a").evaluateAll((links) => links.map((link) => link.getAttribute("href"))), MENU.map((item) => item.path));
    for (const { name } of MENU) assert.ok(await list(page).getByText(name, { exact: true }).isVisible(), `${label}: ${name}`);
    await assertMenuFits(page, label);
    if (SCREENSHOT_DIR && ["/", "/convert/", "/tools/organizer/", "/tools/"].includes(path)) {
      const from = path === "/" ? "home" : path.split("/").at(-2);
      await page.screenshot({ path: join(SCREENSHOT_DIR, `menu-${from}-${viewport.name}-${colorScheme}.png`), animations: "disabled" });
    }

    await page.keyboard.press("Escape");
    assert.equal(await list(page).isVisible(), false, `${label}: Escape closes`);
    assert.ok(await trigger(page).evaluate((own) => own === document.activeElement), `${label}: Escape keeps the focus on Tools`);

    await press(trigger(page), viewport);
    const outside = [6, viewport.height - 6];
    await (viewport.isPhone ? page.touchscreen.tap(...outside) : page.mouse.click(...outside));
    assert.equal(await list(page).isVisible(), false, `${label}: a press outside closes`);

    await press(trigger(page), viewport);
    await press(trigger(page), viewport);
    assert.equal(await list(page).isVisible(), false, `${label}: a second press closes`);
    await close();
  }
  passed(`menu on ${viewport.name} ${colorScheme}`);
}

async function checkNavigation(viewport) {
  const { page, close } = await openPage(viewport);
  for (const from of START_PAGES) {
    for (const { path, name, h1 } of MENU) {
      await page.goto(ORIGIN + from);
      await press(trigger(page), viewport);
      await Promise.all([page.waitForEvent("load"), press(list(page).getByText(name, { exact: true }), viewport)]);
      assert.equal(new URL(page.url()).pathname, path, `${viewport.name}: ${from} to ${name}`);
      assert.equal(await page.locator("h1").textContent(), h1);
      assert.equal(await list(page).isVisible(), false, `${viewport.name}: closed after ${from} to ${name}`);
    }
  }
  await close();
  passed(`navigation on ${viewport.name}`);
}

async function checkKeyboard() {
  const { page, close } = await openPage(VIEWPORTS[0]);
  const focused = () => page.evaluate(() => document.activeElement.getAttribute("href") ?? document.activeElement.tagName);
  await trigger(page).focus();
  for (const key of ["Enter", "Space"]) {
    await page.keyboard.press(key);
    assert.ok(await list(page).isVisible(), `${key} opens`);
    await page.keyboard.press(key);
    assert.equal(await list(page).isVisible(), false, `${key} closes`);
  }
  await page.keyboard.press("Enter");
  for (const { path } of MENU) {
    await page.keyboard.press("Tab");
    assert.equal(await focused(), path);
  }
  await page.keyboard.press("Escape");
  assert.equal(await focused(), "SUMMARY");
  await page.keyboard.press("Enter");
  for (let i = 0; i <= MENU.length; i += 1) await page.keyboard.press("Tab");
  assert.equal(await focused(), "#install");
  assert.equal(await list(page).isVisible(), false, "Tab past the last tool closes");
  await trigger(page).focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await Promise.all([page.waitForURL(`${ORIGIN}${MENU[0].path}`), page.keyboard.press("Enter")]);
  await close();
  passed("menu with the keyboard");
}

async function checkPressOnModel() {
  const { page, close } = await openPage(VIEWPORTS[0]);
  const model = page.locator("#demo-view");
  await model.scrollIntoViewIfNeeded();
  await page.waitForFunction(() => document.getElementById("demo-view").contentWindow.fcadViewer);
  await trigger(page).evaluate((own) => own.click());
  assert.equal(await page.evaluate(() => document.querySelector(".tools-menu").open), true);
  const { x, y, width, height } = await model.boundingBox();
  await page.mouse.click(x + width / 2, y + height / 2);
  assert.equal(await page.evaluate(() => document.querySelector(".tools-menu").open), false, "a press on the 3D view closes the menu");
  await close();
  passed("a press on the 3D view closes the menu");
}

async function checkWithoutScripts() {
  const { page, close } = await openPage(VIEWPORTS[1], { path: "/agents/", javaScriptEnabled: false });
  await trigger(page).tap();
  await list(page).getByText("Drawer organizer", { exact: true }).tap();
  await page.waitForURL(`${ORIGIN}/tools/organizer/`);
  await close();
  passed("menu without JavaScript");
}

async function checkEdgeWidths() {
  for (const width of EDGE_WIDTHS) {
    const { page, close } = await openPage({ width, height: 700 });
    for (const path of START_PAGES) {
      await page.goto(ORIGIN + path);
      await trigger(page).click();
      await assertMenuFits(page, `${width}px ${path}`);
    }
    await close();
  }
  passed(`menu at ${EDGE_WIDTHS.join(", ")} px`);
}

async function checkGallery(viewport, colorScheme) {
  const label = `${viewport.name} ${colorScheme} gallery`;
  const { page, close } = await openPage(viewport, { path: "/tools/", colorScheme });
  assert.equal(await page.locator('link[rel="canonical"]').getAttribute("href"), "https://feruscad.com/tools/");
  for (const name of ["description", "og:title", "og:description", "og:url", "og:image"]) {
    const attribute = name.startsWith("og:") ? "property" : "name";
    assert.ok(await page.locator(`meta[${attribute}="${name}"]`).getAttribute("content"), `${label}: ${name}`);
  }
  assert.equal(await page.locator("h1").textContent(), GALLERY.h1);
  assert.deepEqual(await page.locator(".tools-section > h2").allTextContents(), ["Design tools", "Conversion tools"]);
  assert.deepEqual(await page.locator("footer nav a").allTextContents(), ["GitHub", "Tools", "Documentation", "AI agents", "License"]);

  const cards = page.locator(".tool-card");
  assert.deepEqual(await cards.locator("h3").allTextContents(), TOOLS.map(({ name }) => name));
  assert.deepEqual(await cards.locator("a").evaluateAll((links) => links.map((link) => link.getAttribute("href"))), TOOLS.map(({ path }) => path));
  assert.deepEqual(await page.locator(".tool-badge").allTextContents(), ["Experimental"], `${label}: only CAD converter shows Experimental badge`);
  assert.equal(await cards.filter({ has: page.locator('a[href="/convert/"]') }).locator(".tool-badge").isVisible(), true, `${label}: CAD converter Experimental badge visible`);
  const routeLinks = await page.locator(".tool-routes a").evaluateAll((links) => links.map((link) => link.getAttribute("href")));
  assert.deepEqual(routeLinks, CONVERSION_ROUTES, `${label}: all 13 conversion pages discoverable from /tools/`);

  const images = await page.locator("main img").evaluateAll((all) => Promise.all(all.map(async (image) => {
    await image.decode();
    const canvas = Object.assign(document.createElement("canvas"), { width: image.naturalWidth, height: image.naturalHeight });
    const context = canvas.getContext("2d");
    context.drawImage(image, 0, 0);
    const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
    let drawn = 0;
    for (let i = 3; i < data.length; i += 4) if (data[i] > 200) drawn += 1;
    return { alt: image.alt, density: image.naturalWidth / image.clientWidth, drawn: drawn / (canvas.width * canvas.height), corner: data[3] };
  })));
  assert.equal(images.length, TOOLS.length);
  for (const { alt, density, drawn, corner } of images) {
    assert.ok(alt.length > 20, `${label}: alt text`);
    assert.ok(density >= 2, `${label}: "${alt}" has ${density.toFixed(2)} pixels per CSS pixel`);
    assert.ok(drawn > 0.2, `${label}: "${alt}" is nearly empty`);
    assert.equal(corner, 0, `${label}: "${alt}" has its own background`);
  }

  const copy = await page.evaluate(() => [document.title, ...[...document.querySelectorAll("meta[content]")].map((meta) => meta.content), document.body.textContent].join("\n"));
  assert.equal(FORBIDDEN_COPY.exec(copy)?.[0], undefined, `${label}: public copy`);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, `${label}: sideways scroll`);
  const boxes = await cards.evaluateAll((all) => all.map((card) => { const { left, top, height } = card.getBoundingClientRect(); return { left, top, height }; }));
  if (viewport.isPhone) {
    assert.equal(boxes[0].left, boxes[1].left);
    assert.ok(boxes[1].top > boxes[0].top + boxes[0].height);
  } else {
    assert.equal(boxes[0].top, boxes[1].top);
    assert.equal(boxes[0].height, boxes[1].height);
  }
  if (SCREENSHOT_DIR) await page.screenshot({ path: join(SCREENSHOT_DIR, `tools-${viewport.name}-${colorScheme}.png`), fullPage: true, animations: "disabled" });

  for (const { path } of TOOLS) {
    await page.goto(`${ORIGIN}/tools/`);
    const picture = page.locator(".tool-card", { has: page.locator(`a[href="${path}"]`) }).locator("img");
    await picture.scrollIntoViewIfNeeded();
    const { x, y, width, height } = await picture.boundingBox();
    const middle = [x + width / 2, y + height / 2];
    await Promise.all([page.waitForURL(ORIGIN + path), viewport.isPhone ? page.touchscreen.tap(...middle) : page.mouse.click(...middle)]);
  }
  await close();
  passed(label);
}

async function checkHomepageTools(viewport, colorScheme) {
  const label = `${viewport.name} ${colorScheme} homepage tools`;
  const { page, close } = await openPage(viewport, { path: "/", colorScheme });
  const section = page.locator("#tools");
  await section.scrollIntoViewIfNeeded();
  assert.ok(await section.isVisible(), `${label}: section visible`);
  assert.deepEqual(
    await section.locator(".home-tool-card h3 a").evaluateAll((links) => links.map((link) => link.getAttribute("href"))),
    TOOLS.map(({ path }) => path),
  );
  assert.equal(await section.locator(".home-tool-kind").count(), 0, `${label}: no repeated kind labels`);
  assert.deepEqual(await section.locator(".tool-badge").allTextContents(), ["Experimental"], `${label}: only CAD converter shows Experimental badge`);
  assert.equal(await section.locator('.home-tool-card:has(a[href="/convert/"]) .tool-badge').isVisible(), true, `${label}: homepage CAD converter Experimental badge visible`);
  assert.equal(await section.locator('.bar a[href="/tools/"]').isVisible(), true, `${label}: Browse all tools link`);
  assert.deepEqual(await page.locator("footer nav a").allTextContents(), ["GitHub", "Tools", "Documentation", "AI agents", "License"]);
  assert.equal(await page.locator('footer nav a[href="/tools/"]').isVisible(), true, `${label}: footer Tools link`);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, `${label}: sideways scroll`);
  if (SCREENSHOT_DIR && viewport.name !== "small-phone") {
    await section.screenshot({ path: join(SCREENSHOT_DIR, `home-tools-${viewport.name}-${colorScheme}.png`), animations: "disabled" });
  }
  await close();
  passed(label);
}

/* ---- the dock of a design tool on a phone */

const DESIGN_TOOLS = TOOLS.filter(({ path }) => path.startsWith("/tools/"));
const PHONES = VIEWPORTS.filter(({ isPhone }) => isPhone);
const SCROLL_STEP = 16;
const COLLAPSED_BAR = 76;

const nextFrame = (page) => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => setTimeout(done))));

async function openTool(viewport, path) {
  const opened = await openPage(viewport, { path });
  await opened.page.addStyleTag({ content: "html { scroll-behavior: auto !important; overflow-anchor: none; }" });
  await opened.page.evaluate(async () => {
    const SETTLED_FRAMES = 40;
    const deadline = performance.now() + 15000;
    for (let same = 0, last = 0; same < SETTLED_FRAMES;) {
      if (performance.now() > deadline) {
        throw new Error(`tool did not settle: busy=${document.getElementById("results")?.dataset.busy} dock="${document.getElementById("dock-word")?.textContent}"`);
      }
      await new Promise((done) => requestAnimationFrame(done));
      const { scrollHeight } = document.documentElement;
      const isBusy = document.getElementById("results").dataset.busy === "true" || document.getElementById("dock-word").textContent === "";
      same = !isBusy && scrollHeight === last ? same + 1 : 0;
      last = scrollHeight;
    }
  });
  await opened.page.evaluate(() => {
    window.dockState = () => {
      const box = (selector) => document.querySelector(selector).getBoundingClientRect();
      const [dock, bench, results, guide, footer] = ["#dock", ".gen-bench", "#results", ".gen-guide", "footer"].map(box);
      let shown = 0;
      for (let y = Math.ceil(dock.top); y < dock.bottom; y += 1) {
        if (document.elementFromPoint(dock.left + dock.width / 2, y)?.closest("#dock")) shown += 1;
      }
      return {
        scroll: scrollY, height: innerHeight, shown, arrow: document.getElementById("dock-arrow").textContent,
        dock: { top: dock.top, bottom: dock.bottom }, benchEnd: bench.bottom, resultsTop: results.top, resultsEnd: results.bottom,
        tops: { results: results.top + scrollY, guide: guide.top + scrollY, footer: footer.top + scrollY, page: document.documentElement.scrollHeight },
        guideTop: guide.top,
      };
    };
  });
  return opened;
}

/** The dock may only appear or go as fast as the page and the window move, and nothing else on the page may move */
function assertSteady(states, label) {
  for (const [index, now] of states.entries()) {
    const at = `${label} at ${now.scroll}px in a ${now.height}px window`;
    assert.deepEqual(now.tops, states[0].tops, `${at}: the page shifted`);
    if (index > 0) {
      const before = states[index - 1];
      const moved = Math.abs(now.scroll - before.scroll) + Math.abs(now.height - before.height);
      assert.ok(Math.abs(now.shown - before.shown) <= moved + 1, `${at}: the dock went from ${before.shown}px to ${now.shown}px in a ${moved}px step`);
    }
    if (now.shown > 0) {
      assert.ok(now.dock.bottom < now.benchEnd && now.dock.bottom < now.guideTop, `${at}: the dock reached the guide`);
      assert.equal(now.arrow, now.resultsTop > 0 ? "↓" : "↑", `${at}: arrow`);
    }
  }
}

const readAt = (page, positions) => page.evaluate(async (all) => {
  const states = [];
  for (const y of all) {
    scrollTo(0, y);
    await new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
    states.push(window.dockState());
  }
  return states;
}, positions);

async function checkDockScroll(viewport, { path }) {
  const label = `${viewport.name} ${path} dock`;
  const { page, close } = await openTool(viewport, path);
  const hasLateCards = await page.locator(".gen-card.is-late").count() > 0;
  const end = await page.evaluate(() => document.documentElement.scrollHeight - innerHeight);
  const down = [...Array(Math.ceil(end / SCROLL_STEP)).keys()].map((step) => step * SCROLL_STEP).concat(end);
  const states = await readAt(page, [...down, ...down.toReversed()]);
  assertSteady(states, label);

  const above = states.filter(({ resultsTop, height }) => resultsTop > height);
  assert.ok(above.every(({ shown }) => shown === 48), `${label}: shows in full while the results are further down`);
  assert.equal(above.length > 0, !hasLateCards, `${label}: the organizer starts with its results in the window`);
  const past = states.filter(({ resultsEnd }) => resultsEnd < 0);
  assert.equal(past.some(({ shown }) => shown === 48), hasLateCards, `${label}: follows only settings below the results`);
  assert.equal(states[down.length - 1].shown, 0, `${label}: gone at the footer`);

  const { resultsTop, resultsEnd } = states[0];
  for (const edge of [resultsTop - viewport.height, resultsEnd]) {
    const from = Math.max(0, Math.round(edge) - 120);
    const offsets = [...Array(16).keys()].map((step) => from + step * SCROLL_STEP);
    const near = [];
    for (const [index, y] of [...offsets, ...offsets.toReversed()].entries()) {
      const barShare = [0, 0.5, 1, 0.5][index % 4];
      await page.setViewportSize({ width: viewport.width, height: viewport.height + COLLAPSED_BAR * barShare });
      near.push(...await readAt(page, [y]));
    }
    assertSteady(near, `${label} with moving browser bars`);
  }
  await close();
}

async function checkDockUse(viewport, { path }) {
  const label = `${viewport.name} ${path} dock`;
  const { page, close } = await openTool(viewport, path);
  await page.locator("#more > summary").tap();
  const covered = await page.evaluate(async () => {
    const fields = [...document.querySelectorAll(".gen-controls :is(input, select, summary, button)")].filter((field) => !field.disabled && field.checkVisibility());
    const found = [];
    for (const field of [...fields, ...fields.toReversed()]) {
      field.focus();
      await new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
      const own = field.getBoundingClientRect();
      const { dock, shown } = window.dockState();
      if (shown > 0 && own.top < dock.bottom && own.bottom > dock.top) found.push(field.id || field.textContent || field.name);
    }
    document.activeElement.blur();
    return { count: fields.length, found };
  });
  assert.ok(covered.count > 10, `${label}: ${covered.count} fields`);
  assert.deepEqual(covered.found, [], `${label}: covers a focused field`);

  const wall = page.locator("#more input").first();
  await wall.evaluate((own) => own.scrollIntoView({ block: "start" }));
  await nextFrame(page);
  const editing = await page.evaluate(() => window.dockState());
  assert.deepEqual([editing.shown, editing.arrow], [48, "↑"], `${label}: stays with the open sizes below the results`);

  if (await page.locator(".gen-card.is-late").count() === 0) {
    await page.evaluate(() => scrollTo(0, 0));
    await nextFrame(page);
    await page.locator(".gen-controls input[type=radio]:not(:checked)").first().evaluate((own) => own.click());
    const above = await page.evaluate(() => window.dockState());
    assert.deepEqual([above.shown, above.arrow], [48, "↓"], `${label}: shows while the settings change`);
  }
  assert.equal(await page.locator("#dock-word").innerText(), await page.locator("#fit-word").textContent(), `${label}: same words as the results`);
  await page.locator("#code-tab").evaluate((own) => own.click());
  await page.locator("#dock").tap();
  await page.waitForFunction(() => Math.abs(document.getElementById("results").getBoundingClientRect().top - 24) < 1);
  assert.match(await page.locator("#results").getAttribute("data-view"), /^(?:plan|diagram)$/, `${label}: shows the drawing`);
  await nextFrame(page);
  assert.equal(await page.evaluate(() => window.dockState().shown), 0, `${label}: gone over the results`);

  await page.evaluate(() => scrollTo(0, 0));
  await nextFrame(page);
  await page.locator("#code-tab").evaluate((own) => own.click());
  await page.locator("#dock").focus();
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => Math.abs(document.getElementById("results").getBoundingClientRect().top - 24) < 1);
  await nextFrame(page);
  assert.equal(await page.evaluate(() => document.activeElement?.id), "results", `${label}: keyboard activation moves focus to results`);
  assert.equal(await page.evaluate(() => window.dockState().shown), 0, `${label}: keyboard activation does not leave dock over results`);
  await close();
}

async function checkTabletShortMoreDock() {
  const tablet = { name: "tablet-820", width: 820, height: 550, isPhone: true };
  const { page, close } = await openTool(tablet, "/tools/hose-adapter/");
  await page.locator('input[name="mode"][value="rings"]').evaluate((own) => own.click());
  await page.locator("#more > summary").click();
  await page.locator("#more input").first().evaluate((own) => own.scrollIntoView({ block: "start" }));
  await nextFrame(page);
  const editing = await page.evaluate(() => window.dockState());
  assert.deepEqual([editing.shown, editing.arrow], [48, "↑"], "tablet 820 fit-test rings keeps return dock visible");
  assert.ok(editing.dock.bottom < editing.benchEnd && editing.dock.bottom < editing.guideTop, "tablet 820 dock stays above guide");
  await close();
}

try {
  for (const viewport of PHONES) {
    for (const check of [checkDockScroll, checkDockUse]) await Promise.all(DESIGN_TOOLS.map((tool) => check(viewport, tool)));
    passed(`dock of ${DESIGN_TOOLS.length} design tools on ${viewport.name}`);
  }
  await checkTabletShortMoreDock();
  passed("dock on 820px tablet with short open drawer");
  for (const viewport of VIEWPORTS) {
    for (const colorScheme of ["light", "dark"]) {
      await checkMenu(viewport, colorScheme);
      await checkGallery(viewport, colorScheme);
      await checkHomepageTools(viewport, colorScheme);
    }
    await checkNavigation(viewport);
  }
  await checkKeyboard();
  await checkPressOnModel();
  await checkWithoutScripts();
  await checkEdgeWidths();
} finally {
  await browser.close();
  server.close();
}
console.log("Tools menu and gallery verified");
