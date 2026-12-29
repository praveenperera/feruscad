import { createModelClient, SupersededError } from "./model-client.js";

const REBUILD_TIMEOUT_MS = 60_000;
const FAST_DEBOUNCE_MS = 80;
const PROGRESS_DELAY_MS = 320;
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
  if (param.kind === "choice") return param.choices.includes(raw) ? raw : param.defaultValue;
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
  if (param.kind === "choice") {
    return Object.hasOwn(param.choiceLabels ?? {}, value) ? param.choiceLabels[value] : value;
  }
  const num = formatNumber(value, param);
  if (param.unit === "deg") return `${num}°`;
  if (param.unit) return `${num} ${param.unit}`;
  return num;
}

function formatOverride(value, param) {
  if (param.kind === "choice") return value;
  return `${formatNumber(value, param)}${param.unit || ""}`;
}

function isAtDefault(value, param) {
  if (param.kind === "choice") return value === param.defaultValue;
  return Math.abs(value - param.defaultValue) < 1e-9;
}

function syncRangeFill(input, value, param) {
  const span = param.max - param.min;
  const frac = span > 0 ? Math.min(1, Math.max(0, (value - param.min) / span)) : 0;
  input.style.setProperty("--range-pct", frac.toFixed(6));
}

function valueFromClientX(input, param, clientX) {
  const rect = input.getBoundingClientRect();
  if (!(rect.width > 0)) return normalizeValue(input.value, param);
  const thumbPx = parseFloat(getComputedStyle(input).getPropertyValue("--thumb")) || 28;
  const half = Math.min(thumbPx / 2, rect.width / 2);
  const usable = Math.max(1, rect.width - 2 * half);
  const frac = Math.min(1, Math.max(0, (clientX - (rect.left + half)) / usable));
  if (frac <= 0) return normalizeValue(param.min, param);
  if (frac >= 1) return normalizeValue(param.max, param);
  const raw = param.min + frac * (param.max - param.min);
  const numericStep = param.step === "any" ? NaN : Number(param.step ?? 1);
  if (Number.isFinite(numericStep) && numericStep > 0) {
    const steps = Math.round((raw - param.min) / numericStep);
    return normalizeValue(param.min + steps * numericStep, param);
  }
  return normalizeValue(raw, param);
}

function attachTouchSlider(input, param) {
  let touch = null;
  let synthetic = false;

  const findTouch = (list, id) => {
    for (let i = 0; i < list.length; i += 1) {
      if (list[i].identifier === id) return list[i];
    }
    return null;
  };

  const applyClientX = (clientX) => {
    const next = valueFromClientX(input, param, clientX);
    const nextText = formatNumber(next, param);
    if (input.value === nextText) return false;
    input.value = nextText;
    synthetic = true;
    try {
      input.dispatchEvent(new Event("input", { bubbles: true }));
    } finally {
      synthetic = false;
    }
    return true;
  };

  const suppressNativeTouchEvent = (event) => {
    if (!touch || synthetic) return;
    if (touch.intent !== "drag" && input.value !== touch.startValue) {
      input.value = touch.startValue;
    }
    event.stopImmediatePropagation();
  };

  input.addEventListener("input", suppressNativeTouchEvent);
  input.addEventListener("change", suppressNativeTouchEvent);

  input.addEventListener("touchstart", (event) => {
    if (event.touches.length !== 1) {
      if (touch && touch.intent !== "drag" && input.value !== touch.startValue) {
        input.value = touch.startValue;
      }
      touch = null;
      delete input.dataset.dragging;
      return;
    }
    const point = event.touches[0];
    touch = {
      id: point.identifier,
      startX: point.clientX,
      startY: point.clientY,
      startValue: input.value,
      intent: null,
      changed: false,
    };
  }, { passive: true });

  input.addEventListener("touchmove", (event) => {
    if (!touch) return;
    if (event.touches.length !== 1) {
      if (touch.intent !== "drag" && input.value !== touch.startValue) {
        input.value = touch.startValue;
      }
      touch = null;
      delete input.dataset.dragging;
      return;
    }
    const point = findTouch(event.touches, touch.id);
    if (!point) return;

    const dx = point.clientX - touch.startX;
    const dy = point.clientY - touch.startY;
    if (touch.intent === null) {
      if (Math.hypot(dx, dy) < 5) return;
      if (Math.abs(dy) > Math.abs(dx)) {
        touch.intent = "scroll";
        if (input.value !== touch.startValue) input.value = touch.startValue;
        return;
      }
      touch.intent = "drag";
      input.dataset.dragging = "true";
    }
    if (touch.intent !== "drag") {
      if (input.value !== touch.startValue) input.value = touch.startValue;
      return;
    }
    event.preventDefault();
    if (applyClientX(point.clientX)) touch.changed = true;
  }, { passive: false });

  input.addEventListener("touchend", (event) => {
    if (!touch) return;
    const point = findTouch(event.changedTouches, touch.id);
    const current = touch;
    touch = null;
    delete input.dataset.dragging;
    if (!point || current.intent === "scroll") {
      if (input.value !== current.startValue) input.value = current.startValue;
      return;
    }

    event.preventDefault();
    if (applyClientX(point.clientX)) current.changed = true;
    if (current.changed || input.value !== current.startValue) {
      synthetic = true;
      try {
        input.dispatchEvent(new Event("change", { bubbles: true }));
      } finally {
        synthetic = false;
      }
    }
  }, { passive: false });

  input.addEventListener("touchcancel", () => {
    const current = touch;
    touch = null;
    delete input.dataset.dragging;
    if (current && current.intent !== "drag" && input.value !== current.startValue) {
      input.value = current.startValue;
    }
  }, { passive: true });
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
    if (!item) continue;
    const curated = curatedByName.get(item.name);
    if (item.kind === "choice") {
      const { name, choices, default_value: defaultValue } = item;
      if (!Array.isArray(choices) || !choices.every((v) => typeof v === "string") || !choices.includes(defaultValue)) continue;
      const known = curated?.kind === "choice" ? curated : null;
      out.push({
        kind: "choice", name, choices, defaultValue,
        label: known?.label || humanizeName(name),
        doc: item.doc,
        choiceLabels: known?.choiceLabels,
      });
      continue;
    }
    if (!["length", "angle", "int", "number"].includes(item.kind)) continue;
    const defaultValue = Number(item.default_value);
    const min = item.min == null ? NaN : Number(item.min);
    const max = item.max == null ? NaN : Number(item.max);
    if (!Number.isFinite(defaultValue) || !Number.isFinite(min) || !Number.isFinite(max) || max <= min) {
      continue;
    }
    const unit = typeof item.unit === "string" ? item.unit : "";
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

// .fcad literals need a dot, but the same choice in an export command has none
function choiceSource(source, params, useDefaults = false) {
  const choices = params.filter((p) => p.kind === "choice");
  if (!choices.length) return source;
  return source.replace(/^(input[ \t]+(\w+)[ \t]*:[ \t]*\w+[ \t]*=[ \t]*)\.?(\w+);?(?=[ \t]*(?:\/\/.*)?$)/gm,
    (line, prefix, name, value) => {
      const param = choices.find((p) => p.name === name && p.choices.includes(value));
      return param ? `${prefix}.${useDefaults ? param.defaultValue : value}` : line;
    });
}

function parseDiagnostic(errors, checkText) {
  const list = Array.isArray(errors) ? errors.filter(Boolean) : [];
  const raw = list[0] || (typeof checkText === "string" ? checkText : "");
  const firstLine = raw
    .split("\n")
    .map((line) => line.trim())
    .find((line) => line.length > 0) || "Rebuild refused for this model.";
  const rawSummary = firstLine.replace(/^error(?:\[\w+\])?:\s*/i, "");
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

function progressMessage() {
  return "Updating…";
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
  const statusBar = document.getElementById("playground-status-bar");
  const statusNode = document.getElementById("playground-status");
  const progressBar = document.getElementById("playground-progress");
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

  function clearProgressTimer(state) {
    if (state?.progressTimer != null) {
      clearTimeout(state.progressTimer);
      state.progressTimer = null;
    }
  }

  function syncStatusUi(state) {
    if (active !== state) return;
    const kind = state.statusKind;
    const busy = kind === "rebuilding" || kind === "checking";
    const showProgress = state.progressPhase === "visible" && kind !== "error" && kind !== "dirty";
    let visible = false;
    let text = "";
    if (kind === "error") {
      visible = true;
      text = "Update failed";
    } else if (kind === "dirty") {
      visible = true;
      text = "Unsaved edits";
    } else if (showProgress) {
      visible = true;
      text = progressMessage();
    }
    if (statusBar) {
      statusBar.dataset.state = kind;
      statusBar.dataset.visible = visible ? "true" : "false";
    }
    if (progressBar) {
      progressBar.dataset.active = showProgress ? "true" : "false";
    }
    workbench.dataset.progress = showProgress ? "true" : "false";
    statusNode.dataset.state = kind;
    statusNode.textContent = text;
    workbench.setAttribute("aria-busy", busy ? "true" : "false");
    if (checkTab) {
      if (kind === "error") checkTab.dataset.alert = "error";
      else delete checkTab.dataset.alert;
    }
  }

  function beginProgressWait(state) {
    if (state.progressPhase === "visible" || state.progressPhase === "delayed") {
      syncStatusUi(state);
      return;
    }
    state.progressPhase = "delayed";
    state.progressTimer = setTimeout(() => {
      state.progressTimer = null;
      if (active !== state || state.progressPhase !== "delayed") return;
      state.progressPhase = "visible";
      syncStatusUi(state);
    }, PROGRESS_DELAY_MS);
    syncStatusUi(state);
  }

  function endProgressWait(state) {
    clearProgressTimer(state);
    state.progressPhase = "quiet";
    syncStatusUi(state);
  }

  function setStatus(state, kind) {
    if (active !== state) return;
    state.statusKind = kind;
    if (kind === "error" || kind === "dirty") {
      clearProgressTimer(state);
      state.progressPhase = "quiet";
    }
    syncStatusUi(state);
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
    const anyControlChanged = state.params.some((param) => {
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
      anyControlChanged ||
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

  function syncControls(state) {
    for (const param of state.params) {
      const value = state.values.get(param.name);
      if (value === undefined) continue;
      const changed = !isAtDefault(value, param);
      const ui = state.controls.get(param.name);
      if (!ui) continue;
      ui.setValue(value);
      ui.field.dataset.changed = String(changed);
    }
    syncPhoneStandHardware(state);
    updateResetButton(state);
  }

  // an unchecked preview is on screen only while its own checks run
  function showPreview(state, viewerHtml) {
    if (viewerHtml) {
      state.previewUnchecked = true;
      api.setViewerHtml(state.slug, viewerHtml, state.token);
      api.setViewerPending(state.slug, true, state.token);
    }
    setStatus(state, "checking");
  }

  function restoreCheckedViewer(state) {
    if (!state.previewUnchecked) return;
    state.previewUnchecked = false;
    api.setViewerHtml(state.slug, state.applied?.viewerHtml ?? null, state.token);
    api.setViewerPending(state.slug, false, state.token);
  }

  function showBuildFailure(state, error) {
    const message = friendlyErrorMessage(error instanceof Error ? error.message : String(error));
    api.setCheckText(state.slug, `error: ${message}`, state.token);
    showErrorBanner(state, parseDiagnostic([message], ""));
    setStatus(state, "error");
  }

  function invalidateInFlight(state, { keepProgressWait = false } = {}) {
    clearDebounce(state);
    state.requestSeq += 1;
    state.inFlightMode = "";
    state.inFlightKey = "";
    state.inFlightSource = "";
    client.cancelPending();
    if (!keepProgressWait) {
      endProgressWait(state);
    }
  }

  function markDownloadsPending(state) {
    state.downloadsPending = true;
    api.setDownloadsPending?.(state.slug, true, state.token);
  }

  function restoreAppliedReady(state) {
    invalidateInFlight(state);
    restoreCheckedViewer(state);
    state.codeDirty = false;
    state.downloadsPending = false;
    clearErrorBanner(state);
    api.setDownloadsPending?.(state.slug, false, state.token);
    if (state.applied) {
      state.inspectedWidth = state.applied.inspectedWidth ?? null;
      if (state.applied.params !== state.params) {
        renderParams(state, state.applied.params);
      }
      for (const param of state.params) {
        const appliedVal = state.applied.values?.get(param.name);
        state.values.set(param.name, appliedVal !== undefined ? appliedVal : param.defaultValue);
      }
      syncControls(state);
      setEditorSource(state, state.applied.source);
      api.setExportCommand(state.slug, state.applied.exportCmd, state.token);
      if (state.applied.checkText != null) {
        api.setCheckText(state.slug, state.applied.checkText, state.token);
      }
      setStatus(state, "ready");
    }
    updateResetButton(state);
  }

  function restoreToDefaults(state) {
    invalidateInFlight(state);
    state.applied = null;
    state.previewUnchecked = false;
    state.codeDirty = false;
    state.downloadsPending = false;
    state.sliderBaseSource = state.originalSource;
    state.inspectedWidth = null;
    clearErrorBanner(state);
    if (state.params !== state.originalParams) renderParams(state, state.originalParams);
    for (const param of state.params) {
      state.values.set(param.name, param.defaultValue);
    }
    syncControls(state);
    setEditorSource(state, state.originalSource ?? "", { updateHighlight: false });
    api.restoreDefaults(state.slug, state.token);
    setStatus(state, "idle");
    updateResetButton(state);
  }

  function handleReturnToCurrent(state, key) {
    if (state.codeDirty) return false;
    if (!key && state.sliderBaseSource === state.originalSource) {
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
        endProgressWait(state);
        setStatus(state, "idle");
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
    state.inFlightMode = mode;
    state.inFlightKey = mode === "slider" ? sliderKey : "";
    state.inFlightSource = source;
    restoreCheckedViewer(state);
    markDownloadsPending(state);
    clearErrorBanner(state);
    setStatus(state, "rebuilding");
    beginProgressWait(state);
    let viewerHtml = null;

    try {
      const buildSource = shouldInspect ? choiceSource(source, state.params) : source;
      const result = await client.rebuild({
        name: state.slug,
        source: buildSource,
        overrides,
        include3mf: true,
        includeViewer: true,
        onPreview: (preview) => {
          if (!isStillActive(state, mySeq)) return;
          viewerHtml = preview.viewerHtml;
          showPreview(state, viewerHtml);
        },
      });
      if (!isStillActive(state, mySeq)) return;

      state.inFlightMode = "";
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
        restoreCheckedViewer(state);
        markDownloadsPending(state);
        const publicText = friendlyErrorMessage(checkText);
        api.setCheckText(state.slug, publicText === checkText.trim() ? checkText : `error: ${publicText}`, state.token);
        showErrorBanner(state, diagnostic);
        if (diagnostic.line != null && document.getElementById("code-tab")?.getAttribute("aria-selected") === "true") {
          editor.scrollTop = Math.max(0, (diagnostic.line - 1) * LINE_HEIGHT_PX - Math.floor(editor.clientHeight / 3));
          syncEditorScroll(state);
        }
        setStatus(state, "error");
        updateResetButton(state);
        return;
      }

      const finalSource = result.patchedSource || buildSource;
      if (finalSource === state.originalSource && (state.codeDirty || state.sliderBaseSource !== state.originalSource)) {
        restoreToDefaults(state);
        return;
      }
      let nextParams = state.params;
      let nextInspectedWidth = state.inspectedWidth;
      if (shouldInspect) {
        const inspected = await client.inspect(finalSource);
        if (!isStillActive(state, mySeq)) return;
        if (!inspected?.ok) throw new Error("Could not read the inputs in this model.");
        nextParams = paramsFromInspect(inspected.inputs, state.originalParams);
        const widthInput = Array.isArray(inspected.inputs)
          ? inspected.inputs.find((item) => item?.name === "width")
          : null;
        nextInspectedWidth = widthInput && Number.isFinite(Number(widthInput.default_value))
          ? Number(widthInput.default_value)
          : null;
      }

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
      state.previewUnchecked = false;
      api.setViewerPending(state.slug, false, state.token);

      if (shouldInspect) {
        state.inspectedWidth = nextInspectedWidth;
        // keep the static example as the base when Code changed only choice literals
        const onlyChoices = finalSource !== state.originalSource &&
          choiceSource(finalSource, state.originalParams, true) === state.originalSource;
        state.sliderBaseSource = onlyChoices ? state.originalSource : finalSource;
        if (onlyChoices) {
          const values = new Map(nextParams.map((p) => [p.name, p.defaultValue]));
          renderParams(state, state.originalParams, values);
        } else {
          renderParams(state, nextParams);
        }
      } else {
        syncControls(state);
      }

      const currentOverrides = collectOverrides(state);
      const overrideEntries = Object.entries(currentOverrides);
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

      state.applied = {
        source: finalSource,
        sliderBaseSource: state.sliderBaseSource,
        sliderKey: overrideKey(currentOverrides),
        values: new Map(state.values),
        params: state.params,
        inspectedWidth: state.inspectedWidth,
        exportCmd,
        checkText,
        viewerHtml,
      };
      clearErrorBanner(state);
      state.statusKind = "ready";
      endProgressWait(state);
      updateResetButton(state);
    } catch (error) {
      if (error instanceof SupersededError || error?.superseded) return;
      if (!isStillActive(state, mySeq)) return;
      state.inFlightMode = "";
      state.inFlightKey = "";
      state.inFlightSource = "";
      restoreCheckedViewer(state);
      markDownloadsPending(state);
      showBuildFailure(state, error);
      updateResetButton(state);
    }
  }

  function hydrateBaseSource(state, source) {
    if (typeof source !== "string") return;
    sourceCache.set(state.slug, source);
    if (state.originalSource !== null) return;
    state.originalSource = source;
    if (state.sliderBaseSource === null) state.sliderBaseSource = source;
    if (!state.codeDirty && state.applied === null && state.editorSource === "") {
      setEditorSource(state, source);
    }
    updateResetButton(state);
  }

  async function runControlRebuild(state) {
    clearDebounce(state);
    const overrides = collectOverrides(state);
    const key = overrideKey(overrides);
    if (handleReturnToCurrent(state, key)) return;
    if (!state.codeDirty && key === state.inFlightKey && state.inFlightSource === state.sliderBaseSource) {
      return;
    }

    const wasCodeDirty = state.codeDirty;
    let source = wasCodeDirty ? state.editorSource : state.sliderBaseSource;
    if (source == null) {
      markDownloadsPending(state);
      setStatus(state, "rebuilding");
      beginProgressWait(state);
      const loadSeq = ++state.requestSeq;
      try {
        source = await loadBaseSource(state.slug, api);
        if (active === state && api.getActiveSlug() === state.slug && api.getSelectionToken() === state.token) {
          hydrateBaseSource(state, source);
        }
        if (!isStillActive(state, loadSeq) || state.codeDirty) {
          return;
        }
      } catch (error) {
        if (!isStillActive(state, loadSeq) || state.codeDirty) {
          return;
        }
        showBuildFailure(state, error);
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
      markDownloadsPending(state);
      setStatus(state, "rebuilding");
      beginProgressWait(state);
      const loadSeq = ++state.requestSeq;
      try {
        source = await loadBaseSource(state.slug, api);
        if (active === state && api.getActiveSlug() === state.slug && api.getSelectionToken() === state.token) {
          hydrateBaseSource(state, source);
        }
        if (!isStillActive(state, loadSeq) || state.codeDirty) {
          return;
        }
      } catch (error) {
        if (!isStillActive(state, loadSeq) || state.codeDirty) {
          return;
        }
        showBuildFailure(state, error);
        return;
      }
    }

    // if code is unmodified relative to the active slider base and sliders changed, include slider overrides
    const overrides = state.codeDirty ? {} : collectOverrides(state);
    const sliderKey = overrideKey(overrides);
    if (!state.codeDirty && sliderKey) {
      const targetSource = state.sliderBaseSource ?? source;
      if (state.inFlightMode === "slider" && state.inFlightKey === sliderKey && state.inFlightSource === targetSource) {
        return;
      }
      await executeBuild(state, {
        mode: "slider",
        source: targetSource,
        overrides,
        sliderKey,
        shouldInspect: false,
      });
      return;
    }

    if (state.inFlightMode === "code" && state.inFlightSource === source) {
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

  function renderParams(state, params, values = new Map()) {
    state.params = params;
    state.values = new Map();
    state.controls = new Map();

    if (!state.params.length) {
      const empty = document.createElement("p");
      empty.className = "params-empty";
      empty.textContent = "This design has no adjustable inputs.";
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
      const initial = normalizeValue(values.get(param.name) ?? param.defaultValue, param);
      state.values.set(param.name, initial);

      const inputId = `param-${state.slug}-${param.name}`;
      const field = document.createElement("div");
      field.className = "param-field";
      field.dataset.param = param.name;
      field.dataset.changed = String(!isAtDefault(initial, param));
      grid.append(field);

      if (param.kind === "choice") {
        const label = document.createElement("span");
        label.className = "param-name";
        label.id = inputId;
        label.textContent = param.label;
        const group = document.createElement("div");
        group.className = "param-choices";
        group.setAttribute("role", "group");
        group.setAttribute("aria-labelledby", label.id);
        for (const value of param.choices) {
          const button = document.createElement("button");
          button.type = "button";
          button.value = value;
          button.textContent = formatDisplay(value, param);
          button.addEventListener("click", () => {
            if (active !== state || state.values.get(param.name) === value) return;
            state.values.set(param.name, value);
            syncControls(state);
            void runControlRebuild(state);
          });
          group.append(button);
        }
        const setValue = (value) => {
          for (const button of group.children) {
            button.setAttribute("aria-pressed", String(button.value === value));
          }
        };
        setValue(initial);
        state.controls.set(param.name, { field, setValue });
        field.append(label, group);
        continue;
      }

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
      syncRangeFill(input, initial, param);
      attachTouchSlider(input, param);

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
        if (handleReturnToCurrent(state, key)) return;
        if (!state.codeDirty && key === state.inFlightKey && state.inFlightSource === state.sliderBaseSource) {
          return;
        }

        // invalidate any older in-flight rebuild immediately whenever slider values move
        const keepProgressWait = !state.part?.slowRebuild && state.progressPhase !== "quiet";
        invalidateInFlight(state, { keepProgressWait });
        restoreCheckedViewer(state);
        markDownloadsPending(state);

        setStatus(state, "idle");
        if (state.part?.slowRebuild) return;
        state.debounceTimer = setTimeout(() => {
          state.debounceTimer = null;
          if (active === state) void runControlRebuild(state);
        }, FAST_DEBOUNCE_MS);
      });

      input.addEventListener("change", () => {
        if (active !== state) return;
        state.values.set(param.name, normalizeValue(input.value, param));
        syncControls(state);
        void runControlRebuild(state);
      });

      const setValue = (value) => {
        const numText = formatNumber(value, param);
        if (input.value !== numText) input.value = numText;
        syncRangeFill(input, value, param);
        output.textContent = formatDisplay(value, param);
      };
      state.controls.set(param.name, { field, setValue });
      field.append(row, input, bounds);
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
    restoreCheckedViewer(state);
    state.codeDirty = true;
    markDownloadsPending(state);
    clearErrorBanner(state);
    setStatus(state, "dirty");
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
      progressTimer: null,
      progressPhase: "quiet",
      statusKind: "idle",
      requestSeq: 0,
      applied: null,
      inFlightMode: "",
      inFlightKey: "",
      inFlightSource: "",
      codeDirty: false,
      downloadsPending: false,
      previewUnchecked: false,
      inspectedWidth: null,
      errorLine: null,
      errorCol: null,
    };

    active = state;
    clearErrorBanner(state);
    renderParams(state, originalParams);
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
    setStatus(state, "idle");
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
    hydrateBaseSource(active, source);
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
