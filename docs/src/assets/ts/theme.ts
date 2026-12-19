// Dark and light. The first paint's theme is set inline in the page's head.
import { $, root } from "./dom.ts";
import { refreshTip } from "./tip.ts";

/** The theme button says which theme it switches to. */
export function labelTheme(): void {
  const button = $<HTMLElement>('[data-action="theme"]');
  if (!button) return;
  const label = `Switch to the ${root.dataset.theme === "light" ? "dark" : "light"} theme`;
  button.dataset.tip = label;
  button.setAttribute("aria-label", label);
  refreshTip(button);
}

export function toggleTheme(): void {
  const next = root.dataset.theme === "light" ? "dark" : "light";
  root.dataset.theme = next;
  localStorage.setItem("soru-theme", next);
  labelTheme();
}
