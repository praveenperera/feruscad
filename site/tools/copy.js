const SHOWN_MS = 1600;

/** Copies the text of `source` when `button` is pressed. Without a clipboard, the text ends up selected for the reader to copy */
export function copyOnPress(button, source) {
  const { textContent: label } = button;
  let timer = null;
  button.addEventListener("click", async () => {
    clearTimeout(timer);
    try {
      await navigator.clipboard.writeText(source.textContent);
      button.textContent = "Copied";
    } catch {
      getSelection().selectAllChildren(source);
      button.textContent = "Selected";
    }
    timer = setTimeout(() => { button.textContent = label; }, SHOWN_MS);
  });
}
