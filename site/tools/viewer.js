/**
 * Shows models in a viewer page inside of an iframe. A rebuilt model takes the place of the last one in the same page.
 * Where that cannot be, a new page opens, and the iframe holds the view for it in `data-fcad-view`. See `site/README.md`.
 * `onOpen` gets the window of the first page that opens
 */
export function createViewer(frame, onOpen) {
  let url = null;
  let isUnchecked = false;
  let leaving = null;
  let isOpened = false;

  function holdView() {
    const own = leaving?.page.defaultView?.fcadViewer?.view(leaving.isUnchecked);
    if (own) frame.dataset.fcadView = own;
  }

  function show(html, { isChecked }) {
    delete frame.dataset.empty;
    if (url && !leaving && frame.contentWindow.fcadViewer?.updateHtml?.(html, isUnchecked)) {
      isUnchecked = !isChecked;
      return;
    }
    const page = frame.contentDocument;
    if (url && page && page !== leaving?.page) {
      leaving = { page, isUnchecked };
      holdView();
      // somebody can still turn the old page while the new one loads
      page.defaultView.addEventListener("pagehide", () => {
        if (leaving?.page === page) holdView();
      }, { once: true });
    }
    const last = url;
    url = URL.createObjectURL(new Blob([compact(html)], { type: "text/html;charset=utf-8" }));
    isUnchecked = !isChecked;
    frame.contentWindow.location.replace(url);
    if (last) URL.revokeObjectURL(last);
  }

  function hide() {
    frame.dataset.empty = "true";
  }

  hide();
  frame.addEventListener("load", () => {
    if (!url) return;
    if (frame.contentDocument !== leaving?.page) leaving = null;
    const legend = frame.contentDocument?.getElementById("legend");
    if (legend && !legend.classList.contains("collapsed")) frame.contentDocument.getElementById("btnLegend")?.click();
    if (!isOpened && frame.contentWindow.fcadViewer) {
      isOpened = true;
      onOpen?.(frame.contentWindow);
    }
  });
  keepPageScroll(frame);
  return { show, hide, accept: () => { isUnchecked = false; } };
}

/** The page around the viewer already names the model */
const compact = (html) => html.replace("</head>", "<style>.title-card { display: none; }</style></head>");

/** Lets a wheel or a finger scroll the page until somebody uses the viewer on purpose */
function keepPageScroll(frame) {
  if (matchMedia("(hover: none)").matches) {
    const shield = document.createElement("button");
    shield.type = "button";
    shield.className = "shield";
    const words = document.createElement("span");
    words.textContent = "Tap to rotate";
    shield.append(words);
    // the first press also works the control under it, and a press on a control beside the shield opens it as well
    shield.addEventListener("click", (event) => {
      const box = frame.getBoundingClientRect();
      shield.hidden = true;
      frame.contentWindow.fcadViewer?.tap?.(event.clientX - box.left, event.clientY - box.top);
    });
    frame.addEventListener("load", () => {
      frame.contentWindow.addEventListener("click", () => { shield.hidden = true; }, true);
    });
    frame.after(shield);
    new IntersectionObserver(([seen]) => { if (!seen.isIntersecting) shield.hidden = false; }).observe(frame);
    return;
  }
  let isInside = false;
  frame.addEventListener("load", () => {
    const view = frame.contentWindow;
    isInside = false;
    view.addEventListener("pointerdown", () => { isInside = true; }, true);
    view.addEventListener("wheel", (event) => {
      if (!isInside && !event.ctrlKey) event.stopImmediatePropagation();
    }, { capture: true, passive: true });
  });
  frame.addEventListener("mouseleave", () => { isInside = false; });
}
