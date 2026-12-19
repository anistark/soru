// The docs pages: the navigation drawer on narrow screens, heading links that copy, tables that scroll sideways,
// language labels on code blocks, and the "on this page" highlight.
import { $, $$ } from "./dom.ts";
import { copyText } from "./copy.ts";
import { refreshTip } from "./tip.ts";

const menuButton = $<HTMLButtonElement>('[data-action="menu"]');
const scrim = $(".scrim");

export const menuOpen = () => document.body.hasAttribute("data-nav-open");

export function setMenu(open: boolean): void {
  document.body.toggleAttribute("data-nav-open", open);
  menuButton?.setAttribute("aria-expanded", String(open));
  if (menuButton) {
    const label = open ? "Hide the docs tree" : "Show the docs tree";
    menuButton.dataset.tip = label;
    menuButton.setAttribute("aria-label", label);
    refreshTip(menuButton);
  }
  if (scrim) scrim.hidden = !open;
  if (open) $(".tree a.active, .tree a")?.focus();
  else if (document.activeElement?.closest(".sidebar")) menuButton?.focus();
}

/** The section in view, marked in "on this page". */
function followHeadings(): void {
  const links = new Map($$<HTMLAnchorElement>("[data-toc]").map((a) => [a.dataset.toc!, a]));
  if (!links.size) return;
  const visible = new Set<string>();
  const observer = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        if (e.isIntersecting) visible.add(e.target.id);
        else visible.delete(e.target.id);
      }
      const current = [...links.keys()].find((id) => visible.has(id));
      if (!current) return;
      for (const [id, a] of links) a.classList.toggle("current", id === current);
    },
    { rootMargin: "-10% 0px -70% 0px" },
  );
  for (const id of links.keys()) {
    const heading = document.getElementById(id);
    if (heading) observer.observe(heading);
  }
}

export function docs(): void {
  for (const table of $$(".prose table")) {
    const wrap = document.createElement("div");
    wrap.className = "table-wrap";
    table.replaceWith(wrap);
    wrap.append(table);
  }
  // Prism doesn't label its blocks: take the language from the class.
  for (const pre of $$(".prose pre[class*='language-']")) {
    const lang = /language-(\w+)/.exec(pre.className)?.[1];
    if (lang && !pre.dataset.lang) pre.dataset.lang = lang === "sh" ? "shell" : lang;
  }
  // A heading's link icon goes to the section and copies its address.
  for (const a of $$<HTMLAnchorElement>(".prose .anchor")) {
    a.addEventListener("click", () => void copyText(a, a.href, "Link copied"));
  }
  // Following a link in the drawer closes it (same-page anchors included).
  for (const a of $$(".sidebar a")) a.addEventListener("click", () => setMenu(false));
  followHeadings();
}
