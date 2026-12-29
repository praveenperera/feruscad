import { createModelClient, SupersededError } from "./model-client.js";

const REBUILD_TIMEOUT_MS = 60_000;
const FAST_DEBOUNCE_MS = 200;

const client = createModelClient({ timeoutMs: REBUILD_TIMEOUT_MS });
const sourceCache = new Map();

function stepPrecision(step) {
  const text = String(step ?? 1);
  const dot = text.indexOf(".");
  return dot < 0 ? 0 : text.length - dot - 1;
}

function normalizeValue(raw, param) {
  const step = param.step ?? 1;
  const digits = stepPrecision(step);
  const num = Number(raw);
  if (!Number.isFinite(num)) return param.defaultValue;
  const clamped = Math.min(param.max, Math.max(param.min, num));
  return Number(clamped.toFixed(digits));
}

function formatNumber(value, param) {
  const digits = stepPrecision(param.step ?? 1);
  return String(Number(value.toFixed(digits)));
}

function formatDisplay(value, param) {
  const num = formatNumber(value, param);
  if (param.unit === "deg") return `${num}°`;
  if (param.unit) return `${num} ${param.unit}`;
  return num;
}

function formatOverride(value, param) {
  return `${formatNumber(value, param)}${param.unit || ""}`;
}

function isAtDefault(value, param) {
  return Math.abs(value - param.defaultValue) < 1e-9;
}

function idleMessage(part) {
  return part?.slowRebuild
    ? "Drag a slider and release to update the model (takes about 15–20 s)."
    : "Change the dimensions to update the model.";
}

function rebuildingMessage(part) {
  return part?.slowRebuild
    ? "Updating planetary gearbox (takes about 15–20 s)…"
    : "Updating model…";
}

function friendlyErrorMessage(error) {
  const raw = error instanceof Error ? error.message : String(error || "");
  if (!raw || /wasm|webassembly|worker|protocol|buffer|binding|runtimeerror|unreachable/i.test(raw)) {
    return "Could not update the model. Try again or click Reset.";
  }
  return raw;
}

async function loadBaseSource(slug, api) {
  const cachedFromApp = api.getCachedStaticText?.(slug, "model.fcad");
  if (typeof cachedFromApp === "string") {
    sourceCache.set(slug, cachedFromApp);
    return cachedFromApp;
  }
  if (sourceCache.has(slug)) return sourceCache.get(slug);
  const response = await fetch(`demos/${slug}/model.fcad`);
  if (!response.ok) {
    throw new Error("Could not load this model. Check your connection and try again.");
  }
  const text = await response.text();
  sourceCache.set(slug, text);
  return text;
}

function mountSliders(api) {
  const slot = api.getParamsSlot?.();
  if (!slot) return;

  let active = null;

  function clearDebounce(state) {
    if (state?.debounceTimer != null) {
      clearTimeout(state.debounceTimer);
      state.debounceTimer = null;
    }
  }

  function collectOverrides(state) {
    const overrides = {};
    for (const param of state.params) {
      const value = state.values.get(param.name);
      if (!isAtDefault(value, param)) {
        overrides[param.name] = formatOverride(value, param);
      }
    }
    return overrides;
  }

  function overrideKey(overrides) {
    const entries = Object.entries(overrides).sort(([a], [b]) => a.localeCompare(b));
    return entries.map(([k, v]) => `${k}=${v}`).join("&");
  }

  function setStatus(state, kind, text) {
    if (active !== state) return;
    state.statusNode.dataset.state = kind;
    state.statusNode.textContent = text;
    state.panel.setAttribute("aria-busy", kind === "rebuilding" ? "true" : "false");
  }

  function syncControls(state) {
    let anyChanged = false;
    for (const param of state.params) {
      const value = state.values.get(param.name);
      const changed = !isAtDefault(value, param);
      if (changed) anyChanged = true;
      const ui = state.controls.get(param.name);
      if (!ui) continue;
      const numText = formatNumber(value, param);
      if (ui.input.value !== numText) ui.input.value = numText;
      ui.output.textContent = formatDisplay(value, param);
      ui.field.dataset.changed = String(changed);
    }
    state.resetButton.disabled = !anyChanged;
    return anyChanged;
  }

  function isStillActive(state, seq) {
    return (
      active === state &&
      state.requestSeq === seq &&
      api.getActiveSlug() === state.slug &&
      api.getSelectionToken() === state.token
    );
  }

  function invalidateInFlight(state) {
    clearDebounce(state);
    state.requestSeq += 1;
    state.inFlightKey = "";
    client.cancelPending();
  }

  function markDownloadsPending(state) {
    state.downloadsPending = true;
    api.setDownloadsPending?.(state.slug, true, state.token);
  }

  function restoreAppliedReady(state) {
    invalidateInFlight(state);
    state.downloadsPending = false;
    api.setDownloadsPending?.(state.slug, false, state.token);
    if (state.applied) {
      api.setExportCommand(state.slug, state.applied.exportCmd, state.token);
      api.setSourceText(state.slug, state.applied.sourceText, state.token);
      if (state.applied.checkText != null) {
        api.setCheckText(state.slug, state.applied.checkText, state.token);
      }
      setStatus(state, "ready", state.applied.readyText || "Model updated");
    }
  }

  function restoreToDefaults(state) {
    invalidateInFlight(state);
    state.applied = null;
    state.downloadsPending = false;
    for (const param of state.params) {
      state.values.set(param.name, param.defaultValue);
    }
    syncControls(state);
    api.restoreDefaults(state.slug, state.token);
    setStatus(state, "idle", idleMessage(state.part));
  }

  function handleReturnToCurrentApplied(state, key) {
    if (!key) {
      if (
        state.applied !== null ||
        state.inFlightKey !== "" ||
        state.debounceTimer != null ||
        state.downloadsPending ||
        state.statusNode.dataset.state !== "idle"
      ) {
        restoreToDefaults(state);
      } else {
        setStatus(state, "idle", idleMessage(state.part));
      }
      return true;
    }
    if (state.applied && key === state.applied.key) {
      restoreAppliedReady(state);
      return true;
    }
    return false;
  }

  async function runRebuild(state) {
    clearDebounce(state);
    const overrides = collectOverrides(state);
    const key = overrideKey(overrides);
    if (handleReturnToCurrentApplied(state, key)) return;
    if (key === state.inFlightKey) return;

    const mySeq = ++state.requestSeq;
    state.inFlightKey = key;
    markDownloadsPending(state);
    setStatus(state, "rebuilding", rebuildingMessage(state.part));

    try {
      const source = await loadBaseSource(state.slug, api);
      if (!isStillActive(state, mySeq)) return;

      const result = await client.rebuild({
        name: state.slug,
        source,
        overrides,
        include3mf: true,
        includeViewer: true,
      });
      if (!isStillActive(state, mySeq)) return;

      state.inFlightKey = "";

      if (!result?.ok) {
        const errors = Array.isArray(result?.summary?.errors)
          ? result.summary.errors.filter(Boolean)
          : [];
        const reason = errors[0] || "These dimensions cannot be built. Try different values or click Reset.";
        markDownloadsPending(state);
        if (result?.summary?.check_text) {
          api.setCheckText(state.slug, result.summary.check_text, state.token);
        }
        setStatus(state, "error", reason);
        return;
      }

      const threemfUrl = URL.createObjectURL(new Blob([result.threemfBytes], { type: "model/3mf" }));
      const fcadUrl = URL.createObjectURL(new Blob([result.patchedSource], { type: "text/plain;charset=utf-8" }));

      const applied = api.setDownloads(state.slug, { threemfUrl, fcadUrl }, state.token);
      if (!applied) {
        URL.revokeObjectURL(threemfUrl);
        URL.revokeObjectURL(fcadUrl);
        return;
      }

      state.downloadsPending = false;
      api.setViewerHtml(state.slug, result.viewerHtml, state.token);
      const overrideArgs = Object.entries(overrides)
        .map(([k, v]) => `${k}=${v}`)
        .join(" ");
      const exportCmd = `feruscad export ${state.slug}.fcad ${overrideArgs}`;
      const checkText = typeof result.summary?.check_text === "string"
        ? result.summary.check_text
        : null;
      api.setExportCommand(state.slug, exportCmd, state.token);
      api.setSourceText(state.slug, result.patchedSource, state.token);
      if (checkText != null) {
        api.setCheckText(state.slug, checkText, state.token);
      }

      const warningCount = Array.isArray(result.summary?.warnings) ? result.summary.warnings.length : 0;
      const suffix = warningCount > 0
        ? ` · ${warningCount} ${warningCount === 1 ? "warning" : "warnings"}`
        : "";
      const readyText = `Model updated${suffix}`;
      state.applied = {
        key,
        readyText,
        exportCmd,
        sourceText: result.patchedSource,
        checkText,
      };
      setStatus(state, "ready", readyText);
    } catch (error) {
      if (error instanceof SupersededError || error?.superseded) return;
      if (!isStillActive(state, mySeq)) return;
      state.inFlightKey = "";
      markDownloadsPending(state);
      setStatus(state, "error", friendlyErrorMessage(error));
    }
  }

  function renderFor(slug, token) {
    if (active) {
      invalidateInFlight(active);
    }

    const params = api.getParameters(slug);
    const part = api.parts?.[slug] || null;
    if (!params.length) {
      active = null;
      slot.replaceChildren();
      slot.hidden = true;
      return;
    }

    const panel = document.createElement("section");
    panel.className = "params-panel";
    panel.setAttribute("aria-labelledby", "demo-params-heading");
    panel.setAttribute("aria-busy", "false");

    const head = document.createElement("div");
    head.className = "params-head";

    const titleRow = document.createElement("div");
    titleRow.className = "params-title-row";
    const heading = document.createElement("h3");
    heading.id = "demo-params-heading";
    heading.textContent = "Parameters";
    const runtime = document.createElement("span");
    runtime.className = "params-runtime";
    runtime.textContent = "Runs on your device";
    titleRow.append(heading, runtime);

    const meta = document.createElement("div");
    meta.className = "params-meta";
    const statusNode = document.createElement("p");
    statusNode.id = "demo-params-status";
    statusNode.className = "params-status";
    statusNode.setAttribute("role", "status");
    statusNode.setAttribute("aria-live", "polite");
    statusNode.dataset.state = "idle";
    statusNode.textContent = idleMessage(part);

    const resetButton = document.createElement("button");
    resetButton.id = "demo-params-reset";
    resetButton.type = "button";
    resetButton.className = "params-reset";
    resetButton.textContent = "Reset";
    resetButton.disabled = true;

    meta.append(statusNode, resetButton);
    head.append(titleRow, meta);

    const grid = document.createElement("div");
    grid.className = "params-grid";
    grid.dataset.count = String(params.length);

    const values = new Map();
    const controls = new Map();

    const state = {
      slug,
      token,
      part,
      params,
      values,
      controls,
      panel,
      statusNode,
      resetButton,
      debounceTimer: null,
      requestSeq: 0,
      applied: null,
      inFlightKey: "",
      downloadsPending: false,
    };

    for (const param of params) {
      const initial = normalizeValue(param.defaultValue, param);
      values.set(param.name, initial);

      const inputId = `param-${slug}-${param.name}`;
      const field = document.createElement("div");
      field.className = "param-field";
      field.dataset.param = param.name;
      field.dataset.changed = "false";

      const row = document.createElement("div");
      row.className = "param-row";

      const label = document.createElement("label");
      label.className = "param-label";
      label.htmlFor = inputId;
      if (param.doc) label.title = param.doc;

      const nameSpan = document.createElement("span");
      nameSpan.className = "param-name";
      nameSpan.textContent = param.label || param.name;

      const keyCode = document.createElement("code");
      keyCode.className = "param-key";
      keyCode.textContent = param.name;

      label.append(nameSpan, keyCode);

      const output = document.createElement("output");
      output.className = "param-value";
      output.setAttribute("for", inputId);
      output.textContent = formatDisplay(initial, param);

      row.append(label, output);

      const input = document.createElement("input");
      input.id = inputId;
      input.className = "param-range";
      input.type = "range";
      input.name = param.name;
      input.min = String(param.min);
      input.max = String(param.max);
      input.step = String(param.step ?? 1);
      input.value = formatNumber(initial, param);
      input.dataset.param = param.name;

      const bounds = document.createElement("div");
      bounds.className = "param-bounds";
      bounds.setAttribute("aria-hidden", "true");
      const minSpan = document.createElement("span");
      minSpan.textContent = formatDisplay(param.min, param);
      const maxSpan = document.createElement("span");
      maxSpan.textContent = formatDisplay(param.max, param);
      bounds.append(minSpan, maxSpan);

      input.addEventListener("input", () => {
        if (active !== state) return;
        state.values.set(param.name, normalizeValue(input.value, param));
        syncControls(state);
        const key = overrideKey(collectOverrides(state));
        if (handleReturnToCurrentApplied(state, key)) return;
        if (key === state.inFlightKey) return;

        // invalidate any older in-flight rebuild immediately whenever slider values move
        invalidateInFlight(state);
        markDownloadsPending(state);

        if (state.part?.slowRebuild) {
          setStatus(state, "pending", "Release the slider to update the planetary gearbox (takes about 15–20 s).");
          return;
        }
        setStatus(state, "rebuilding", rebuildingMessage(state.part));
        state.debounceTimer = setTimeout(() => {
          state.debounceTimer = null;
          if (active === state) void runRebuild(state);
        }, FAST_DEBOUNCE_MS);
      });

      input.addEventListener("change", () => {
        if (active !== state) return;
        state.values.set(param.name, normalizeValue(input.value, param));
        syncControls(state);
        const key = overrideKey(collectOverrides(state));
        if (handleReturnToCurrentApplied(state, key)) return;
        if (key === state.inFlightKey) return;

        // flush any pending debounce or trigger rebuild on slider release
        void runRebuild(state);
      });

      controls.set(param.name, { field, input, output });
      field.append(row, input, bounds);
      grid.append(field);
    }

    resetButton.addEventListener("click", () => {
      if (active !== state) return;
      restoreToDefaults(state);
    });

    panel.append(head, grid);
    slot.replaceChildren(panel);
    slot.hidden = false;
    active = state;
  }

  document.addEventListener("feruscad:demo-change", (event) => {
    const slug = event.detail?.slug || api.getActiveSlug();
    const token = event.detail?.token ?? api.getSelectionToken();
    renderFor(slug, token);
  });

  const initialSlug = api.getActiveSlug();
  if (initialSlug) {
    renderFor(initialSlug, api.getSelectionToken());
  }
}

if (typeof window !== "undefined" && window.FERUSCAD_SHOWCASE) {
  mountSliders(window.FERUSCAD_SHOWCASE);
}
