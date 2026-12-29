import { extendedSources, load, protocol, upgradeSources, withLazyFormats } from "./wasm-loader.js";

let engine;
let limits;
let session;
let generation = 0;

async function download(path) {
  const response = await fetch(path, { mode: "same-origin", redirect: "error" });
  if (!response.ok) throw new Error("The converter could not load.");
  const bytes = response.body.pipeThrough(new DecompressionStream("gzip"));
  return load(await new Response(bytes).arrayBuffer());
}

class DownloadError extends Error {}

async function extended() {
  if (engine.extended) return engine;
  self.postMessage({ protocol, op: "loading" });
  try {
    const module = await download("./feruscad_wasm_cadmpeg.wasm.gz");
    return { ...module, extended: true };
  } catch {
    throw new DownloadError();
  }
}

function unrecognizedArchive(bytes, report) {
  if (!report || report.source ||
      !["unsupported_format", "invalid_input", "unspecified_units"].includes(report.code)) return false;
  // a renamed Fusion ZIP reaches the core 3MF reader. Try Inventor only
  // after SOLIDWORKS has had the first chance to recognize a compound file
  return (bytes[0] === 0x50 && bytes[1] === 0x4b) ||
    [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1].every((v, i) => bytes[i] === v);
}

async function handle({ protocol: version, file, ...request }) {
  if (version !== protocol) throw new Error("Reload the converter to update the worker.");
  if (request.op === "init") {
    engine = withLazyFormats(await download("./feruscad_wasm.wasm.gz"));
    limits = engine.call(request);
    return limits;
  }
  if (request.op === "open") {
    session = null;
    // refuse before reading the file or growing linear memory
    if (file.size > limits.input_bytes) {
      return { open_limit: file.size > limits.cli_input_bytes ? "shared_input" : "browser_input" };
    }
    const open = { ...request, name: file.name };
    const bytes = new Uint8Array(await file.arrayBuffer());
    const extension = file.name.includes(".") ? file.name.split(".").pop().toLowerCase() : "";
    if (extendedSources.includes(extension)) engine = await extended();
    let reply = engine.call(open, bytes);
    if (!engine.extended && unrecognizedArchive(bytes, reply.report)) {
      try {
        engine = await extended();
        reply = engine.call(open, bytes);
      } catch (error) {
        if (!(error instanceof DownloadError)) throw error;
      }
    }
    if (reply.handle) {
      // only retain a snapshot when this input format can switch to the IPT writer
      const snapshot = !engine.extended && upgradeSources.includes(reply.inventory.format) ? { open, bytes } : null;
      session = { local: reply.handle, snapshot };
      reply.handle = ++generation;
    }
    return reply;
  }
  // module handles start at one in each instance. The page sees one sequence
  if (!session || request.handle !== generation) throw new Error("Stale converter session.");
  if (session.snapshot && request.target?.format === "ipt") {
    const next = await extended();
    const { open, bytes } = session.snapshot;
    // release the core session before extended decodes a second copy in its own WASM heap
    engine.call({ op: "close", handle: session.local });
    engine = next;
    session = null;
    const reopened = engine.call(open, bytes);
    if (!reopened.handle) return reopened;
    session = { local: reopened.handle, snapshot: null };
  }
  const reply = engine.call({ ...request, handle: session.local });
  if (request.op === "close") {
    session = null;
    reply.closed = generation;
  }
  return reply;
}

self.onmessage = async ({ data }) => {
  try {
    const reply = await handle(data);
    const transfers = [reply.artifact, reply.preview].filter(Boolean).map(bytes => bytes.buffer);
    self.postMessage({ protocol, op: data.op, ...reply }, transfers);
  } catch (error) {
    if (error instanceof DownloadError) {
      self.postMessage({ protocol, op: "unavailable" });
    } else {
      self.postMessage({ protocol, op: data.op, error: "worker_failed" });
    }
  }
};
