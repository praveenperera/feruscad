const menu = document.querySelector(".tools-menu");
const trigger = menu.querySelector("summary");

function close() {
  menu.open = false;
}

document.addEventListener("pointerdown", (event) => {
  if (!menu.contains(event.target)) close();
});

menu.addEventListener("focusout", ({ relatedTarget }) => {
  if (relatedTarget && !menu.contains(relatedTarget)) close();
});

document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || !menu.open) return;
  close();
  trigger.focus();
});

// Back must not bring the page back with the menu still open
window.addEventListener("pagehide", close);
