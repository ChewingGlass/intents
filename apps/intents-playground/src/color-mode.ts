/// Keeps `data-mode` on the root in step with the viewer's choice, as the wallet does. The viewer
/// sets `data-theme` for an explicit choice, and nothing for "system". The design system reads
/// `data-mode`.
export function followColorMode(): void {
  const root = document.documentElement;
  const darkQuery = matchMedia("(prefers-color-scheme: dark)");

  const syncMode = () => {
    const chosen = root.getAttribute("data-theme");
    root.dataset.mode =
      chosen === "dark" || chosen === "light" ? chosen : darkQuery.matches ? "dark" : "light";
  };

  syncMode();
  darkQuery.addEventListener("change", syncMode);
  new MutationObserver(syncMode).observe(root, {
    attributes: true,
    attributeFilter: ["data-theme"],
  });
  root.dataset.icon = "line";
}
