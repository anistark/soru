// The search palette: every docs page and every command of the web terminal, from
// /search.json. Every term must appear; titles beat headings beat body text.
import { $, base, escapeHtml } from "./dom.ts";

type Heading = { level: number; id: string; text: string };
type Doc = { url: string; title: string; section: string; headings: Heading[]; text: string };
type Hit = { url: string; title: string; where: string; snippet: string; score: number };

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

function mark(text: string, terms: string[]): string {
  let html = escapeHtml(text);
  for (const term of terms) {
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
          // A heading's link: the entry's url up to its #, then the heading's id.
          url: `${doc.url.split("#")[0]}#${h.id}`,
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

export function openSearch(): void {
  if (!dialog || dialog.open) return;
  dialog.showModal();
  input?.select();
  void update();
}

/** Go to a result. A link into the page you're on doesn't reload it, so close the palette. */
function follow(url: string): void {
  dialog?.close();
  location.href = url;
}

dialog?.addEventListener("click", (e) => {
  const link = (e.target as Element).closest("a");
  if (e.target === dialog) dialog.close();
  else if (link) {
    e.preventDefault();
    follow(link.href);
  }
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
    if (hit) follow(`${base}${hit.url}`);
  }
});
