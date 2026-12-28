import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";

// the same closed analytic solid in each source format, inside the test's temporary directory
export function plateFiles(cli, dir) {
  writeFileSync(join(dir, "plate.fcad"), `fn build() -> Result<Design> {
    let plate = rectangle(width: 20mm, height: 16mm, at: (10mm, 8mm))?.extrude(10mm)?
    design(parts: [part("plate", plate)?])
}`);
  execFileSync(cli, ["export", "plate.fcad", "--step", "plate.step",
    "--ipt", "plate.ipt", "--sldprt", "plate.sldprt"], { cwd: dir });
  const read = ext => readFileSync(join(dir, "plate." + ext));
  return { step: read("step"), ipt: read("ipt"), sldprt: read("sldprt") };
}

// a deep assertion would format the entire binary diff on failure
export function assertMatchesCli(bytes, path) {
  const actual = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const expected = readFileSync(path);
  assert.ok(actual.equals(expected),
    `${basename(path)} differs from CLI output (received ${actual.length} bytes, expected ${expected.length} bytes)`);
}
