import { load, protocol } from "./wasm-loader.js";

const engines = new Map();
// the open file, with its handle in each module that has read it
let source;
let queue = Promise.resolve();

/** Loads a module at its first use */
async function engine(name) {
  if (!engines.has(name)) {
    const response = await fetch(`./feruscad_${name}.wasm`, { mode: "same-origin", redirect: "error" }).catch(() => null);
    if (!response?.ok) throw new Error("load_failed");
    const { call } = await load(await response.arrayBuffer());
    engines.set(name, { call, facts: call({ op: "init" }) });
  }
  return engines.get(name);
}

async function open(name) {
  const { call, facts } = await engine(name);
  const { file, unit, handles } = source;
  // refuse before reading the file or growing linear memory
  if (file.size > facts.input_bytes) {
    return { tooLarge: file.size > 64 * 1024 * 1024 ? "both" : "browser" };
  }
  const request = { op: "open", name: file.name, unit, experimental: name !== "wasm" };
  const reply = call(request, new Uint8Array(await file.arrayBuffer()));
  if (reply.handle) handles.set(name, reply.handle);
  return reply;
}

async function handle({ protocol: version, module, op, ...request }) {
  if (version !== protocol) throw new Error("Reload the converter to update the worker.");
  switch (op) {
    case "init":
      return (await engine(module)).facts;
    case "open":
      source = { ...request, handles: new Map() };
      return open(module);
    case "close":
      for (const [name, handle] of source.handles) engines.get(name).call({ op, handle });
      source = null;
      return {};
    default: {
      // an output of another module needs the file there too. Its parts have the same ids in each one
      if (!source.handles.has(module)) {
        const reply = await open(module);
        if (!reply.handle) return reply;
      }
      return engines.get(module).call({ op, ...request, handle: source.handles.get(module) });
    }
  }
}

async function answer(data) {
  const { op, module } = data;
  try {
    const reply = await handle(data);
    const transfers = [reply.artifact, reply.preview].filter(Boolean).map(bytes => bytes.buffer);
    const { experimental_formats } = engines.get(module)?.facts ?? {};
    self.postMessage({ protocol, op, experimental_formats, ...reply }, transfers);
  } catch (error) {
    self.postMessage({ protocol, op, error: error.message === "load_failed" ? "load_failed" : "worker_failed" });
  }
}

// a module can still be loading when the next request comes, so each one waits for the one before
self.onmessage = ({ data }) => { queue = queue.then(() => answer(data)); };
