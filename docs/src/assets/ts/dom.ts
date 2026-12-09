// Helpers every module uses.

export const root = document.documentElement;

/** The site's path prefix, without a trailing slash (`/soru` on GitHub Pages). */
export const base = (root.dataset.base ?? "/").replace(/\/$/, "");

export const $ = <T extends Element = HTMLElement>(sel: string, from: ParentNode = document) =>
  from.querySelector<T>(sel);

export const $$ = <T extends Element = HTMLElement>(sel: string, from: ParentNode = document) =>
  Array.from(from.querySelectorAll<T>(sel));

export const escapeHtml = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** Whether a key press belongs to a text field, a shortcut of the browser's, or a dialog. */
export const busy = (e: KeyboardEvent) =>
  e.metaKey ||
  e.ctrlKey ||
  e.altKey ||
  document.querySelector("dialog[open]") !== null ||
  (e.target instanceof HTMLElement &&
    (e.target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName)));

export const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)").matches;
