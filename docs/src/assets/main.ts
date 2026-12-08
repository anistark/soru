// The docs site's behaviour: theme, navigation drawer, search palette, copy buttons, the
// "on this page" highlight and keyboard shortcuts. No framework, no dependencies.

type Heading = { level: number; id: string; text: string };
type Doc = { url: string; title: string; section: string; headings: Heading[]; text: string };
type Hit = { url: string; title: string; where: string; snippet: string; score: number };

const root = document.documentElement;
const base = (root.dataset.base ?? "/").replace(/\/$/, "");
const $ = <T extends Element>(sel: string, from: ParentNode = document) =>
  from.querySelector<T>(sel);
const $$ = <T extends Element>(sel: string, from: ParentNode = document) =>
  Array.from(from.querySelectorAll<T>(sel));

// ── theme ──────────────────────────────────────────────────────────────────
function toggleTheme(): void {
  const next = root.dataset.theme === "light" ? "dark" : "light";
  root.dataset.theme = next;
  localStorage.setItem("soru-theme", next);
}

// ── navigation drawer (narrow screens) ─────────────────────────────────────
const menuButton = $<HTMLButtonElement>('[data-action="menu"]');
const scrim = $<HTMLElement>(".scrim");

function setMenu(open: boolean): void {
  document.body.toggleAttribute("data-nav-open", open);
  menuButton?.setAttribute("aria-expanded", String(open));
  if (scrim) scrim.hidden = !open;
  if (open) $<HTMLAnchorElement>(".tree a.active, .tree a")?.focus();
}

// ── search ─────────────────────────────────────────────────────────────────
const dialog = $<HTMLDialogElement>("#search");
const input = dialog ? $<HTMLInputElement>("input", dialog) : null;
const results = dialog ? $<HTMLUListElement>("#search-results", dialog) : null;
let index: Doc[] | null = null;
let hits: Hit[] = [];
let selected = 0;

async function loadIndex(): Promise<Doc[]> {
  if (index) return index;
  const link = $<HTMLLinkElement>("#search-index");
  const response = await fetch(link?.href ?? `${base}/search.json`);
  index = (await response.json()) as Doc[];
  return index;
}

const escapeHtml = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

function mark(text: string, terms: string[]): string {
  let html = escapeHtml(text);
  for (const term of terms) {
    if (!term) continue;
    const re = new RegExp(`(${term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")})`, "gi");
    html = html.replace(re, "<mark>$1</mark>");
  }
  return html;
}

function snippet(text: string, term: string): string {
  const at = text.toLowerCase().indexOf(term);
  if (at < 0) return text.slice(0, 140);
  const start = Math.max(0, at - 50);
  return (start > 0 ? "…" : "") + text.slice(start, at + 110);
}

/** Every term must appear; titles beat headings beat body text. */
function search(docs: Doc[], query: string): Hit[] {
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!terms.length) {
    return docs.map((d) => ({ url: d.url, title: d.title, where: d.section, snippet: "", score: 0 }));
  }
  const found: Hit[] = [];
  for (const doc of docs) {
    const title = doc.title.toLowerCase();
    const body = doc.text.toLowerCase();
    const all = `${title} ${doc.headings.map((h) => h.text.toLowerCase()).join(" ")} ${body}`;
    if (!terms.every((t) => all.includes(t))) continue;
    let score = 0;
    for (const t of terms) {
      if (title.includes(t)) score += title.startsWith(t) ? 30 : 20;
      score += Math.min(body.split(t).length - 1, 10);
    }
    found.push({ url: doc.url, title: doc.title, where: doc.section, snippet: snippet(doc.text, terms[0]), score });
    for (const h of doc.headings) {
      const text = h.text.toLowerCase();
      if (terms.every((t) => text.includes(t) || title.includes(t)) && terms.some((t) => text.includes(t))) {
        found.push({
          url: `${doc.url}#${h.id}`,
          title: h.text,
          where: `${doc.section}/${doc.title}`,
          snippet: "",
          score: score + 8,
        });
      }
    }
  }
  return found.sort((a, b) => b.score - a.score).slice(0, 40);
}

function render(query: string): void {
  if (!results) return;
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!hits.length) {
    results.innerHTML = `<li class="empty">no matches for "${escapeHtml(query)}"</li>`;
    return;
  }
  results.innerHTML = hits
    .map(
      (h, i) => `<li role="option" aria-selected="${i === selected}"><a href="${base}${h.url}">
        <span class="where">${escapeHtml(h.where)}/</span>${mark(h.title, terms)}
        ${h.snippet ? `<span class="snippet">${mark(h.snippet, terms)}</span>` : ""}</a></li>`,
    )
    .join("");
  results.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
}

async function update(): Promise<void> {
  const query = input?.value.trim() ?? "";
  hits = search(await loadIndex(), query);
  selected = 0;
  render(query);
}

function openSearch(): void {
  if (!dialog || dialog.open) return;
  setMenu(false);
  dialog.showModal();
  input?.select();
  void update();
}

dialog?.addEventListener("click", (e) => {
  if (e.target === dialog) dialog.close();
});
input?.addEventListener("input", () => void update());
input?.addEventListener("keydown", (e) => {
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    const step = e.key === "ArrowDown" ? 1 : -1;
    selected = (selected + step + hits.length) % Math.max(hits.length, 1);
    render(input.value.trim());
  } else if (e.key === "Enter") {
    e.preventDefault();
    const hit = hits[selected];
    if (hit) location.href = `${base}${hit.url}`;
  }
});

// ── tables: full width, scrolling sideways on narrow screens ────────────────
for (const table of $$<HTMLTableElement>(".prose table")) {
  const wrap = document.createElement("div");
  wrap.className = "table-wrap";
  table.replaceWith(wrap);
  wrap.append(table);
}

// ── copy buttons ───────────────────────────────────────────────────────────
for (const pre of $$<HTMLPreElement>(".prose pre")) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "copy";
  button.textContent = "copy";
  button.setAttribute("aria-label", "copy to the clipboard");
  button.addEventListener("click", async () => {
    const commands = pre.dataset.copy ? (JSON.parse(pre.dataset.copy) as string) : "";
    const text = commands || ($("code", pre)?.textContent ?? "");
    try {
      await navigator.clipboard.writeText(text.replace(/\n$/, ""));
      button.textContent = "copied";
      button.classList.add("done");
    } catch {
      button.textContent = "select + ⌘C";
    }
    setTimeout(() => {
      button.textContent = "copy";
      button.classList.remove("done");
    }, 1600);
  });
  pre.append(button);
}
// Prism doesn't label its blocks: take the language from the class.
for (const pre of $$<HTMLPreElement>(".prose pre[class*='language-']")) {
  const lang = /language-(\w+)/.exec(pre.className)?.[1];
  if (lang && !pre.dataset.lang) pre.dataset.lang = lang === "sh" ? "shell" : lang;
}

// ── on this page: highlight the section in view ────────────────────────────
const tocLinks = new Map($$<HTMLAnchorElement>("[data-toc]").map((a) => [a.dataset.toc!, a]));
if (tocLinks.size && "IntersectionObserver" in window) {
  const visible = new Set<string>();
  const order = [...tocLinks.keys()];
  const observer = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        if (e.isIntersecting) visible.add(e.target.id);
        else visible.delete(e.target.id);
      }
      const current = order.find((id) => visible.has(id));
      if (!current) return;
      for (const [id, a] of tocLinks) a.classList.toggle("current", id === current);
    },
    { rootMargin: "-10% 0px -70% 0px" },
  );
  for (const id of order) {
    const heading = document.getElementById(id);
    if (heading) observer.observe(heading);
  }
}

// ── actions and keys ───────────────────────────────────────────────────────
document.addEventListener("click", (e) => {
  const target = (e.target as Element).closest<HTMLElement>("[data-action]");
  switch (target?.dataset.action) {
    case "theme":
      toggleTheme();
      break;
    case "menu":
      setMenu(!document.body.hasAttribute("data-nav-open"));
      break;
    case "close-menu":
      setMenu(false);
      break;
    case "search":
      openSearch();
      break;
  }
});

const typing = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName));

document.addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    openSearch();
    return;
  }
  if (e.key === "Escape" && document.body.hasAttribute("data-nav-open")) {
    setMenu(false);
    menuButton?.focus();
    return;
  }
  if (typing(e.target) || e.metaKey || e.ctrlKey || e.altKey || dialog?.open) return;
  if (e.key === "/") {
    e.preventDefault();
    openSearch();
  } else if (e.key === "[" || e.key === "]") {
    const link = $<HTMLAnchorElement>(`[data-key="${e.key === "[" ? "prev" : "next"}"]`);
    if (link) location.href = link.href;
  }
});

// Close the drawer when a link in it is followed (same-page anchors included).
for (const a of $$<HTMLAnchorElement>(".sidebar a")) a.addEventListener("click", () => setMenu(false));
