import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { basename } from "node:path";

// a deep assertion would format the entire binary diff on failure
export function assertMatchesCli(bytes, path) {
  const actual = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const expected = readFileSync(path);
  assert.ok(actual.equals(expected),
    `${basename(path)} differs from CLI output (received ${actual.length} bytes, expected ${expected.length} bytes)`);
}
