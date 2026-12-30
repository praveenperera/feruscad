const dock = document.getElementById("dock");
const arrow = document.getElementById("dock-arrow");
const results = document.getElementById("results");

/** Makes the dock lead to the results, where `showDrawing` selects the view it names. The stylesheet alone places the dock */
export function connectDock(showDrawing) {
  dock.addEventListener("click", (event) => {
    event.preventDefault();
    showDrawing();
    results.scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
    if (!results.hasAttribute("tabindex")) results.tabIndex = -1;
    results.focus({ preventScroll: true });
  });
  // the arrow turns once the results reach the middle of the window, where they cover the dock
  new IntersectionObserver((entries) => {
    arrow.textContent = entries.at(-1).isIntersecting ? "↑" : "↓";
  }, { rootMargin: "100000px 0px -50% 0px" }).observe(results);
}
