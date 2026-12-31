const root = document.documentElement;
const prefersDark = window.matchMedia("(prefers-color-scheme: dark)");

function currentSkin() {
  return root.dataset.skin ?? (prefersDark.matches ? "midnight" : "daylight");
}

const themeColors = [...document.querySelectorAll('meta[name="theme-color"]')].map((meta) => [meta, meta.content]);

function syncThemeColor() {
  const color = getComputedStyle(root).getPropertyValue("--color-app").trim();
  for (const [meta, base] of themeColors) meta.content = root.dataset.skin === undefined ? base : color;
}

function renderSkinToggle(button) {
  const skin = currentSkin();
  const label = skin === "midnight" ? "Use light appearance" : "Use dark appearance";
  button.dataset.current = skin;
  button.setAttribute("aria-label", label);
  button.title = label;
  syncThemeColor();
}

for (const button of document.querySelectorAll("[data-skin-toggle]")) {
  renderSkinToggle(button);
  prefersDark.addEventListener("change", () => renderSkinToggle(button));
  button.addEventListener("click", () => {
    const next = currentSkin() === "midnight" ? "daylight" : "midnight";
    root.dataset.skin = next;
    try {
      localStorage.setItem("soguem-skin", next);
    } catch {}
    renderSkinToggle(button);
  });
}

for (const button of document.querySelectorAll("[data-copy]")) {
  const status = button.closest(".code")?.querySelector("[data-copy-status]");
  let timer;
  button.addEventListener("click", async () => {
    const source = document.getElementById(button.dataset.copy);
    if (source === null) return;
    try {
      await navigator.clipboard.writeText(source.textContent.trim() + "\n");
      button.dataset.copied = "";
      if (status) status.textContent = "Commands copied.";
    } catch {
      if (status) status.textContent = "Could not copy. Select the commands and copy them by hand.";
    }
    clearTimeout(timer);
    timer = setTimeout(() => {
      delete button.dataset.copied;
      if (status) status.textContent = "";
    }, 1600);
  });
}
