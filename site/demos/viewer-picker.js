(function () {
  "use strict";

  const STORAGE_KEY = "feruscad:showcase-selection";
  const CHANNEL_NAME = "feruscad:showcase";
  const DEFAULT_GROUPS = [
    {
      label: "Featured models",
      items: [
        { slug: "drawer-organizer", title: "Drawer organizer" },
        { slug: "cable-organizer", title: "Cable organizer" },
        { slug: "battery-tray", title: "Battery tray" },
        { slug: "plant-pot", title: "Plant pot & tray" },
      ],
    },
    {
      label: "More examples",
      items: [
        { slug: "phone-stand", title: "Adjustable phone stand" },
        { slug: "sensor-enclosure", title: "Snap enclosure" },
        { slug: "planetary-gearbox", title: "Planetary gearbox" },
        { slug: "wall-bracket", title: "Wall bracket" },
        { slug: "barrel-hinge", title: "Barrel hinge" },
        { slug: "spur-gears", title: "Spur gears" },
      ],
    },
  ];

  const TITLE_BY_SLUG = new Map();
  for (const group of DEFAULT_GROUPS) {
    for (const item of group.items) {
      TITLE_BY_SLUG.set(item.slug, item.title);
    }
  }

  function isKnownSlug(slug) {
    return typeof slug === "string" && TITLE_BY_SLUG.has(slug);
  }

  function readSyncedSelection() {
    try {
      const raw = window.localStorage.getItem(STORAGE_KEY);
      if (!raw) return null;
      const parsed = JSON.parse(raw);
      if (!parsed || !isKnownSlug(parsed.slug)) return null;
      const seq = Number(parsed.seq);
      const ts = Number(parsed.ts);
      if (!Number.isFinite(seq) || seq <= 0 || !Number.isFinite(ts)) return null;
      return { slug: parsed.slug, seq, ts };
    } catch {
      return null;
    }
  }

  function publishSelection(slug) {
    if (!isKnownSlug(slug)) return null;
    const prev = readSyncedSelection();
    const record = {
      slug,
      seq: (prev ? prev.seq : 0) + 1,
      ts: Date.now(),
    };
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(record));
    } catch {
      // private browsing or storage disabled
    }
    try {
      if (typeof window.BroadcastChannel === "function") {
        const channel = new window.BroadcastChannel(CHANNEL_NAME);
        channel.postMessage({ type: "select", ...record });
        channel.close();
      }
    } catch {
      // BroadcastChannel unavailable
    }
    return record;
  }

  function detectSlug(doc, win) {
    const meta = doc.querySelector('meta[name="feruscad-demo"]')?.getAttribute("content")?.trim();
    if (isKnownSlug(meta)) return meta;

    const match = (win.location?.pathname || "").match(/\/demos\/([^/]+)\/viewer(?:\.html)?\/?$/);
    if (match && isKnownSlug(match[1])) return match[1];

    const rawTitle = doc.getElementById("title")?.textContent?.trim();
    if (isKnownSlug(rawTitle)) return rawTitle;

    return null;
  }

  function resolveViewerUrl(doc, win, nextSlug) {
    const metaBase = doc.querySelector('meta[name="feruscad-demos-base"]')?.getAttribute("content")?.trim();
    if (metaBase) {
      return new URL(`${nextSlug}/viewer.html`, metaBase).href;
    }
    if (win.location?.protocol === "blob:") {
      return new URL(`/demos/${nextSlug}/viewer.html`, win.location.origin).href;
    }
    const leaf = /\/viewer\/?$/.test(win.location?.pathname || "") ? "viewer" : "viewer.html";
    return new URL(`../${nextSlug}/${leaf}`, win.location.href).href;
  }

  function ensurePickerStyles(doc) {
    if (doc.getElementById("fcad-model-picker-style")) return;
    const style = doc.createElement("style");
    style.id = "fcad-model-picker-style";
    style.textContent = `
      .title-card.has-picker {
        padding: 4px 8px;
        align-items: center;
      }
      .title-card.has-picker #title {
        display: none;
      }
      .fcad-picker-wrap {
        position: relative;
        display: inline-flex;
        align-items: center;
        flex: 0 1 auto;
        min-width: 0;
        max-width: 100%;
      }
      .title-card.has-picker .dims {
        flex: 0 0 auto;
      }
      .fcad-model-select {
        appearance: none;
        -webkit-appearance: none;
        border: 0;
        border-radius: 6px;
        background: transparent;
        color: var(--text);
        font: 600 14px/1.3 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
        letter-spacing: -0.01em;
        padding: 2px 24px 2px 4px;
        margin: 0;
        min-width: 0;
        max-width: 230px;
        width: auto;
        cursor: pointer;
        text-overflow: ellipsis;
        overflow: hidden;
        white-space: nowrap;
        touch-action: manipulation;
      }
      .fcad-model-select:hover {
        background: var(--surface-hover);
      }
      .fcad-model-select:focus-visible {
        outline: 2px solid var(--accent);
        outline-offset: 2px;
      }
      .fcad-model-select option,
      .fcad-model-select optgroup {
        background: var(--surface-solid);
        color: var(--text);
      }
      .fcad-picker-chevron {
        position: absolute;
        right: 4px;
        width: 13px;
        height: 13px;
        pointer-events: none;
        color: var(--text);
        opacity: 0.72;
        flex: none;
      }
      @media (max-width: 639px) {
        .title-card.has-picker {
          padding: 3px 6px;
        }
        .fcad-model-select {
          font-size: 16px;
          line-height: 1.25;
          padding: 3px 22px 3px 4px;
          max-width: 100%;
        }
        .seg {
          flex-wrap: nowrap;
          padding: 2px;
        }
        .seg button {
          padding: 3px 7px;
          font-size: 11.5px;
        }
        .top-right button {
          padding: 3px 5px;
          font-size: 11px;
        }
      }
      @media (min-width: 320px) and (max-width: 420px) and (max-height: 380px) {
        .hud.top-left {
          flex-direction: column;
          align-items: flex-start;
          right: 8px !important;
        }
        .hud.top-right { top: 40px; }
        .controls .play input[type="range"] { flex-basis: 76px; }
        .controls .play select { max-width: 94px; }
      }
      @media (max-height: 380px) {
        .hud.top-left {
          left: 8px;
          gap: 5px;
        }
        .hud.top-right {
          right: 8px;
        }
        .title-card.has-picker {
          padding: 2px 6px;
        }
      }
    `;
    doc.head.append(style);
  }

  function mount(doc, options = {}) {
    if (!doc || !doc.body) return null;
    const win = doc.defaultView || window;
    const titleCard = doc.querySelector(".hud.top-left .title-card");
    const titleEl = doc.getElementById("title");
    if (!titleCard || !titleEl) return null;

    const groups = Array.isArray(options.groups) && options.groups.length > 0
      ? options.groups
      : DEFAULT_GROUPS;
    const currentSlug = options.currentSlug || detectSlug(doc, win);

    ensurePickerStyles(doc);

    let picker = doc.getElementById("fcad-model-select");
    if (!picker) {
      const wrap = doc.createElement("span");
      wrap.className = "fcad-picker-wrap";

      picker = doc.createElement("select");
      picker.id = "fcad-model-select";
      picker.className = "fcad-model-select";
      picker.setAttribute("aria-label", "Choose model");
      picker.autocomplete = "off";

      for (const group of groups) {
        const optgroup = doc.createElement("optgroup");
        optgroup.label = group.label;
        for (const item of group.items) {
          const option = doc.createElement("option");
          option.value = item.slug;
          option.textContent = item.title;
          optgroup.append(option);
        }
        picker.append(optgroup);
      }

      const chevron = doc.createElementNS("http://www.w3.org/2000/svg", "svg");
      chevron.setAttribute("class", "fcad-picker-chevron");
      chevron.setAttribute("viewBox", "0 0 12 12");
      chevron.setAttribute("aria-hidden", "true");
      const path = doc.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("d", "M2.5 4.25 6 7.75l3.5-3.5");
      path.setAttribute("fill", "none");
      path.setAttribute("stroke", "currentColor");
      path.setAttribute("stroke-width", "1.75");
      path.setAttribute("stroke-linecap", "round");
      path.setAttribute("stroke-linejoin", "round");
      chevron.append(path);

      wrap.append(picker, chevron);
      titleCard.insertBefore(wrap, titleEl);
      titleCard.classList.add("has-picker");
    }

    if (currentSlug && [...picker.options].some((opt) => opt.value === currentSlug)) {
      picker.value = currentSlug;
    }

    if (typeof options.onSelect === "function") {
      picker._fcadOnSelect = options.onSelect;
    }
    if (!picker.dataset.fcadPickerBound) {
      picker.dataset.fcadPickerBound = "1";
      picker.addEventListener("change", () => {
        const handler = picker._fcadOnSelect;
        if (typeof handler === "function") handler(picker.value);
      });
    }

    const topLeft = doc.querySelector(".hud.top-left");
    const topRight = doc.querySelector(".hud.top-right");
    const syncTopBounds = () => {
      if (!topLeft || !topRight) return;
      const rightRect = topRight.getBoundingClientRect();
      if (rightRect.width > 0) {
        const pad = doc.documentElement.clientHeight <= 380 ? 14 : 20;
        topLeft.style.right = `${Math.ceil(rightRect.width) + pad}px`;
      }
    };
    syncTopBounds();
    if (topRight && !topRight.dataset.fcadBoundsObserved) {
      topRight.dataset.fcadBoundsObserved = "1";
      if (typeof win.ResizeObserver === "function") {
        new win.ResizeObserver(syncTopBounds).observe(topRight);
      }
      win.addEventListener("resize", syncTopBounds);
    }

    return picker;
  }

  function isEmbeddedShowcase() {
    if (window.parent === window) return false;
    try {
      return Boolean(window.parent.FERUSCAD_SHOWCASE || window.parent.document?.getElementById("demo-view"));
    } catch {
      return false;
    }
  }

  function bootStandalone() {
    if (isEmbeddedShowcase()) return;
    const slug = detectSlug(document, window);
    if (!slug) return;
    const friendly = TITLE_BY_SLUG.get(slug);
    if (friendly) {
      document.title = `${friendly} · FerusCAD`;
    }
    mount(document, {
      groups: DEFAULT_GROUPS,
      currentSlug: slug,
      onSelect: (nextSlug) => {
        if (!isKnownSlug(nextSlug) || nextSlug === slug) return;
        publishSelection(nextSlug);
        const nextUrl = resolveViewerUrl(document, window, nextSlug);
        window.location.replace(nextUrl);
      },
    });
  }

  window.FERUSCAD_VIEWER_PICKER = {
    STORAGE_KEY,
    CHANNEL_NAME,
    DEFAULT_GROUPS,
    TITLE_BY_SLUG,
    isKnownSlug,
    readSyncedSelection,
    publishSelection,
    mount,
  };

  if (document.getElementById("title") && document.querySelector(".hud.top-left .title-card")) {
    bootStandalone();
  } else if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", bootStandalone, { once: true });
  }
})();
