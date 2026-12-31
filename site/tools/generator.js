import { createModelClient, SupersededError } from "../demos/model-client.js";
import { copyOnPress } from "./copy.js";
import { connectDock } from "./dock.js";
import { createViewer } from "./viewer.js";

const BUILD_DELAY_MS = 120;
const PROGRESS_DELAY_MS = 320;
const BUILD_TIMEOUT_MS = 60_000;

export const byId = (id) => document.getElementById(id);
export const wide = matchMedia("(min-width: 78rem)");

export function setText(node, text) {
  if (node.textContent !== text) node.textContent = text;
}

const element = (tag, className, textContent = "") => Object.assign(document.createElement(tag), { className, textContent });

function list(className, items) {
  const own = element("ul", className);
  own.append(...items);
  return own;
}

const listItems = (messages, className = "") => messages.map((message) => element("li", className, message));

function fillList(host, messages) {
  host.hidden = messages.length === 0;
  host.replaceChildren(...listItems(messages));
}

/** Draws again whenever the room for a drawing changes. On a narrow window the drawing sets its own height */
export function redrawWithRoom(host, draw) {
  let drawn = "";
  wide.addEventListener("change", draw);
  new ResizeObserver(([{ contentRect: { width, height } }]) => {
    const room = wide.matches ? `${width} ${height}` : String(width);
    if (room === drawn) return;
    drawn = room;
    draw();
  }).observe(host);
  document.fonts.ready.then(draw);
}

const TOKENS = /(\/\/.*)|("(?:[^"\\]|\\.)*")|\b(\d+(?:\.\d+)?(?:[a-z]+\d*)?)\b|\b(input|let|fn|for|in|with|if|else|struct|require|test|holds|true|false)\b|\b([A-Z][A-Za-z0-9]*)\b/g;
const TOKEN_CLASSES = ["c", "s", "n", "w", "t"];

/** Every piece goes in as text, so a name can never become markup */
function drawCode(source) {
  const nodes = [];
  let at = 0;
  for (const found of source.matchAll(TOKENS)) {
    const kind = TOKEN_CLASSES[found.slice(1).findIndex((group) => group !== undefined)];
    nodes.push(source.slice(at, found.index), element("span", kind, found[0]));
    at = found.index + found[0].length;
  }
  byId("code").replaceChildren(...nodes, source.slice(at));
  byId("copy-code").hidden = false;
}

const FILES = [
  { id: "get-3mf", ending: "3mf", type: "model/3mf", contentOf: ({ threemfBytes }) => threemfBytes },
  { id: "get-step", ending: "step", type: "application/step", contentOf: ({ stepBytes }) => stepBytes },
  { id: "get-fcad", ending: "fcad", type: "text/plain;charset=utf-8", contentOf: (_, source) => source },
].filter(({ id }) => byId(id));

/** The addresses of the files of a build. One without content has none */
function filesOf(result, source) {
  return new Map(FILES.flatMap(({ id, type, contentOf }) => {
    const content = contentOf(result, source);
    return content?.length ? [[id, URL.createObjectURL(new Blob([content], { type }))]] : [];
  }));
}

function checkHead({ problems, warnings }) {
  const amount = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;
  const head = element("div", "check-head");
  head.append(problems.length > 0 ? element("span", "check-badge is-problem", amount(problems.length, "problem"))
    : warnings.length > 0 ? element("span", "check-badge is-warn", amount(warnings.length, "warning"))
    : element("span", "check-badge", "All checks passed"));
  return head;
}

function partItem({ title, size, volume }) {
  const item = document.createElement("li");
  item.append(element("span", "check-part-name", title), element("span", "check-part-dims", [size, volume].filter(Boolean).join(" · ")));
  return item;
}

function connectTabs(selectView) {
  const tabs = [...document.querySelectorAll(".gen-tabs-row [role=tab]")];
  for (const [at, tab] of tabs.entries()) {
    tab.addEventListener("click", () => selectView(tab.dataset.view));
    tab.addEventListener("keydown", (event) => {
      const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
      if (!step) return;
      event.preventDefault();
      const next = tabs[(at + step + tabs.length) % tabs.length];
      selectView(next.dataset.view);
      next.focus();
    });
  }
}

function selectView(view) {
  byId("results").dataset.view = view;
  for (const tab of document.querySelectorAll(".gen-tabs-row [role=tab]")) {
    const isShown = tab.dataset.view === view;
    tab.setAttribute("aria-selected", String(isShown));
    tab.tabIndex = isShown ? 0 : -1;
  }
}

/**
 * The results of a page that makes a model from a form: its build, 3D view, checks, code and downloads. The page has
 *
 * - `name`: the model
 * - `drawing`: the view with its drawing, which is the first one shown
 * - `blocked`: what the 3D view, the checks and the code say while the sizes do not work
 * - `staleLabel(kind, plan)`: names the last model that passed, when a newer one is `blocked` or `failed`
 * - `outcome(failure)`: the headline as `word`, `size`, `problems`, and maybe `notes`, `state` and `detail`. `failure` has
 *   the reasons why the last build failed, or is null
 * - `readChecks(summary, plan)`: the `problems`, `warnings`, `facts` and `parts` of a build
 * - `checkOrder`: which of `facts` and `parts` comes first
 * - `fileName(plan)`: without its ending
 * - `errorText(message)`: an error of the page or the network. A refused model comes back as a result
 * - `onRefused(problems, plan)`: after the checks of a build failed
 * - `onOpen(window)`: after the first model is in the 3D view
 * - `retry()`: starts the last build again
 */
export function createGenerator(page) {
  const viewer = createViewer(byId("model-view"), page.onOpen);
  const client = createModelClient({
    workerUrl: new URL("../demos/model-worker.js", import.meta.url),
    wasmUrl: new URL("../demos/feruscad_model.wasm.gz", import.meta.url).href,
    timeoutMs: BUILD_TIMEOUT_MS,
  });

  /* The build, as one of these states. Only `ready` has files to download
   *   blocked   the sizes have a problem, so there is nothing to build
   *   building  the shape or its checks are on the way
   *   ready     `checked` holds the files of the shape on screen
   *   failed    the shape was refused or could not be built
   */
  let build = { kind: "blocked" };
  /** The last build that passed, which returns to the 3D view when a newer one does not */
  let checked = null;
  let request = 0;
  let buildTimer = null;
  let progressTimer = null;

  function drawFit() {
    const { word, size, problems, notes = [], state = problems.length > 0 ? "blocked" : "fits", detail } =
      page.outcome(build.kind === "failed" ? build.messages : null);
    for (const place of ["fit", "dock"]) {
      byId(place).dataset.state = state;
      setText(byId(`${place}-word`), word);
      setText(byId(`${place}-size`), size);
    }
    if (detail) setText(byId(detail.id), detail.text);
    fillList(byId("fit-problems"), problems);
    if (byId("fit-notes")) fillList(byId("fit-notes"), notes);
  }

  function drawFiles() {
    for (const { id, ending } of FILES) {
      const link = byId(id);
      const url = build.kind === "ready" ? checked.files.get(id) : undefined;
      if (url) {
        link.href = url;
        link.download = `${page.fileName(checked.plan)}.${ending}`;
        link.removeAttribute("aria-disabled");
      } else {
        link.removeAttribute("href");
        link.removeAttribute("download");
        link.setAttribute("aria-disabled", "true");
      }
    }
  }

  function setProgress(isShown) {
    byId("build-progress").dataset.active = String(isShown);
    byId("results").dataset.busy = String(isShown);
  }

  function drawProgress() {
    if (build.kind !== "building") {
      clearTimeout(progressTimer);
      progressTimer = null;
      setProgress(false);
      byId("build-status").textContent = build.kind === "failed" ? "Update failed" : "";
    } else if (progressTimer === null) {
      // a quick update shows no sign of work at all
      progressTimer = setTimeout(() => {
        setProgress(true);
        byId("build-status").textContent = "Updating…";
        drawChecks();
      }, PROGRESS_DELAY_MS);
    }
  }

  function drawBuild() {
    const { kind, hasPreview } = build;
    drawFit();
    byId("results").dataset.build = kind;
    byId("results").setAttribute("aria-busy", String(kind === "building"));
    drawFiles();
    drawProgress();
    byId("retry").hidden = kind !== "failed";
    byId("build-status").dataset.state = kind === "failed" ? "error" : "idle";

    const isStale = (kind === "blocked" || kind === "failed") && checked !== null;
    byId("model-stale").hidden = !isStale;
    if (isStale) byId("model-stale").textContent = page.staleLabel(kind, checked.plan);
    byId("model-empty").hidden = checked !== null || hasPreview === true;
    byId("model-empty").textContent = {
      blocked: page.blocked.view,
      building: "Building the 3D view…",
      failed: "The 3D view could not be built.",
    }[kind] ?? "";
  }

  /** What to say about the checks, or null while they run or cannot */
  function foundChecks() {
    if (build.kind === "failed") return { problems: build.messages, warnings: [], facts: [], parts: [] };
    // a quick update leaves the last checks in place until the new ones replace them
    const isOwn = build.kind === "ready" || (build.kind === "building" && byId("results").dataset.busy !== "true");
    return isOwn && checked ? page.readChecks(checked.summary, checked.plan) : null;
  }

  function drawChecks() {
    const found = foundChecks();
    const log = build.kind === "failed" ? build.log : checked?.summary.check_text;
    const hasIssues = found !== null && found.problems.length + found.warnings.length > 0;
    if (hasIssues) byId("checks-tab").dataset.alert = "true";
    else delete byId("checks-tab").dataset.alert;
    byId("check-details").hidden = !found || !log;
    byId("check-log").textContent = (log ?? "").replace(/^ok, checked in .*$/gm, "ok");
    if (!found) {
      byId("checks").replaceChildren(element("p", "check-loading", build.kind === "blocked" ? page.blocked.checks : "Checking…"));
      return;
    }
    const lists = {
      facts: () => list("check-facts", listItems(found.facts)),
      parts: () => list("check-parts", found.parts.map(partItem)),
    };
    byId("checks").replaceChildren(
      checkHead(found),
      ...(hasIssues ? [list("check-issues", [...listItems(found.problems), ...listItems(found.warnings, "is-warn")])] : []),
      ...page.checkOrder.filter((kind) => found[kind].length > 0).map((kind) => lists[kind]()),
    );
  }

  function enter(next) {
    build = next;
    drawBuild();
    drawChecks();
  }

  function restoreChecked() {
    if (build.hasPreview && checked) viewer.show(checked.viewerHtml, { isChecked: true });
    else if (build.hasPreview) byId("model-view").dataset.empty = "true";
  }

  function accept(result, design, viewerHtml) {
    checked?.files.forEach((url) => URL.revokeObjectURL(url));
    checked = { ...design, viewerHtml, files: filesOf(result, design.source), summary: result.summary };
    viewer.accept();
    enter({ kind: "ready" });
  }

  function fail(messages, log) {
    restoreChecked();
    enter({ kind: "failed", messages, log });
  }

  async function run(design) {
    const own = request;
    let viewerHtml = "";
    try {
      const result = await client.rebuild({
        name: page.name,
        source: design.source,
        bedMm: design.bedMm,
        includeStep: byId("get-step") !== null,
        onPreview: (preview) => {
          if (own !== request) return;
          viewerHtml = preview.viewerHtml;
          viewer.show(viewerHtml, { isChecked: false });
          build = { kind: "building", hasPreview: true };
          drawBuild();
        },
      });
      if (own !== request) return;
      if (result.ok) {
        accept(result, design, viewerHtml);
        return;
      }
      const { problems } = page.readChecks(result.summary, design.plan);
      page.onRefused?.(problems, design.plan);
      fail(problems, result.summary.check_text);
    } catch (error) {
      if (error instanceof SupersededError || own !== request) return;
      fail([page.errorText(error instanceof Error ? error.message : "")], "");
    }
  }

  /** Builds a design of a `plan`, its `source` and the sides of the printer in `bedMm`, or takes back the files of the same one. Null when the sizes do not work */
  function start(design) {
    clearTimeout(buildTimer);
    request += 1;
    client.cancelPending();
    restoreChecked();
    if (!design) {
      byId("code").textContent = `// ${page.blocked.code}`;
      byId("copy-code").hidden = true;
      enter({ kind: "blocked" });
      return;
    }
    drawCode(design.source);
    if (checked?.source === design.source && String(checked.bedMm) === String(design.bedMm)) {
      // the plan has sizes that only the checks name
      checked = { ...checked, plan: design.plan };
      enter({ kind: "ready" });
      return;
    }
    build = { kind: "building", hasPreview: false };
    drawBuild();
    buildTimer = setTimeout(() => void run(design), BUILD_DELAY_MS);
  }

  const showDrawing = () => selectView(page.drawing);
  connectTabs(selectView);
  connectDock(showDrawing);
  showDrawing();
  copyOnPress(byId("copy-code"), byId("code"));
  copyOnPress(byId("copy-prompt"), byId("prompt"));
  byId("retry").addEventListener("click", page.retry);
  for (const { id } of FILES) {
    byId(id).addEventListener("click", (event) => {
      if (byId(id).getAttribute("aria-disabled") === "true") event.preventDefault();
    });
  }
  return { start };
}
