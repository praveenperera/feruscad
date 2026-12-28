export const protocol = "feruscad.convert.worker.v1";

export async function load(bytes) {
  // zip links encryption support even for unencrypted archives. Only accept
  // the known unused bindings and fail if a conversion ever calls one
  function unused() { throw new Error("Unexpected JavaScript binding in the converter."); }
  const module = await WebAssembly.compile(bytes);
  const bindings = { __wbindgen_describe: unused, __wbindgen_object_drop_ref: unused };
  for (const entry of WebAssembly.Module.imports(module)) {
    if (entry.module === "__wbindgen_placeholder__" && /^__wbg_getRandomValues_[a-f0-9]+$/.test(entry.name)) {
      bindings[entry.name] = unused;
    }
  }
  const instance = await WebAssembly.instantiate(module, {
    __wbindgen_placeholder__: bindings,
    __wbindgen_externref_xform__: {
      __wbindgen_externref_statics_end: unused,
      __wbindgen_externref_table_set_null: unused,
      __wbindgen_externref_table_grow: unused,
    },
  });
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
