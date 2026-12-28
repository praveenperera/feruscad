export const protocol = "feruscad.convert.worker.v2";

export async function load(bytes) {
  // cfb reads the clock when it creates a storage. The IPT writer resets the
  // timestamps before publication. No conversion should use the other hooks
  function unused() { throw new Error("Unexpected JavaScript binding in the converter."); }
  const module = bytes instanceof WebAssembly.Module ? bytes : await WebAssembly.compile(bytes);
  const bindings = {
    __wbindgen_placeholder__: {
      __wbg_now_463ac581d2fc7ea3: Date.now,
      __wbg_getRandomValues_2dd18d196cda08aa: unused,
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
    if (entry.kind !== "function" || !Object.hasOwn(bindings, entry.module) ||
        !Object.hasOwn(bindings[entry.module], entry.name)) {
      throw new Error(`Unexpected WASM import: ${entry.module}.${entry.name} (${entry.kind})`);
    }
  }
  const instance = await WebAssembly.instantiate(module, bindings);
  const { memory, reserve_v1, dispatch_v1, read_v1 } = instance.exports;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();

  // dispatch can grow memory, invalidating every earlier view
  function read(index) {
    const span = read_v1(index);
    return new Uint8Array(memory.buffer, Number(span & 0xffffffffn), Number(span >> 32n));
  }

  function call(request, input = new Uint8Array()) {
    const json = encoder.encode(JSON.stringify(request));
    const size = json.length + input.byteLength;
    const address = reserve_v1(size) >>> 0;
    const buffer = new Uint8Array(memory.buffer, address, size);
    buffer.set(json);
    buffer.set(input, json.length);
    dispatch_v1(json.length);
    const reply = JSON.parse(decoder.decode(read(0)));
    if (reply.error) throw new Error(reply.error);
    if (reply.report?.status === "written") {
      reply.artifact = read(1).slice();
      if (read(2).length) reply.preview = read(2).slice();
    }
    return reply;
  }
  return { call, memory };
}

// use POSIX shell quoting even for names that start with an option
function path(name) {
  if (name.startsWith("-")) name = "./" + name;
  return /^[A-Za-z0-9._/-]+$/.test(name) ? name : "'" + name.replaceAll("'", "'\\''") + "'";
}

export function destination(name, { target, selection, allow_repairs }, unit) {
  const stem = name.replace(/\.[^.]*$/, "");
  const extension = { xt: "x_t", xb: "x_b" }[target.format] ?? target.format;
  const proposed = stem + "." + extension;
  const output = proposed.toLowerCase() === name.toLowerCase()
    ? stem + "-converted." + extension : proposed;
  const args = ["feruscad", "convert", path(name), "--to", target.format, "-o", path(output)];
  if (unit) args.push("--unit", unit);
  if (target.look) args.push("--svg-look", target.look);
  if (allow_repairs) args.push("--allow-repairs");
  if (selection?.kind === "subset") {
    if (!selection.ids.length) return { output, command: null };
    args.push("--select", ...selection.ids);
  }
  return { output, command: args.join(" ") };
}

// the page can offer IPT before the writer has downloaded. Keep empty
// inventories empty and include all available targets in downloaded reports
export const extendedSources = ["f3d", "f3z", "ipt", "iam"];
export const upgradeSources = ["step", "sldprt", "sldasm"];

export function withLazyFormats(core) {
  function call(request, bytes) {
    const reply = core.call(request, bytes);
    if (reply.formats) {
      const step = reply.formats.find(pair => pair.source === "step");
      const targets = [...step.targets, "ipt"];
      for (const pair of reply.formats) {
        if (upgradeSources.includes(pair.source)) pair.targets = targets;
      }
      reply.formats.push(...extendedSources.map(source => ({ source, targets })));
    }
    const source = reply.inventory ?? reply.report?.source;
    if (source?.targets.length && upgradeSources.includes(source.format)) {
      source.targets.push("ipt");
    }
    return reply;
  }
  return { call, memory: core.memory };
}
