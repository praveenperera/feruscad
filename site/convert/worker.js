import { load, protocol } from "./wasm-loader.js";

let engine;
let limits;

async function handle({ protocol: version, file, ...request }) {
  if (version !== protocol) throw new Error("Reload the converter to update the worker.");
  if (request.op === "init") {
    const response = await fetch("./feruscad_wasm.wasm.gz", { mode: "same-origin", redirect: "error" });
    if (!response.ok) throw new Error("The converter could not load. Reload the page to try again.");
    const bytes = response.body.pipeThrough(new DecompressionStream("gzip"));
    engine = await load(await new Response(bytes).arrayBuffer());
    limits = engine.call(request);
    return limits;
  }
  if (request.op === "open") {
    // refuse before reading the file or growing linear memory
    if (file.size > limits.input_bytes) {
      return { tooLarge: file.size > 64 * 1024 * 1024 ? "both" : "browser" };
    }
    return engine.call({ ...request, name: file.name }, new Uint8Array(await file.arrayBuffer()));
  }
  return engine.call(request);
}

self.onmessage = async ({ data }) => {
  try {
    const reply = await handle(data);
    const transfers = [reply.artifact, reply.preview].filter(Boolean).map(bytes => bytes.buffer);
    self.postMessage({ protocol, op: data.op, ...reply }, transfers);
  } catch {
    self.postMessage({ protocol, op: data.op, error: "worker_failed" });
  }
};
