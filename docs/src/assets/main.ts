// The site's behaviour, one module per part: no framework, no dependencies. This file starts
// them and handles what's on every page (the top bar's buttons and the global keys).
import { cli } from "./ts/cli.ts";
import { copyButtons } from "./ts/copy.ts";
import { depth } from "./ts/depth.ts";
import { docs, menuOpen, setMenu } from "./ts/docs.ts";
import { $, busy } from "./ts/dom.ts";
import { field } from "./ts/field.ts";
import { lostPath, typeDemo } from "./ts/pages.ts";
import { race } from "./ts/race.ts";
import { openSearch } from "./ts/search.ts";
import { story } from "./ts/story.ts";
import { labelTheme, toggleTheme } from "./ts/theme.ts";
import { tips } from "./ts/tip.ts";

tips();
labelTheme();
docs();
copyButtons();
field();
race();
story();
depth();
lostPath();
typeDemo();
cli();

function search(): void {
  setMenu(false);
  openSearch();
}

const actions: Record<string, () => void> = {
  theme: toggleTheme,
  menu: () => setMenu(!menuOpen()),
  "close-menu": () => setMenu(false),
  search,
};

document.addEventListener("click", (e) => {
  const target = (e.target as Element).closest<HTMLElement>("[data-action]");
  actions[target?.dataset.action ?? ""]?.();
});

document.addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    search();
  } else if (e.key === "Escape" && menuOpen()) {
    setMenu(false);
  } else if (busy(e)) {
    return;
  } else if (e.key === "/") {
    e.preventDefault();
    search();
  } else if (e.key === "[" || e.key === "]") {
    // Previous and next page in the docs.
    const link = $<HTMLAnchorElement>(`[data-key="${e.key === "[" ? "prev" : "next"}"]`);
    if (link) location.href = link.href;
  }
});
