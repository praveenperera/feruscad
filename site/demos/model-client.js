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
 */
export function createModelClient(options = {}) {
  const {
    workerUrl = new URL("./model-worker.js", import.meta.url),
    wasmUrl = new URL("./feruscad_model.wasm.gz", import.meta.url).href,
    timeoutMs = 20_000,
    createWorker = (url) => new Worker(url, { type: "module" }),
  } = options;

  let worker = null;
  let nextId = 1;
  let active = null;
  let queuedRebuild = null;
  const pendingInspects = [];

  function clearTimer(entry) {
    if (entry?.timer != null) {
      clearTimeout(entry.timer);
      entry.timer = null;
    }
  }

  function resetWorker(reason) {
    if (worker) {
      worker.terminate();
      worker = null;
    }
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
      if (!active || data?.id !== active.id) return;
      const done = active;
      clearTimer(done);
      active = null;

      // if a newer rebuild arrived while this rebuild was running, drop the stale frame
      if (done.op === "rebuild" && queuedRebuild) {
        done.reject(new SupersededError());
      } else if (data.error) {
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
          if (active === next) {
            resetWorker(new Error("This model took too long to update. Try different values or click Reset."));
          }
        }, timeoutMs);
      }
      target.postMessage({
        protocol: PROTOCOL,
        id: next.id,
        op: next.op,
        wasmUrl,
        request: next.request,
        source: next.source,
      });
    } catch (err) {
      clearTimer(next);
      if (active === next) active = null;
      if (worker && worker === target) {
        try {
          worker.terminate();
        } catch {}
        worker = null;
      }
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

  function rebuild({ name = "design", source = "", overrides = {}, include3mf = true, includeViewer = true, limits } = {}) {
    return new Promise((resolve, reject) => {
      if (queuedRebuild) {
        queuedRebuild.reject(new SupersededError());
      }
      queuedRebuild = {
        id: nextId++,
        op: "rebuild",
        source,
        request: {
          name,
          overrides,
          include_3mf: include3mf,
          include_viewer: includeViewer,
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
