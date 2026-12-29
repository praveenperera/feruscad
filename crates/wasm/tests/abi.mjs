import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

test("an invalid JSON length leaves the converter ready for the next request", async () => {
  const bytes = readFileSync(process.argv[2] ?? "site/convert/feruscad_wasm.wasm");
  const module = await WebAssembly.compile(bytes);
  const imports = Object.create(null);
  // neither a protocol error nor init should need a host call
  for (const entry of WebAssembly.Module.imports(module)) {
    assert.equal(entry.kind, "function");
    const namespace = imports[entry.module] ??= Object.create(null);
    namespace[entry.name] = () => assert.fail(`Unexpected host call to ${entry.name}`);
  }
  const instance = await WebAssembly.instantiate(module, imports);
  const { memory, reserve_v1, dispatch_v1, read_v1 } = instance.exports;
  const init = new TextEncoder().encode('{"op":"init"}');
  function request(length) {
    const address = reserve_v1(init.length) >>> 0;
    new Uint8Array(memory.buffer, address, init.length).set(init);
    dispatch_v1(length);
    const span = read_v1(0);
    const reply = new Uint8Array(memory.buffer, Number(span & 0xffffffffn), Number(span >> 32n));
    return JSON.parse(new TextDecoder().decode(reply));
  }
  assert.deepEqual(request(init.length + 1), { error: "JSON length exceeds the reserved request buffer" });
  assert.ok(request(init.length).formats.some(pair => pair.source === "step"));
});
