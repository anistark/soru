// Small things on single pages: the landing page's typed window, and the 404's address.
import { $, $$, base, reducedMotion } from "./dom.ts";

/** Type the window's commands and print their output, line by line, when it scrolls into
 *  view (the motion is CSS: this sets when each line starts and how long a command is). */
export function typeDemo(): void {
  const code = $(".demo .terminal code");
  if (!code || reducedMotion) return;
  const seen = new IntersectionObserver(
    (entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      seen.disconnect();
      let at = 300;
      for (const line of $$(":scope > span", code)) {
        line.style.setProperty("--at", `${at}ms`);
        if (line.classList.contains("cmd")) {
          const length = line.textContent?.length ?? 0;
          line.style.setProperty("--n", String(length));
          at += length * 38 + 450;
        } else {
          at += 140;
        }
        line.classList.add("reveal");
      }
    },
    { threshold: 0.4 },
  );
  seen.observe(code);
}

const sections = /^(start|guides|automation|reference)\//;

/** Put the address that wasn't found into the 404's terminal. A page from before the docs
 *  moved under /docs/ gets a link to where it is now. */
export function lostPath(): void {
  const lost = $(".lost");
  if (!lost) return;
  const path = location.pathname.slice(base.length).replace(/^\/|\/$/g, "") || "nowhere";
  const walker = document.createTreeWalker(lost, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode;
    if (node.nodeValue?.includes("{path}")) node.nodeValue = node.nodeValue.replaceAll("{path}", path);
  }
  const moved = $<HTMLAnchorElement>("[data-moved]", lost);
  if (moved && sections.test(path)) {
    moved.href = `${base}/docs/${path}/`;
    moved.textContent = `/docs/${path}/`;
    moved.parentElement!.hidden = false;
  }
}
