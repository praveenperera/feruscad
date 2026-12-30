// Verify the social tags and the preview image of every page. Needs no browser:
//   node site/tests/og.mjs [staged-site-dir]
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";

const ROOT = resolve(fileURLToPath(new URL("../..", import.meta.url)));
const SITE = process.argv[2] ? resolve(process.argv[2]) : join(ROOT, "site");
const EXPECTED_HASHES = JSON.parse(readFileSync(join(ROOT, "scripts/og-hashes.json"), "utf8")).files;
const ORIGIN = "https://feruscad.com";
const WIDTH = 1200;
const HEIGHT = 630;
const MAX_BYTES = 350 * 1024;
const MIN_COLORS = 500;
const FORBIDDEN = /\b(?:web\s*assembly|wasm|web\s*workers?|workers?|cadmpeg|read-?back|allow-fixed|local\s+cli)\b/i;
const CONVERSIONS = ["dxf-to-svg", "freecad-to-step", "fusion-to-step", "fusion-to-stl", "iges-to-step", "inventor-to-step", "parasolid-to-step",
  "solidworks-to-step", "solidworks-to-stl", "step-to-3mf", "step-to-stl", "stl-to-3mf", "svg-to-dxf"];
const IMAGES = new Map([
  ["/", "home"], ["/agents/", "agents"], ["/tools/", "tools"], ["/convert/", "convert"],
  ...["organizer", "drill-guide", "hose-adapter", "project-box"].map((tool) => [`/tools/${tool}/`, `tool-${tool}`]),
  ...CONVERSIONS.map((slug) => [`/convert/${slug}/`, `convert-${slug}`]),
]);

const CRC_TABLE = new Uint32Array(256);
for (let i = 0; i < 256; i++) {
  let c = i;
  for (let bit = 0; bit < 8; bit++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
  CRC_TABLE[i] = c >>> 0;
}

function crc32(buffer) {
  let c = 0xffffffff;
  for (let i = 0; i < buffer.length; i++) c = CRC_TABLE[(c ^ buffer[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function extractHead(html, path) {
  const uncommented = html.replace(/<!--[\s\S]*?-->/g, "");
  const open = uncommented.search(/<head\b[^>]*>/i);
  const close = uncommented.search(/<\/head>/i);
  assert.ok(open >= 0 && close > open, `${path}: missing <head>...</head>`);
  return uncommented.slice(open, close);
}

function socialTags(head, path) {
  const tags = new Map();
  for (const [, attribute, name, content] of head.matchAll(/<meta (property|name)="((?:og|twitter):[^"]+)" content="([^"]*)">/g)) {
    assert.equal(attribute, name.startsWith("og:") ? "property" : "name", `${path}: attribute of ${name}`);
    assert.ok(!tags.has(name), `${path}: ${name} appears twice`);
    tags.set(name, content);
  }
  assert.equal(tags.size, head.match(/(?:og|twitter):[a-z_:]+"/g)?.length, `${path}: a social tag has an unexpected form`);
  return tags;
}

function decodePng(file) {
  const png = readFileSync(file);
  assert.equal(png.subarray(0, 8).toString("hex"), "89504e470d0a1a0a", `${file}: PNG signature`);
  const chunks = [];
  let at = 8;
  while (at < png.length) {
    assert.ok(at + 12 <= png.length, `${file}: truncated chunk header at ${at}`);
    const length = png.readUInt32BE(at);
    assert.ok(at + 12 + length <= png.length, `${file}: truncated chunk body at ${at}`);
    const typeAndData = png.subarray(at + 4, at + 8 + length);
    const expectedCrc = png.readUInt32BE(at + 8 + length);
    assert.equal(crc32(typeAndData), expectedCrc, `${file}: CRC mismatch on chunk ${typeAndData.subarray(0, 4).toString("latin1")}`);
    chunks.push({ type: png.toString("latin1", at + 4, at + 8), data: png.subarray(at + 8, at + 8 + length) });
    at += length + 12;
  }
  assert.equal(at, png.length, `${file}: trailing bytes after last chunk`);
  assert.ok(chunks.length >= 2, `${file}: too few PNG chunks`);
  assert.equal(chunks[0].type, "IHDR", `${file}: first chunk`);
  assert.equal(chunks.at(-1).type, "IEND", `${file}: last chunk`);
  assert.equal(chunks.filter(({ type }) => type === "IEND").length, 1, `${file}: expected exactly one IEND chunk`);
  assert.equal(chunks.at(-1).data.length, 0, `${file}: non-empty IEND chunk`);
  const [width, height] = [chunks[0].data.readUInt32BE(0), chunks[0].data.readUInt32BE(4)];
  const [depth, colorType, , , interlace] = chunks[0].data.subarray(8);
  const channels = { 2: 3, 6: 4 }[colorType];
  assert.ok(depth === 8 && channels && interlace === 0, `${file}: expected plain 8-bit RGB or RGBA`);
  const packed = inflateSync(Buffer.concat(chunks.filter(({ type }) => type === "IDAT").map(({ data }) => data)));
  const stride = width * channels;
  assert.equal(packed.length, (stride + 1) * height, `${file}: pixel data length`);
  const pixels = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = packed[y * (stride + 1)];
    for (let x = 0; x < stride; x++) {
      const left = x < channels ? 0 : pixels[y * stride + x - channels];
      const up = y === 0 ? 0 : pixels[(y - 1) * stride + x];
      const corner = x < channels || y === 0 ? 0 : pixels[(y - 1) * stride + x - channels];
      const [toLeft, toUp, toCorner] = [Math.abs(up - corner), Math.abs(left - corner), Math.abs(left + up - 2 * corner)];
      const paeth = toLeft <= toUp && toLeft <= toCorner ? left : toUp <= toCorner ? up : corner;
      const predicted = [0, left, up, (left + up) >> 1, paeth][filter];
      pixels[y * stride + x] = packed[y * (stride + 1) + 1 + x] + predicted;
    }
  }
  const sha256 = createHash("sha256").update(png).digest("hex");
  return { bytes: png.length, width, height, channels, pixels, sha256 };
}

const files = readdirSync(SITE, { recursive: true }).filter((file) => file.endsWith("index.html"));
const pages = new Map(files.map((file) => [`/${dirname(file)}/`.replace("/./", "/"), readFileSync(join(SITE, file), "utf8")]));
assert.deepEqual([...pages.keys()].sort(), [...IMAGES.keys()].sort(), "every page needs its own preview image");
assert.deepEqual(readdirSync(join(SITE, "og")).sort(), [...IMAGES.values()].map((name) => `${name}.png`).sort(), "every image belongs to a page");

const seen = { title: new Set(), description: new Set(), alt: new Set(), pixels: new Set() };
const addUnique = (kind, value, path) => {
  assert.ok(!seen[kind].has(value), `${path}: another page has the same ${kind}`);
  seen[kind].add(value);
};

for (const [path, html] of pages) {
  const head = extractHead(html, path);
  const tags = socialTags(head, path);
  const imageName = `${IMAGES.get(path)}.png`;
  const image = `${ORIGIN}/og/${imageName}`;
  const [title, description, alt] = ["og:title", "og:description", "og:image:alt"].map((name) => tags.get(name)?.trim());
  assert.ok(title && description && alt, `${path}: title, description and alt text`);
  assert.deepEqual(Object.fromEntries(tags), {
    "og:type": "website", "og:site_name": "FerusCAD", "og:url": ORIGIN + path, "og:title": title, "og:description": description,
    "og:image": image, "og:image:width": String(WIDTH), "og:image:height": String(HEIGHT), "og:image:alt": alt,
    "twitter:card": "summary_large_image", "twitter:title": title, "twitter:description": description, "twitter:image": image, "twitter:image:alt": alt,
  }, `${path}: social tags`);
  assert.deepEqual([...head.matchAll(/<link rel="canonical" href="([^"]+)">/g)].map((match) => match[1]), [ORIGIN + path], `${path}: canonical link`);
  assert.doesNotMatch([...tags.values()].join("\n"), FORBIDDEN, `${path}: internal words in the social tags`);
  addUnique("title", title, path);
  addUnique("description", description, path);
  addUnique("alt", alt, path);

  const { bytes, width, height, channels, pixels, sha256 } = decodePng(join(SITE, new URL(tags.get("og:image")).pathname));
  assert.equal(sha256, EXPECTED_HASHES[imageName], `${path}: ${imageName} hash matches scripts/og-hashes.json`);
  assert.deepEqual([width, height], [WIDTH, HEIGHT], `${path}: image size`);
  assert.ok(bytes < MAX_BYTES, `${path}: the image has ${bytes} bytes`);
  const colors = new Set();
  for (let at = 0; at < pixels.length; at += channels) colors.add(pixels.readUIntBE(at, 3));
  assert.ok(colors.size > MIN_COLORS, `${path}: the image has only ${colors.size} colors`);
  addUnique("pixels", pixels.toString("latin1"), path);
  console.log(`ok ${path} ${IMAGES.get(path)}.png ${(bytes / 1024).toFixed(0)} KB, ${colors.size} colors`);
}
console.log(`ok social tags and images of ${pages.size} pages`);
