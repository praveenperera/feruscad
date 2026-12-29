const PROTOCOL = "feruscad.showcase.model.v1";

export class SupersededError extends Error {
  constructor() {
    super("Model rebuild superseded by a newer slider update.");
    this.name = "SupersededError";
    this.superseded = true;
  }
}

/**
 * Creates a lazy-loaded browser modeler client backed by a Web Worker.
 * Performs zero network fetches and spawns no worker until `inspect` or `rebuild` is called.
 * Concurrent `rebuild` calls use a latest-wins queue so fast slider drags stay responsive.
 *
 * With `onPreview`, a rebuild runs as "preview", which shows the evaluated model, and then as
 * "finish", which checks that same build. A newer rebuild or `cancelPending` rejects it at once.
 * Checks that nobody waits for get `checkGraceMs` to end before the worker is replaced.
 */
export function createModelClient(options = {}) {
  const {
    workerUrl = new URL("./model-worker.js", import.meta.url),
    wasmUrl = new URL("./feruscad_model.wasm.gz", import.meta.url).href,
    timeoutMs = 20_000,
    checkGraceMs = 100,
    createWorker = (url) => new Worker(url, { type: "module" }),
  } = options;

  let worker = null;
  let compiledModule = null;
  let nextId = 1;
  let active = null;
  let queuedRebuild = null;
  const pendingInspects = [];

  function clearTimer(entry) {
    clearTimeout(entry.timer);
    clearTimeout(entry.graceTimer);
  }

  function stopWorker() {
    worker?.terminate();
    worker = null;
  }

  // frees the queue from work that nobody waits for
  function abandonActive() {
    clearTimer(active);
    stopWorker();
    active = null;
    pump();
  }

  function supersedeActive() {
    if (!active || active.op === "inspect" || active.superseded) return;
    const stale = active;
    stale.superseded = true;
    if (stale.op === "finish") stale.graceTimer = setTimeout(abandonActive, checkGraceMs);
    stale.reject(new SupersededError());
  }

  function resetWorker(reason) {
    stopWorker();
    if (active) {
      clearTimer(active);
      const stale = active;
      active = null;
      stale.reject(reason);
    }
    if (queuedRebuild) {
      const stale = queuedRebuild;
      queuedRebuild = null;
      stale.reject(reason);
    }
    while (pendingInspects.length > 0) {
      pendingInspects.shift().reject(reason);
    }
  }

  function ensureWorker() {
    if (worker) return worker;
    const instance = createWorker(workerUrl);
    instance.onmessage = ({ data }) => {
      if (data?.op === "module") {
        compiledModule = data.module;
        return;
      }
      if (!active || data?.id !== active.id || data.op !== active.op) return;
      const done = active;
      const build = done.op === "preview" && data.result?.ok ? data.result.build : null;
      if (build != null && !done.superseded) {
        done.op = "finish";
        instance.postMessage({ protocol: PROTOCOL, id: done.id, op: "finish", build });
        done.onPreview(data.result);
        return;
      }

      clearTimer(done);
      active = null;
      if (build != null) {
        instance.postMessage({ protocol: PROTOCOL, id: done.id, op: "discard", build });
      }
      if (data.error) {
        done.reject(new Error(data.error));
      } else {
        done.resolve(data.result);
      }
      pump();
    };
    instance.onerror = (event) => {
      const message = event?.message || "Could not update the model. Try again or click Reset.";
      resetWorker(new Error(message));
    };
    worker = instance;
    return worker;
  }

  function pump() {
    if (active) return;
    const next = pendingInspects.length > 0 ? pendingInspects.shift() : queuedRebuild;
    if (!next) return;
    if (next === queuedRebuild) queuedRebuild = null;

    active = next;
    let target = null;
    try {
      target = ensureWorker();
      if (timeoutMs > 0) {
        next.timer = setTimeout(() => {
          if (next.superseded) abandonActive();
          else resetWorker(new Error("This model took too long to update. Try different values or click Reset."));
        }, timeoutMs);
      }
      target.postMessage({
        protocol: PROTOCOL,
        id: next.id,
        op: next.op,
        wasmUrl,
        module: compiledModule,
        request: next.request,
        source: next.source,
      });
    } catch (err) {
      clearTimer(next);
      if (active === next) active = null;
      if (worker && worker === target) stopWorker();
      next.reject(err instanceof Error ? err : new Error(String(err)));
      pump();
    }
  }

  function inspect(source) {
    return new Promise((resolve, reject) => {
      pendingInspects.push({
        id: nextId++,
        op: "inspect",
        source,
        request: undefined,
        resolve,
        reject,
        timer: null,
      });
      pump();
    });
  }

  function rebuild({
    name = "design",
    source = "",
    overrides = {},
    include3mf = true,
    includeStep = false,
    includeViewer = true,
    bedMm = null,
    limits,
    onPreview = null,
  } = {}) {
    return new Promise((resolve, reject) => {
      if (queuedRebuild) {
        queuedRebuild.reject(new SupersededError());
      }
      supersedeActive();
      queuedRebuild = {
        id: nextId++,
        op: onPreview ? "preview" : "rebuild",
        onPreview,
        source,
        request: {
          name,
          overrides,
          include_3mf: include3mf,
          include_step: includeStep,
          include_viewer: includeViewer,
          bed_mm: bedMm ?? undefined,
          limits,
        },
        resolve,
        reject,
        timer: null,
      };
      pump();
    });
  }

  function cancelPending() {
    if (queuedRebuild) {
      queuedRebuild.reject(new SupersededError());
      queuedRebuild = null;
    }
    supersedeActive();
  }

  function dispose() {
    resetWorker(new SupersededError());
  }

  function isLoaded() {
    return worker !== null;
  }

  return { inspect, rebuild, cancelPending, dispose, isLoaded };
}

if (typeof globalThis !== "undefined") {
  globalThis.FerusCADModelClient = { createModelClient, SupersededError };
}
