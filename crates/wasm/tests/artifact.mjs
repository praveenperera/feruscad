import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { deflateSync } from "node:zlib";

// the same closed analytic solid in each source format, inside the test's temporary directory
export function plateFiles(cli, dir) {
  writeFileSync(join(dir, "plate.fcad"), `fn build() -> Result<Design> {
    let plate = rectangle(width: 20mm, height: 16mm, at: (10mm, 8mm))?.extrude(10mm)?
    design(parts: [part("plate", plate)?])
}`);
  execFileSync(cli, ["export", "plate.fcad", "--step", "plate.step",
    "--ipt", "plate.ipt", "--sldprt", "plate.sldprt", "--f3d", "plate.f3d"], { cwd: dir });
  writeFileSync(join(dir, "Manifest.json"), JSON.stringify({ root: "plate.f3d" }));
  writeFileSync(join(dir, "DesignDescription.json"), JSON.stringify({ designDescription: { designGraphs: [] } }));
  execFileSync("zip", ["-Xq", "plate.f3z", "Manifest.json", "DesignDescription.json", "plate.f3d"], { cwd: dir });
  const read = ext => readFileSync(join(dir, "plate." + ext));
  return { step: read("step"), ipt: read("ipt"), sldprt: read("sldprt"), f3d: read("f3d"), f3z: read("f3z") };
}

// optional CC0-1.0 controls from cadmpeg/cadmpeg at 2b8884d9, corpus/f3d
export function fusionFiles(plate) {
  const files = [["plate.f3d", plate.f3d], ["plate.f3z", plate.f3z]];
  if (process.env.FUSION_CORPUS_DIR) {
    for (const [name, digest] of [
      ["box_edited.f3d", "6e8117c234a5009372f881b3f60f312b92f1779c783356e65ac7a03d298a9849"],
      ["F30a.f3z", "5541a49597778e27c291b28095dd4a4bdfead62310dac0beff9ff7afe035d662"],
    ]) {
      const bytes = readFileSync(join(process.env.FUSION_CORPUS_DIR, name));
      assert.equal(createHash("sha256").update(bytes).digest("hex"), digest, name);
      files.push([name, bytes]);
    }
  }
  return files;
}

// minimal V3 compound file builder for synthetic assembly fixtures (all streams < 4 KiB)
function buildCfb(nodes) {
  const NOSTREAM = 0xFFFFFFFF;
  const ENDOFCHAIN = 0xFFFFFFFE;
  const FATSECT = 0xFFFFFFFD;
  const cfbCmp = (a, b) => a.length - b.length || (a.toUpperCase() < b.toUpperCase() ? -1 : a.toUpperCase() > b.toUpperCase() ? 1 : 0);
  const entries = [{ name: "Root Entry", type: 5, children: [] }];
  function add(parent, list) {
    const sorted = [...list].sort((a, b) => cfbCmp(a.name, b.name));
    const ids = sorted.map(item => {
      const id = entries.length;
      const entry = { name: item.name, type: item.data ? 2 : 1, data: item.data, children: [], left: NOSTREAM, right: NOSTREAM, child: NOSTREAM };
      entries.push(entry);
      if (item.children) add(entry, item.children);
      return id;
    });
    for (let i = 0; i < ids.length - 1; i++) entries[ids[i]].right = ids[i + 1];
    parent.child = ids.length ? ids[0] : NOSTREAM;
  }
  add(entries[0], nodes);

  const miniChunks = [];
  const miniFat = new Uint32Array(128).fill(NOSTREAM);
  let miniPos = 0;
  for (const e of entries) {
    if (e.type !== 2) continue;
    assert.ok(e.data.length < 4096);
    e.size = e.data.length;
    if (!e.data.length) { e.start = ENDOFCHAIN; continue; }
    e.start = miniPos;
    const count = Math.ceil(e.data.length / 64);
    for (let i = 0; i < count; i++) {
      miniFat[miniPos + i] = i + 1 < count ? miniPos + i + 1 : ENDOFCHAIN;
    }
    miniPos += count;
    const padded = Buffer.alloc(count * 64);
    e.data.copy(padded);
    miniChunks.push(padded);
  }
  const miniStream = Buffer.concat(miniChunks);
  const dirSectors = Math.ceil(entries.length / 4);
  const miniFatSector = 1 + dirSectors;
  const miniStreamStart = miniFatSector + 1;
  const miniStreamSectors = Math.max(1, Math.ceil(miniStream.length / 512));
  entries[0].start = miniStream.length ? miniStreamStart : ENDOFCHAIN;
  entries[0].size = miniStream.length;

  const header = Buffer.alloc(512);
  Buffer.from([0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]).copy(header, 0);
  header.writeUInt16LE(0x003E, 24);
  header.writeUInt16LE(0x0003, 26);
  header.writeUInt16LE(0xFFFE, 28);
  header.writeUInt16LE(9, 30);
  header.writeUInt16LE(6, 32);
  header.writeUInt32LE(1, 44);
  header.writeUInt32LE(1, 48);
  header.writeUInt32LE(4096, 56);
  header.writeUInt32LE(miniFatSector, 60);
  header.writeUInt32LE(1, 64);
  header.writeUInt32LE(ENDOFCHAIN, 68);
  header.writeUInt32LE(0, 72);
  header.writeUInt32LE(0, 76);
  for (let i = 1; i < 109; i++) header.writeUInt32LE(NOSTREAM, 76 + i * 4);

  const fat = new Uint32Array(128).fill(NOSTREAM);
  fat[0] = FATSECT;
  for (let i = 0; i < dirSectors; i++) fat[1 + i] = i + 1 < dirSectors ? 2 + i : ENDOFCHAIN;
  fat[miniFatSector] = ENDOFCHAIN;
  for (let i = 0; i < miniStreamSectors; i++) {
    fat[miniStreamStart + i] = i + 1 < miniStreamSectors ? miniStreamStart + i + 1 : ENDOFCHAIN;
  }

  const dirBuf = Buffer.alloc(dirSectors * 512);
  entries.forEach((e, idx) => {
    const off = idx * 128;
    const utf16 = Buffer.from(e.name + "\0", "utf16le");
    utf16.copy(dirBuf, off);
    dirBuf.writeUInt16LE(utf16.length, off + 64);
    dirBuf[off + 66] = e.type;
    dirBuf[off + 67] = 1;
    dirBuf.writeUInt32LE(e.left ?? NOSTREAM, off + 68);
    dirBuf.writeUInt32LE(e.right ?? NOSTREAM, off + 72);
    dirBuf.writeUInt32LE(e.child ?? NOSTREAM, off + 76);
    dirBuf.writeUInt32LE(e.start ?? 0, off + 116);
    dirBuf.writeUInt32LE(e.size ?? 0, off + 120);
  });

  const miniStreamBuf = Buffer.alloc(miniStreamSectors * 512);
  miniStream.copy(miniStreamBuf);
  return Buffer.concat([header, Buffer.from(fat.buffer), dirBuf, Buffer.from(miniFat.buffer), miniStreamBuf]);
}

function buildSldasm(partName, extraAttr = "") {
  const xml = `<swSolidWorks><swHeader><swFile id="root" swDocType="ASSEMBLY" swPath="root.sldasm"/>` +
    `<swFile id="f1" swDocType="PART" swPath="${partName}"/></swHeader>` +
    `<swModelList><swModel id="base" swFileRef="root"><swReference id="1" swModelRef="m1" swTransform="1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1"${extraAttr}/></swModel>` +
    `<swModel id="m1" swFileRef="f1" swConfigurationName="Default"/></swModelList>` +
    `<swConfigurationList><swConfiguration swName="Default" swModelRef="base" swMostRecentConfiguration="YES"/></swConfigurationList></swSolidWorks>`;
  return buildCfb([{ name: "swXmlContents", children: [{ name: "COMPINSTANCETREE", data: Buffer.from(xml) }] }]);
}

function buildIam(partName, placements = 1) {
  const chunks = [];
  const put = buf => chunks.push(Buffer.from(buf));
  const u32 = n => { const b = Buffer.alloc(4); b.writeUInt32LE(n >>> 0); put(b); };
  const text = s => { u32(s.length); put(Buffer.from(s, "utf16le")); };
  const packed = data => { put([1]); put(deflateSync(data)); };
  const take = () => { const out = Buffer.concat(chunks); chunks.length = 0; return out; };

  // UFRxDoc schema 12 with one occurrence of partName
  put([12, 0, 24, 0]);
  put(Buffer.alloc(232));
  u32(1);
  put(Buffer.alloc(8));
  text(partName);
  put(Buffer.alloc(54));
  u32(1); u32(1); u32(1); u32(1);
  put(Buffer.alloc(6));
  u32(placements);
  for (const v of [0, 1, 1, 1, 1]) u32(v);
  text("pin");
  put(Buffer.alloc(76));
  text(partName.slice(0, partName.lastIndexOf(".")));
  put(Buffer.alloc(27));
  const links = take();

  // AmGraphicsSegment identity matrix record
  put(Buffer.alloc(14));
  put([1]);
  // identity 3x4: ones at 0,5,10 (0x8000 | 1 | 32 | 1024 = 0x8421), zeros elsewhere (0x7000 | 0x0BDE = 0x7BDE)
  put([0x21, 0x84, 0xDE, 0x7B, 0, 7]);
  u32(1); text("GRx"); put([1, 0]); u32(1); u32(0); u32(1);
  const asm = take();

  const rseChildren = [];
  const regChunks = [];
  const regPut = b => regChunks.push(Buffer.from(b));
  const regU32 = n => { const b = Buffer.alloc(4); b.writeUInt32LE(n >>> 0); regPut(b); };
  const regText = s => { regU32(s.length); regPut(Buffer.from(s, "utf16le")); };
  regU32(2);
  for (const [token, name, kind, payload] of [
    [0, "AmGraphicsSegment", "AmGRxSegmentType", asm],
    [1, "AmDcSegment", "AmDcSegmentType", Buffer.alloc(16)],
  ]) {
    const id = Buffer.alloc(16, token + 1);
    const ver = Buffer.from([0, 0, 25, 0, 0, 0, 0, 0]);
    regText(name); regPut(id); regPut(Buffer.alloc(48)); regText(kind); regPut(Buffer.alloc(8)); regPut(ver); regU32(0);

    put(Buffer.alloc(14));
    for (const n of [1, (payload.length | 0x80000000) >>> 0, 8, 0, 4, 0, 4, 1]) u32(n);
    put(Buffer.alloc(28));
    const table = take();
    u32(25); put(Buffer.from("RSe Meta Stream Version 8")); put(Buffer.alloc(10)); put(ver);
    text(name); put(id); put(Buffer.alloc(20)); packed(table);
    const meta = take();

    u32(256); put(payload); u32(payload.length); put([0, 255, 255, 255, 255]);
    const rec = take();
    put(Buffer.alloc(17)); packed(rec);
    const bulk = take();
    rseChildren.push({ name: `M${token}`, data: meta }, { name: `B${token}`, data: bulk });
  }
  regPut(Buffer.alloc(12));
  rseChildren.push({ name: "RSeSegInfo", data: Buffer.concat(regChunks) });
  return buildCfb([
    { name: "UFRxDoc", data: links },
    { name: "RSeStorage", children: rseChildren },
  ]);
}

export function assemblyFiles() {
  return {
    iam: buildIam("pin.ipt"),
    overLimit: buildIam("pin.ipt", 16385),
    sldasm: buildSldasm("pin.sldprt"),
    virtualSldasm: buildSldasm("pin.sldprt", ' swIsVirtualComponent="YES"'),
  };
}

// valid indexed GLB 2.0 grid with cols * rows * 2 distinct triangles (501,000 by default, ~9 MiB)
export function denseGlb(cols = 501, rows = 500) {
  const vx = cols + 1;
  const vy = rows + 1;
  const vCount = vx * vy;
  const pos = new Float32Array(vCount * 3);
  for (let y = 0; y < vy; y++) {
    for (let x = 0; x < vx; x++) {
      const o = (y * vx + x) * 3;
      pos[o] = x;
      pos[o + 1] = y;
      pos[o + 2] = 0;
    }
  }
  const tCount = cols * rows * 2;
  const idx = new Uint32Array(tCount * 3);
  let k = 0;
  for (let y = 0; y < rows; y++) {
    for (let x = 0; x < cols; x++) {
      const a = y * vx + x;
      const b = a + 1;
      const c = a + vx;
      const d = c + 1;
      idx[k++] = a;
      idx[k++] = b;
      idx[k++] = c;
      idx[k++] = b;
      idx[k++] = d;
      idx[k++] = c;
    }
  }
  const posBuf = Buffer.from(pos.buffer);
  const idxBuf = Buffer.from(idx.buffer);
  const bin = Buffer.concat([posBuf, idxBuf]);
  const doc = JSON.stringify({
    asset: { version: "2.0" },
    scene: 0,
    scenes: [{ nodes: [0] }],
    nodes: [{ mesh: 0, name: "dense" }],
    meshes: [{ primitives: [{ attributes: { POSITION: 0 }, indices: 1 }] }],
    buffers: [{ byteLength: bin.length }],
    bufferViews: [
      { buffer: 0, byteOffset: 0, byteLength: posBuf.length },
      { buffer: 0, byteOffset: posBuf.length, byteLength: idxBuf.length },
    ],
    accessors: [
      { bufferView: 0, componentType: 5126, count: vCount, type: "VEC3", min: [0, 0, 0], max: [cols, rows, 0] },
      { bufferView: 1, componentType: 5125, count: tCount * 3, type: "SCALAR" },
    ],
  });
  const jsonRaw = Buffer.from(doc, "utf8");
  const jsonPad = (4 - (jsonRaw.length % 4)) % 4;
  const json = Buffer.concat([jsonRaw, Buffer.alloc(jsonPad, 0x20)]);
  const total = 12 + 8 + json.length + 8 + bin.length;
  const out = Buffer.alloc(total);
  out.writeUInt32LE(0x46546C67, 0);
  out.writeUInt32LE(2, 4);
  out.writeUInt32LE(total, 8);
  out.writeUInt32LE(json.length, 12);
  out.writeUInt32LE(0x4E4F534A, 16);
  json.copy(out, 20);
  const binOff = 20 + json.length;
  out.writeUInt32LE(bin.length, binOff);
  out.writeUInt32LE(0x004E4942, binOff + 4);
  bin.copy(out, binOff + 8);
  return out;
}

// a deep assertion would format the entire binary diff on failure
export function assertMatchesCli(bytes, path) {
  const actual = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const expected = readFileSync(path);
  assert.ok(actual.equals(expected),
    `${basename(path)} differs from CLI output (received ${actual.length} bytes, expected ${expected.length} bytes)`);
}
