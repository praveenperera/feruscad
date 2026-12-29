import { createModelClient, SupersededError } from "./model-client.js";

const REBUILD_TIMEOUT_MS = 60_000;
const FAST_DEBOUNCE_MS = 200;
const LINE_HEIGHT_PX = 21;
const EDITOR_PAD_TOP_PX = 12;

const client = createModelClient({ timeoutMs: REBUILD_TIMEOUT_MS });
const sourceCache = new Map();

function decimalPlaces(value) {
  if (!Number.isFinite(value)) return 0;
  const text = String(value).toLowerCase();
  if (text.includes("e-")) {
    const [coeff, exp] = text.split("e-");
    const dot = coeff.indexOf(".");
    const frac = dot < 0 ? 0 : coeff.length - dot - 1;
    return frac + Number(exp);
  }
  const dot = text.indexOf(".");
  return dot < 0 ? 0 : text.length - dot - 1;
}

function stepPrecision(step) {
  if (step === "any") return null;
  return decimalPlaces(Number(step ?? 1));
}

function paramPrecision(param) {
  if (param?.step === "any") return null;
  return Math.max(
    stepPrecision(param?.step ?? 1) ?? 0,
    decimalPlaces(param?.defaultValue),
    decimalPlaces(param?.min),
  );
}

function isAlignedToStep(value, min, step) {
  if (step === "any") return true;
  const numericStep = Number(step);
  if (!Number.isFinite(numericStep) || numericStep <= 0) return false;
  const offset = (value - min) / numericStep;
  return Math.abs(offset - Math.round(offset)) < 1e-6;
}

function normalizeValue(raw, param) {
  const num = Number(raw);
  if (!Number.isFinite(num)) return param.defaultValue;
  const clamped = Math.min(param.max, Math.max(param.min, num));
  const digits = paramPrecision(param);
  if (digits == null) return Number(clamped.toPrecision(12));
  return Number(clamped.toFixed(digits));
}

function formatNumber(value, param) {
  const digits = paramPrecision(param);
  if (digits == null) return String(Number(value.toPrecision(12)));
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

function humanizeName(name) {
  const words = String(name || "").replace(/_/g, " ").trim();
  return words ? words[0].toUpperCase() + words.slice(1) : "";
}

function inferStep(kind, defaultValue, min, max) {
  if (kind === "int") {
    return isAlignedToStep(defaultValue, min, 1) ? 1 : "any";
  }
  const maxDecimals = Math.max(decimalPlaces(defaultValue), decimalPlaces(min), decimalPlaces(max));
  if (maxDecimals === 0) {
    const coarse = max - min <= 5 ? 0.5 : 1;
    if (isAlignedToStep(defaultValue, min, coarse)) return coarse;
  }
  if (maxDecimals <= 1) {
    if (isAlignedToStep(defaultValue, min, 0.5) && isAlignedToStep(max, min, 0.5)) return 0.5;
    if (max - min <= 5 && isAlignedToStep(defaultValue, min, 0.2) && isAlignedToStep(max, min, 0.2)) return 0.2;
    if (isAlignedToStep(defaultValue, min, 0.1)) return 0.1;
  }
  if (maxDecimals <= 2) {
    if (isAlignedToStep(defaultValue, min, 0.05) && isAlignedToStep(max, min, 0.05)) return 0.05;
    if (isAlignedToStep(defaultValue, min, 0.01)) return 0.01;
  }
  if (maxDecimals <= 6) {
    const fine = Number((10 ** -maxDecimals).toFixed(maxDecimals));
    if (isAlignedToStep(defaultValue, min, fine)) return fine;
  }
  return "any";
}

function paramsFromInspect(inspectedInputs, curatedParams) {
  if (!Array.isArray(inspectedInputs)) return [];
  const curatedByName = new Map((curatedParams || []).map((p) => [p.name, p]));
  const out = [];
  for (const item of inspectedInputs) {
    if (!item || !["length", "angle", "int", "number"].includes(item.kind)) continue;
    const defaultValue = Number(item.default_value);
    const min = item.min == null ? NaN : Number(item.min);
    const max = item.max == null ? NaN : Number(item.max);
    if (!Number.isFinite(defaultValue) || !Number.isFinite(min) || !Number.isFinite(max) || max <= min) {
      continue;
    }
    const unit = typeof item.unit === "string" ? item.unit : "";
    const curated = curatedByName.get(item.name);
    const sameShape = curated && curated.kind === item.kind && (curated.unit || "") === unit;
    const curatedAligned = sameShape && curated.step != null && isAlignedToStep(defaultValue, min, curated.step);
    const step = curatedAligned
      ? curated.step
      : inferStep(item.kind, defaultValue, min, max);
    const label = sameShape && curated.label
      ? curated.label
      : (item.doc && item.doc.length <= 28 ? item.doc : humanizeName(item.name));
    out.push({
      name: item.name,
      label,
      doc: item.doc || curated?.doc || "",
      kind: item.kind,
      defaultValue,
      min,
      max,
      step,
      unit,
    });
  }
  return out;
}

function parseDiagnostic(errors, checkText) {
  const list = Array.isArray(errors) ? errors.filter(Boolean) : [];
  const raw = list[0] || (typeof checkText === "string" ? checkText : "");
  const firstLine = raw
    .split("\n")
    .map((line) => line.trim())
    .find((line) => line.length > 0) || "Rebuild refused for this model.";
  const rawSummary = firstLine.replace(/^error:\s*/i, "");
  const summary = friendlyErrorMessage(rawSummary);
  const combined = list.length ? list.join("\n") : raw;
  const match = /-->\s+[^:\n]+:(\d+):(\d+)/.exec(combined) || /:(\d+):(\d+)/.exec(combined);
  if (match) {
    const line = Math.max(1, Number(match[1]));
    const col = Math.max(1, Number(match[2]));
    return { summary, line, col };
  }
  return { summary, line: null, col: null };
}

function lineColToOffset(text, line, col) {
  const lines = text.split("\n");
  const clampedLine = Math.min(Math.max(1, line), lines.length);
  let offset = 0;
  for (let i = 0; i < clampedLine - 1; i += 1) {
    offset += lines[i].length + 1;
  }
  const lineLen = lines[clampedLine - 1]?.length ?? 0;
  const clampedCol = Math.min(Math.max(1, col), lineLen + 1);
  return offset + (clampedCol - 1);
}

function idleMessage(part) {
  return part?.slowRebuild
    ? "Drag a slider and release, or edit code and click Run (~15–20 s)."
    : "Adjust sliders or edit code and click Run to update.";
}

function rebuildingMessage(part) {
  return part?.slowRebuild
    ? "Updating planetary gearbox (~15–20 s)…"
    : "Updating model on this device…";
}

function friendlyErrorMessage(raw) {
  const text = String(raw || "").trim();
  if (!text) return "Could not update this model. Try simpler dimensions or click Reset to example.";
  if (/timed out/i.test(text)) {
    return "This model took too long to update. Try simpler dimensions or click Reset to example.";
  }
  if (/buffer limit|exceeds maximum size|exceeded browser budget/i.test(text)) {
    return "This model is too complex to update on this device. Try simpler dimensions or click Reset to example.";
  }
  if (/\b(wasm|webassembly|web\s*worker|worker|protocol|cadmpeg|showcase\s+modeler|readback|read-back|local\s+cli)\b/i.test(text)) {
    return "Could not update the model on this device. Reload the page and try again.";
  }
  return text;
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
    throw new Error("Could not load the example code. Reload the page and try again.");
  }
  const text = await response.text();
  sourceCache.set(slug, text);
  return text;
}

function phoneStandBoltLengthMm(widthMm) {
  const width = Number(widthMm);
  const safe = Number.isFinite(width) && width > 0 ? width : 76;
  return Math.ceil((safe + 12 - 1e-9) / 10) * 10;
}

function mountPlayground(api) {
  const slot = api.getParamsSlot?.();
  const workbench = document.getElementById("demo-workbench");
  const statusNode = document.getElementById("playground-status");
  const runButton = document.getElementById("playground-run");
  const runKey = document.getElementById("playground-run-key");
  const resetButton = document.getElementById("playground-reset");
  const errorBox = document.getElementById("playground-error");
  const errorText = document.getElementById("playground-error-text");
  const errorJump = document.getElementById("playground-error-jump");
  const editor = document.getElementById("demo-editor");
  const highlight = document.getElementById("playground-highlight");
  const gutter = document.getElementById("playground-gutter");
  const errorLineBar = document.getElementById("playground-error-line");
  const checkTab = document.getElementById("check-tab");
  const phoneStandInline = document.getElementById("phone-stand-inline");
  const phoneStandGuide = document.getElementById("phone-stand-guide");
  if (!slot || !workbench || !statusNode || !runButton || !resetButton || !editor || !highlight || !gutter) {
    return;
  }

  const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent || "");
  if (runKey) runKey.textContent = isMac ? "⌘↵" : "Ctrl+↵";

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
      if (value !== undefined && !isAtDefault(value, param)) {
        overrides[param.name] = formatOverride(value, param);
      }
    }
    return overrides;
  }

  function overrideKey(overrides) {
    const entries = Object.entries(overrides).sort(([a], [b]) => a.localeCompare(b));
    return entries.map(([k, v]) => `${k}=${v}`).join("&");
  }

  function isStillActive(state, seq) {
    return (
      active === state &&
      state.requestSeq === seq &&
      api.getActiveSlug() === state.slug &&
      api.getSelectionToken() === state.token
    );
  }

  function setStatus(state, kind, text) {
    if (active !== state) return;
    statusNode.dataset.state = kind;
    statusNode.textContent = text;
    const busy = kind === "rebuilding";
    workbench.setAttribute("aria-busy", busy ? "true" : "false");
    runButton.disabled = busy;
    if (checkTab) {
      if (kind === "error") checkTab.dataset.alert = "error";
      else delete checkTab.dataset.alert;
    }
  }

  function syncErrorLinePosition(state) {
    if (!errorLineBar) return;
    if (!state?.errorLine) {
      errorLineBar.hidden = true;
      return;
    }
    errorLineBar.hidden = false;
    const offsetY = (state.errorLine - 1) * LINE_HEIGHT_PX - editor.scrollTop;
    errorLineBar.style.transform = `translateY(${offsetY}px)`;
  }

  function renderGutter(state, source) {
    const count = Math.max(1, source.split("\n").length);
    const fragment = document.createDocumentFragment();
    for (let i = 1; i <= count; i += 1) {
      const span = document.createElement("span");
      span.textContent = String(i);
      if (state.errorLine === i) span.className = "is-error";
      fragment.append(span);
    }
    gutter.replaceChildren(fragment);
    gutter.scrollTop = editor.scrollTop;
    syncErrorLinePosition(state);
  }

  function syncEditorScroll(state) {
    highlight.scrollTop = editor.scrollTop;
    highlight.scrollLeft = editor.scrollLeft;
    gutter.scrollTop = editor.scrollTop;
    syncErrorLinePosition(state);
  }

  function setEditorSource(state, source, { updateHighlight = true } = {}) {
    state.editorSource = source;
    if (editor.value !== source) {
      editor.value = source;
    }
    if (updateHighlight) {
      api.setSourceText(state.slug, source, state.token);
    }
    renderGutter(state, source);
    syncEditorScroll(state);
  }

  function clearErrorBanner(state) {
    state.errorLine = null;
    state.errorCol = null;
    if (errorBox) errorBox.hidden = true;
    if (errorText) errorText.textContent = "";
    if (errorJump) errorJump.hidden = true;
    renderGutter(state, state.editorSource);
  }

  function showErrorBanner(state, diagnostic) {
    if (active !== state) return;
    state.errorLine = diagnostic.line;
    state.errorCol = diagnostic.col;
    if (errorText) errorText.textContent = diagnostic.summary;
    if (errorJump) {
      if (diagnostic.line != null) {
        errorJump.textContent = diagnostic.col != null
          ? `Line ${diagnostic.line}, Col ${diagnostic.col}`
          : `Line ${diagnostic.line}`;
        errorJump.hidden = false;
      } else {
        errorJump.hidden = true;
      }
    }
    if (errorBox) errorBox.hidden = false;
    renderGutter(state, state.editorSource);
  }

  function jumpToError(state) {
    if (!state?.errorLine) return;
    api.selectTab?.("code-tab");
    const line = state.errorLine;
    const col = state.errorCol || 1;
    const offset = lineColToOffset(editor.value, line, col);
    const targetTop = Math.max(0, (line - 1) * LINE_HEIGHT_PX - Math.floor(editor.clientHeight / 3));
    editor.focus();
    editor.setSelectionRange(offset, offset);
    editor.scrollTop = targetTop;
    syncEditorScroll(state);
  }

  function currentAppliedSource(state) {
    if (state.applied) return state.applied.source;
    return state.originalSource;
  }

  function updateResetButton(state) {
    const anySliderChanged = state.params.some((param) => {
      const value = state.values.get(param.name);
      return value !== undefined && !isAtDefault(value, param);
    });
    const codeDiffersFromOriginal =
      state.originalSource !== null && state.editorSource !== state.originalSource;
    const baseDiffersFromOriginal =
      state.originalSource !== null &&
      state.sliderBaseSource !== null &&
      state.sliderBaseSource !== state.originalSource;
    resetButton.disabled = !(
      anySliderChanged ||
      codeDiffersFromOriginal ||
      baseDiffersFromOriginal ||
      state.applied !== null ||
      state.codeDirty
    );
  }

  function syncPhoneStandHardware(state) {
    const isPhoneStand = state?.slug === "phone-stand";
    if (phoneStandInline) phoneStandInline.hidden = !isPhoneStand;
    if (phoneStandGuide) phoneStandGuide.hidden = !isPhoneStand;
    if (!isPhoneStand) return;

    const sliderWidth = state.values?.get("width");
    const widthVal = Number.isFinite(sliderWidth)
      ? sliderWidth
      : (Number.isFinite(state.inspectedWidth) ? state.inspectedWidth : 76);
    const widthParam = state.params?.find((p) => p.name === "width") || { step: 1, unit: "mm" };
    const widthLabel = formatDisplay(widthVal, widthParam);
    const boltLength = phoneStandBoltLengthMm(widthVal);
    const boltLabel = `M6 × ${boltLength} mm`;

    for (const el of document.querySelectorAll("[data-ps-bolt]")) {
      el.textContent = boltLabel;
    }
    for (const el of document.querySelectorAll("[data-ps-width]")) {
      el.textContent = widthLabel;
    }
  }

  function syncSliderControls(state) {
    for (const param of state.params) {
      const value = state.values.get(param.name);
      if (value === undefined) continue;
      const changed = !isAtDefault(value, param);
      const ui = state.controls.get(param.name);
      if (!ui) continue;
      const numText = formatNumber(value, param);
      if (ui.input.value !== numText) ui.input.value = numText;
      ui.output.textContent = formatDisplay(value, param);
      ui.field.dataset.changed = String(changed);
    }
    syncPhoneStandHardware(state);
    updateResetButton(state);
  }

  function invalidateInFlight(state) {
    clearDebounce(state);
    state.requestSeq += 1;
    state.inFlightKey = "";
    state.inFlightSource = "";
    client.cancelPending();
  }

  function markDownloadsPending(state) {
    state.downloadsPending = true;
    api.setDownloadsPending?.(state.slug, true, state.token);
  }

  function restoreAppliedReady(state) {
    invalidateInFlight(state);
    state.codeDirty = false;
    state.downloadsPending = false;
    clearErrorBanner(state);
    api.setDownloadsPending?.(state.slug, false, state.token);
    if (state.applied) {
      state.inspectedWidth = state.applied.inspectedWidth ?? null;
      if (state.applied.params !== state.params) {
        renderSliders(state, state.applied.params);
      }
      for (const param of state.params) {
        const appliedVal = state.applied.values?.get(param.name);
        state.values.set(param.name, appliedVal !== undefined ? appliedVal : param.defaultValue);
      }
      syncSliderControls(state);
      setEditorSource(state, state.applied.source);
      api.setExportCommand(state.slug, state.applied.exportCmd, state.token);
      if (state.applied.checkText != null) {
        api.setCheckText(state.slug, state.applied.checkText, state.token);
      }
      setStatus(state, "ready", state.applied.readyText || "Updated");
    }
    updateResetButton(state);
  }

  function restoreToDefaults(state) {
    invalidateInFlight(state);
    state.applied = null;
    state.codeDirty = false;
    state.downloadsPending = false;
    state.sliderBaseSource = state.originalSource;
    state.inspectedWidth = null;
    clearErrorBanner(state);
    renderSliders(state, state.originalParams);
    for (const param of state.params) {
      state.values.set(param.name, param.defaultValue);
    }
    syncSliderControls(state);
    if (state.originalSource !== null) {
      setEditorSource(state, state.originalSource, { updateHighlight: false });
    }
    api.restoreDefaults(state.slug, state.token);
    setStatus(state, "idle", idleMessage(state.part));
    updateResetButton(state);
  }

  function isAnchoredToOriginal(state) {
    return (
      !state.codeDirty &&
      state.originalSource !== null &&
      (state.sliderBaseSource === null || state.sliderBaseSource === state.originalSource)
    );
  }

  function handleSliderReturnToCurrent(state, key) {
    if (state.codeDirty) return false;
    if (!key && isAnchoredToOriginal(state)) {
      if (
        state.applied !== null ||
        state.inFlightKey !== "" ||
        state.inFlightSource !== "" ||
        state.debounceTimer != null ||
        state.downloadsPending ||
        statusNode.dataset.state !== "idle"
      ) {
        restoreToDefaults(state);
      } else {
        setStatus(state, "idle", idleMessage(state.part));
        updateResetButton(state);
      }
      return true;
    }
    if (
      state.applied &&
      state.applied.sliderBaseSource === state.sliderBaseSource &&
      state.applied.sliderKey === key
    ) {
      restoreAppliedReady(state);
      return true;
    }
    return false;
  }

  async function executeBuild(state, { mode, source, overrides, sliderKey, shouldInspect }) {
    const mySeq = ++state.requestSeq;
    state.inFlightKey = mode === "slider" ? sliderKey : "";
    state.inFlightSource = source;
    markDownloadsPending(state);
    clearErrorBanner(state);
    setStatus(state, "rebuilding", rebuildingMessage(state.part));

    const startedAt = performance.now();
    try {
      const result = await client.rebuild({
        name: state.slug,
        source,
        overrides,
        include3mf: true,
        includeViewer: true,
      });
      if (!isStillActive(state, mySeq)) return;

      state.inFlightKey = "";
      state.inFlightSource = "";

      if (!result?.ok) {
        const errors = Array.isArray(result?.summary?.errors)
          ? result.summary.errors.filter(Boolean)
          : [];
        const checkText = typeof result?.summary?.check_text === "string" && result.summary.check_text.length > 0
          ? result.summary.check_text
          : errors.join("\n");
        const diagnostic = parseDiagnostic(errors, checkText);
        markDownloadsPending(state);
        if (checkText) {
          api.setCheckText(state.slug, checkText, state.token);
        }
        showErrorBanner(state, diagnostic);
        if (diagnostic.line != null && document.getElementById("code-tab")?.getAttribute("aria-selected") === "true") {
          editor.scrollTop = Math.max(0, (diagnostic.line - 1) * LINE_HEIGHT_PX - Math.floor(editor.clientHeight / 3));
          syncEditorScroll(state);
        }
        setStatus(state, "error", "Could not update model — fix the error below.");
        updateResetButton(state);
        return;
      }

      const finalSource = result.patchedSource || source;
      let nextParams = state.params;
      let nextInspectedWidth = state.inspectedWidth;
      if (shouldInspect) {
        const inspected = await client.inspect(finalSource);
        if (!isStillActive(state, mySeq)) return;
        if (inspected?.ok) {
          nextParams = paramsFromInspect(inspected.inputs, state.originalParams);
          const widthInput = Array.isArray(inspected.inputs)
            ? inspected.inputs.find((item) => item?.name === "width")
            : null;
          nextInspectedWidth = widthInput && Number.isFinite(Number(widthInput.default_value))
            ? Number(widthInput.default_value)
            : null;
        }
      }

      const elapsedMs = Math.max(1, Math.round(performance.now() - startedAt));
      const threemfUrl = URL.createObjectURL(new Blob([result.threemfBytes], { type: "model/3mf" }));
      const fcadUrl = URL.createObjectURL(new Blob([finalSource], { type: "text/plain;charset=utf-8" }));

      const appliedOk = api.setDownloads(state.slug, { threemfUrl, fcadUrl }, state.token);
      if (!appliedOk) {
        URL.revokeObjectURL(threemfUrl);
        URL.revokeObjectURL(fcadUrl);
        return;
      }

      state.downloadsPending = false;
      state.codeDirty = false;
      api.setViewerHtml(state.slug, result.viewerHtml, state.token);

      const overrideEntries = Object.entries(overrides);
      const exportCmd = overrideEntries.length > 0
        ? `feruscad export ${state.slug}.fcad ${overrideEntries.map(([k, v]) => `${k}=${v}`).join(" ")}`
        : `feruscad export ${state.slug}.fcad`;
      const checkText = typeof result.summary?.check_text === "string"
        ? result.summary.check_text
        : null;

      api.setExportCommand(state.slug, exportCmd, state.token);
      setEditorSource(state, finalSource);
      if (checkText != null) {
        api.setCheckText(state.slug, checkText, state.token);
      }

      if (shouldInspect) {
        state.sliderBaseSource = finalSource;
        state.inspectedWidth = nextInspectedWidth;
        renderSliders(state, nextParams);
      } else {
        syncSliderControls(state);
      }

      const appliedValues = new Map(state.values);
      const warningCount = Array.isArray(result.summary?.warnings) ? result.summary.warnings.length : 0;
      const suffix = warningCount > 0
        ? ` · ${warningCount} ${warningCount === 1 ? "warning" : "warnings"}`
        : "";
      const readyText = `Updated (${elapsedMs} ms)${suffix}`;

      state.applied = {
        source: finalSource,
        sliderBaseSource: state.sliderBaseSource,
        sliderKey: shouldInspect ? "" : sliderKey,
        values: appliedValues,
        params: state.params,
        inspectedWidth: state.inspectedWidth,
        readyText,
        exportCmd,
        checkText,
      };
      clearErrorBanner(state);
      setStatus(state, "ready", readyText);
      updateResetButton(state);
    } catch (error) {
      if (error instanceof SupersededError || error?.superseded) return;
      if (!isStillActive(state, mySeq)) return;
      state.inFlightKey = "";
      state.inFlightSource = "";
      markDownloadsPending(state);
      const message = friendlyErrorMessage(error instanceof Error ? error.message : "");
      const diagnostic = parseDiagnostic([message], "");
      showErrorBanner(state, diagnostic);
      setStatus(state, "error", "Could not update model — check the message below.");
      updateResetButton(state);
    }
  }

  async function runSliderRebuild(state) {
    clearDebounce(state);
    const overrides = collectOverrides(state);
    const key = overrideKey(overrides);
    if (handleSliderReturnToCurrent(state, key)) return;
    if (!state.codeDirty && key === state.inFlightKey && state.inFlightSource === state.sliderBaseSource) {
      return;
    }

    const wasCodeDirty = state.codeDirty;
    let source = wasCodeDirty ? state.editorSource : state.sliderBaseSource;
    if (source == null) {
      const loadSeq = state.requestSeq;
      try {
        source = await loadBaseSource(state.slug, api);
        if (active === state && api.getActiveSlug() === state.slug && api.getSelectionToken() === state.token) {
          if (state.originalSource == null) state.originalSource = source;
        }
        if (!isStillActive(state, loadSeq) || state.codeDirty) {
          return;
        }
        if (state.sliderBaseSource == null) state.sliderBaseSource = source;
      } catch (error) {
        if (!isStillActive(state, loadSeq) || state.codeDirty) {
          return;
        }
        const message = friendlyErrorMessage(error instanceof Error ? error.message : String(error));
        showErrorBanner(state, parseDiagnostic([message], ""));
        setStatus(state, "error", "Could not update model — check the message below.");
        return;
      }
    }

    await executeBuild(state, {
      mode: "slider",
      source,
      overrides,
      sliderKey: key,
      shouldInspect: wasCodeDirty,
    });
  }

  async function runCodeBuild(state) {
    clearDebounce(state);
    let source = state.editorSource;
    if (!source && state.originalSource == null) {
      const loadSeq = state.requestSeq;
      try {
        source = await loadBaseSource(state.slug, api);
        if (active === state && api.getActiveSlug() === state.slug && api.getSelectionToken() === state.token) {
          if (state.originalSource == null) state.originalSource = source;
        }
        if (!isStillActive(state, loadSeq) || state.codeDirty || state.editorSource) {
          return;
        }
        state.sliderBaseSource = source;
        setEditorSource(state, source);
      } catch (error) {
        if (!isStillActive(state, loadSeq) || state.codeDirty) {
          return;
        }
        const message = friendlyErrorMessage(error instanceof Error ? error.message : String(error));
        showErrorBanner(state, parseDiagnostic([message], ""));
        setStatus(state, "error", "Could not update model — check the message below.");
        return;
      }
    }

    // if code is unmodified relative to the active slider base and sliders changed, include slider overrides
    const overrides = state.codeDirty ? {} : collectOverrides(state);
    const sliderKey = overrideKey(overrides);
    if (!state.codeDirty && sliderKey) {
      await executeBuild(state, {
        mode: "slider",
        source: state.sliderBaseSource ?? source,
        overrides,
        sliderKey,
        shouldInspect: false,
      });
      return;
    }

    await executeBuild(state, {
      mode: "code",
      source,
      overrides: {},
      sliderKey: "",
      shouldInspect: true,
    });
  }

  function renderSliders(state, params) {
    state.params = params.map((item) => ({ ...item }));
    state.values = new Map();
    state.controls = new Map();

    if (!state.params.length) {
      const empty = document.createElement("p");
      empty.className = "params-empty";
      empty.innerHTML = "";
      empty.append(
        "This design has no adjustable sliders yet. Add a ranged input such as ",
        Object.assign(document.createElement("code"), { textContent: "input width: Length = 80mm in 40mm..=140mm" }),
        " in the Code tab, then click Run.",
      );
      slot.replaceChildren(empty);
      slot.hidden = false;
      syncPhoneStandHardware(state);
      updateResetButton(state);
      return;
    }

    const grid = document.createElement("div");
    grid.className = "params-grid";
    grid.dataset.count = String(state.params.length);

    for (const param of state.params) {
      const initial = normalizeValue(param.defaultValue, param);
      state.values.set(param.name, initial);

      const inputId = `param-${state.slug}-${param.name}`;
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
        syncSliderControls(state);
        const key = overrideKey(collectOverrides(state));
        if (handleSliderReturnToCurrent(state, key)) return;
        if (!state.codeDirty && key === state.inFlightKey && state.inFlightSource === state.sliderBaseSource) {
          return;
        }

        // invalidate any older in-flight rebuild immediately whenever slider values move
        invalidateInFlight(state);
        markDownloadsPending(state);

        if (state.part?.slowRebuild) {
          setStatus(state, "pending", "Release slider to update planetary gearbox (~15–20 s).");
          return;
        }
        setStatus(state, "rebuilding", rebuildingMessage(state.part));
        state.debounceTimer = setTimeout(() => {
          state.debounceTimer = null;
          if (active === state) void runSliderRebuild(state);
        }, FAST_DEBOUNCE_MS);
      });

      input.addEventListener("change", () => {
        if (active !== state) return;
        state.values.set(param.name, normalizeValue(input.value, param));
        syncSliderControls(state);
        const key = overrideKey(collectOverrides(state));
        if (handleSliderReturnToCurrent(state, key)) return;
        if (!state.codeDirty && key === state.inFlightKey && state.inFlightSource === state.sliderBaseSource) {
          return;
        }
        void runSliderRebuild(state);
      });

      state.controls.set(param.name, { field, input, output });
      field.append(row, input, bounds);
      grid.append(field);
    }

    slot.replaceChildren(grid);
    slot.hidden = false;
    syncPhoneStandHardware(state);
    updateResetButton(state);
  }

  function handleEditorInput() {
    const state = active;
    if (!state) return;
    const nextSource = editor.value;
    state.editorSource = nextSource;
    api.setSourceText(state.slug, nextSource, state.token);
    renderGutter(state, nextSource);
    syncEditorScroll(state);

    const appliedSource = currentAppliedSource(state);
    if (appliedSource !== null && nextSource === appliedSource) {
      if (state.applied !== null) {
        restoreAppliedReady(state);
      } else {
        const key = overrideKey(collectOverrides(state));
        if (!key) {
          restoreToDefaults(state);
        } else {
          state.codeDirty = false;
          updateResetButton(state);
        }
      }
      return;
    }

    invalidateInFlight(state);
    state.codeDirty = true;
    markDownloadsPending(state);
    clearErrorBanner(state);
    setStatus(state, "dirty", "Unsaved edits — click Run to update.");
    updateResetButton(state);
  }

  function exitEditorFocus() {
    const activeTab = workbench.querySelector('[role="tab"][aria-selected="true"]');
    const candidates = [
      runButton,
      resetButton,
      activeTab,
      document.getElementById("customize-tab"),
      document.getElementById("code-tab"),
    ];
    for (const el of candidates) {
      if (!el || el.disabled || el.hidden || el.getAttribute("aria-disabled") === "true") continue;
      el.focus();
      if (document.activeElement === el) return;
    }
    editor.blur();
  }

  editor.addEventListener("input", handleEditorInput);
  editor.addEventListener("scroll", () => {
    if (active) syncEditorScroll(active);
  });
  editor.addEventListener("keydown", (event) => {
    if (!active) return;
    if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
      event.preventDefault();
      void runCodeBuild(active);
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      exitEditorFocus();
      return;
    }
    if (event.key === "Tab" && !event.ctrlKey && !event.metaKey && !event.altKey) {
      event.preventDefault();
      const start = editor.selectionStart;
      const end = editor.selectionEnd;
      if (event.shiftKey) {
        const lineStart = editor.value.lastIndexOf("\n", Math.max(0, start - 1)) + 1;
        const prefix = editor.value.slice(lineStart, lineStart + 4);
        const remove = /^ {1,4}/.exec(prefix)?.[0].length || 0;
        if (remove > 0) {
          editor.setRangeText("", lineStart, lineStart + remove, "preserve");
          const nextStart = Math.max(lineStart, start - remove);
          const nextEnd = Math.max(lineStart, end - remove);
          editor.setSelectionRange(nextStart, nextEnd);
          handleEditorInput();
        }
      } else {
        editor.setRangeText("    ", start, end, "end");
        handleEditorInput();
      }
    }
  });

  runButton.addEventListener("click", () => {
    if (active) void runCodeBuild(active);
  });

  resetButton.addEventListener("click", () => {
    if (active) restoreToDefaults(active);
  });

  if (errorJump) {
    errorJump.addEventListener("click", () => {
      if (active) jumpToError(active);
    });
  }

  function renderFor(slug, token) {
    if (active) {
      invalidateInFlight(active);
    }

    const originalParams = api.getParameters(slug);
    const part = api.parts?.[slug] || null;
    const cachedSource = api.getCachedStaticText?.(slug, "model.fcad") ?? sourceCache.get(slug) ?? null;

    const state = {
      slug,
      token,
      part,
      originalParams,
      params: [],
      values: new Map(),
      controls: new Map(),
      originalSource: cachedSource,
      sliderBaseSource: cachedSource,
      editorSource: cachedSource ?? "",
      debounceTimer: null,
      requestSeq: 0,
      applied: null,
      inFlightKey: "",
      inFlightSource: "",
      codeDirty: false,
      downloadsPending: false,
      inspectedWidth: null,
      errorLine: null,
      errorCol: null,
    };

    active = state;
    clearErrorBanner(state);
    renderSliders(state, originalParams);
    syncPhoneStandHardware(state);
    if (cachedSource !== null) {
      setEditorSource(state, cachedSource, { updateHighlight: false });
    } else {
      editor.value = "";
      renderGutter(state, "");
    }
    editor.scrollTop = 0;
    editor.scrollLeft = 0;
    syncEditorScroll(state);
    setStatus(state, "idle", idleMessage(part));
    updateResetButton(state);
  }

  document.addEventListener("feruscad:demo-change", (event) => {
    const slug = event.detail?.slug || api.getActiveSlug();
    const token = event.detail?.token ?? api.getSelectionToken();
    renderFor(slug, token);
  });

  document.addEventListener("feruscad:source-loaded", (event) => {
    const { slug, token, source } = event.detail || {};
    if (!active || active.slug !== slug || active.token !== token) return;
    if (typeof source !== "string") return;
    sourceCache.set(slug, source);
    if (active.originalSource === null) {
      active.originalSource = source;
      if (active.sliderBaseSource === null) active.sliderBaseSource = source;
      if (!active.codeDirty && active.applied === null) {
        setEditorSource(active, source, { updateHighlight: false });
      }
      updateResetButton(active);
    }
  });

  document.addEventListener("feruscad:tab-change", (event) => {
    if (event.detail?.id === "code-tab" && active) {
      syncEditorScroll(active);
    }
  });

  const initialSlug = api.getActiveSlug();
  if (initialSlug) {
    renderFor(initialSlug, api.getSelectionToken());
  }
}

if (typeof window !== "undefined" && window.FERUSCAD_SHOWCASE) {
  mountPlayground(window.FERUSCAD_SHOWCASE);
}
