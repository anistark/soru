// Dark and light. The first paint's theme is set inline in the page's head.
import { root } from "./dom.ts";

export function toggleTheme(): void {
  const next = root.dataset.theme === "light" ? "dark" : "light";
  root.dataset.theme = next;
  localStorage.setItem("soru-theme", next);
}
