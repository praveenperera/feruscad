export const protocol = "feruscad.showcase.model.v1";

const DEFAULT_WASM_URL = new URL("./feruscad_model.wasm.gz", import.meta.url).href;

let enginePromise = null;

export async function loadModelWasm(bytes) {
  function unused() {
    throw new Error("Could not start the model builder. Reload the page and try again.");
  }
  const module = bytes instanceof WebAssembly.Module ? bytes : await WebAssembly.compile(bytes);
  // zip transitively links getrandom/wasm-bindgen stubs that are never invoked at runtime
  const bindings = {
    __wbindgen_placeholder__: {
      __wbg___wbindgen_jspi_spawn_poll_30cbea9b93b9cd24: unused,
      __wbg___wbindgen_throw_4c88d8bf264fd984: unused,
      __wbindgen_describe: unused,
      __wbindgen_object_drop_ref: unused,
    },
    __wbindgen_externref_xform__: {
      __wbindgen_externref_statics_end: unused,
      __wbindgen_externref_table_set_null: unused,
      __wbindgen_externref_table_grow: unused,
    },
  };
  for (const entry of WebAssembly.Module.imports(module)) {
    if (
      entry.kind !== "function" ||
      !Object.hasOwn(bindings, entry.module) ||
      !Object.hasOwn(bindings[entry.module], entry.name)
    ) {
      throw new Error(`Unexpected WASM import: ${entry.module}.${entry.name} (${entry.kind})`);
    }
  }
  const instance = await WebAssembly.instantiate(module, bindings);
  const { memory, model_reserve_v1, model_inspect_v1, model_rebuild_v1, model_read_v1 } = instance.exports;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();

  // WASM calls can grow linear memory, so resolve output spans after each call
  function readSpan(index) {
    const span = model_read_v1(index);
    const ptr = Number(span & 0xffffffffn);
    const len = Number(span >> 32n);
    return new Uint8Array(memory.buffer, ptr, len);
  }

  function inspect(source) {
    const srcBytes = encoder.encode(source);
    const ptr = model_reserve_v1(srcBytes.byteLength) >>> 0;
    if (ptr === 0 && srcBytes.byteLength > 0) {
      throw new Error("This model is too large to update in the browser.");
    }
    new Uint8Array(memory.buffer, ptr, srcBytes.byteLength).set(srcBytes);
    model_inspect_v1(srcBytes.byteLength);
    return JSON.parse(decoder.decode(readSpan(0)));
  }

  function rebuild({ name = "design", overrides = {}, include_3mf = true, include_viewer = true, limits } = {}, source = "") {
    const payload = { name, overrides, include_3mf, include_viewer };
    if (limits) payload.limits = limits;
    const reqBytes = encoder.encode(JSON.stringify(payload));
    const srcBytes = encoder.encode(source);
    const total = reqBytes.byteLength + srcBytes.byteLength;
    const ptr = model_reserve_v1(total) >>> 0;
    if (ptr === 0 && total > 0) {
      throw new Error("This model is too large to update in the browser.");
    }
    const view = new Uint8Array(memory.buffer, ptr, total);
    view.set(reqBytes, 0);
    view.set(srcBytes, reqBytes.byteLength);
    model_rebuild_v1(reqBytes.byteLength);

    const reply = JSON.parse(decoder.decode(readSpan(0)));
    const viewerSpan = readSpan(1);
    const viewerHtml = viewerSpan.byteLength ? decoder.decode(viewerSpan) : "";
    const threemfSpan = readSpan(2);
    const threemfBytes = threemfSpan.byteLength ? threemfSpan.slice() : new Uint8Array(0);
    return {
      ok: Boolean(reply.ok),
      viewerHtml,
      threemfBytes,
      patchedSource: reply.patched_source ?? "",
      summary: reply.summary,
    };
  }

  return { inspect, rebuild, memory };
}

async function fetchModelEngine(wasmUrl) {
  const response = await fetch(wasmUrl, { mode: "same-origin", redirect: "error" });
  if (!response.ok) {
    throw new Error("Could not start the model builder. Check your connection and try again.");
  }
  const decompressed = response.body.pipeThrough(new DecompressionStream("gzip"));
  return loadModelWasm(await new Response(decompressed).arrayBuffer());
}

function ensureEngine(wasmUrl) {
  if (!enginePromise) {
    enginePromise = fetchModelEngine(wasmUrl || DEFAULT_WASM_URL).catch((error) => {
      enginePromise = null;
      throw error;
    });
  }
  return enginePromise;
}

if (typeof self !== "undefined" && typeof self.postMessage === "function") {
  self.onmessage = async ({ data }) => {
    const id = data?.id;
    const op = data?.op;
    try {
      if (data?.protocol !== protocol) {
        throw new Error("Reload the page to refresh the model builder.");
      }
      const engine = await ensureEngine(data.wasmUrl);
      if (op === "inspect") {
        const result = engine.inspect(data.source ?? "");
        self.postMessage({ protocol, id, op, result });
        return;
      }
      if (op === "rebuild") {
        const result = engine.rebuild(data.request, data.source ?? "");
        const transfers = result.threemfBytes.byteLength ? [result.threemfBytes.buffer] : [];
        self.postMessage({ protocol, id, op, result }, transfers);
        return;
      }
      throw new Error("Could not update the model. Reload the page and try again.");
    } catch (error) {
      self.postMessage({
        protocol,
        id,
        op,
        error: error instanceof Error ? error.message : String(error),
      });
    }
  };
}
