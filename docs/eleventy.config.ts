// Eleventy config for the soru docs: markdown with heading anchors, terminal-session code
// blocks, the docs collection in navigation order, and the filters the layouts use.
import { HtmlBasePlugin } from "@11ty/eleventy";
import syntaxHighlight from "@11ty/eleventy-plugin-syntaxhighlight";
import markdownIt from "markdown-it";
import anchor from "markdown-it-anchor";

import { sections } from "./src/_data/sections.ts";

type Page = {
  url: string;
  fileSlug: string;
  data: { title: string; section: string; order: number; nav?: string };
  templateContent?: string;
};

const slugify = (s: string) =>
  s
    .toLowerCase()
    .replace(/<[^>]+>/g, "")
    .replace(/[`'"]/g, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");

const escape = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** A ```console block: `$ ` lines are commands, the rest is output. */
function terminal(code: string): string {
  const commands: string[] = [];
  const lines = code.replace(/\n$/, "").split("\n").map((line) => {
    if (line.startsWith("$ ")) {
      commands.push(line.slice(2));
      return `<span class="cmd"><span class="prompt" aria-hidden="true">$ </span>${escape(line.slice(2))}</span>`;
    }
    if (line.startsWith("# ")) return `<span class="comment">${escape(line)}</span>`;
    if (/^(soru: )?(warning|hint|error):/.test(line) || /^hint: /.test(line)) {
      return `<span class="note">${escape(line)}</span>`;
    }
    return `<span class="out">${escape(line)}</span>`;
  });
  const data = escape(JSON.stringify(commands.join("\n")));
  return `<pre class="terminal" data-lang="shell" data-copy=${data}><code>${lines.join("\n")}</code></pre>\n`;
}

/** A pixel icon: the cells of an n×n grid where `on(x, y)` holds, as one crisp SVG path. */
function pixels(n: number, on: (x: number, y: number) => boolean): string {
  let d = "";
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      if (on(x + 0.5, y + 0.5)) d += `M${x} ${y}h1v1h-1z`;
    }
  }
  return `<svg class="icon" viewBox="0 0 ${n} ${n}" width="16" height="16" aria-hidden="true" shape-rendering="crispEdges"><path fill="currentColor" d="${d}"/></svg>`;
}

const dist = (x: number, y: number, cx: number, cy: number) => Math.hypot(x - cx, y - cy);

const icons: Record<string, string> = {
  // a detective's lens: a ring, a glint, and a thick handle
  search: pixels(14, (x, y) => {
    const r = dist(x, y, 5.5, 5.5);
    const ring = r >= 3.4 && r <= 4.9;
    const glint = (Math.floor(x) === 3 && Math.floor(y) === 4) || (Math.floor(x) === 4 && Math.floor(y) === 3);
    const handle = x > 8 && y > 8 && Math.abs(x - y) <= 1.6 && x < 13.5 && y < 13.5;
    return ring || glint || handle;
  }),
  // a crescent moon (dark theme)
  moon: pixels(14, (x, y) => dist(x, y, 7, 7) <= 5.6 && dist(x, y, 9.6, 4.6) > 4.6),
  // a sun with eight rays (light theme)
  sun: pixels(14, (x, y) => {
    const r = dist(x, y, 7, 7);
    if (r <= 2.9) return true;
    if (r < 4.5 || r > 6.6) return false;
    const a = (Math.atan2(y - 7, x - 7) * 180) / Math.PI + 360;
    return a % 45 < 9 || a % 45 > 36;
  }),
  // the GitHub mark (Octicons mark-github, MIT), unmodified as GitHub's brand rules ask
  github:
    '<svg class="icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/></svg>',
};

export default function (config: any) {
  config.addShortcode("icon", (name: string) => icons[name] ?? "");

  config.addPlugin(HtmlBasePlugin);
  config.addPlugin(syntaxHighlight, { preAttributes: { tabindex: 0 } });

  const md = markdownIt({ html: true, linkify: true }).use(anchor, {
    slugify,
    level: [2, 3],
    permalink: anchor.permalink.linkInsideHeader({
      symbol: "#",
      placement: "after",
      class: "anchor",
      ariaHidden: true,
    }),
  });
  config.setLibrary("md", md);
  config.amendLibrary("md", (lib: typeof md) => {
    const fence = lib.renderer.rules.fence!;
    lib.renderer.rules.fence = (tokens, idx, options, env, self) => {
      const token = tokens[idx];
      if (token.info.trim() === "console") return terminal(token.content);
      return fence(tokens, idx, options, env, self);
    };
    // External links open in a new tab.
    const link = lib.renderer.rules.link_open ?? ((t, i, o, _e, s) => s.renderToken(t, i, o));
    lib.renderer.rules.link_open = (tokens, idx, options, env, self) => {
      const href = String(tokens[idx].attrGet("href") ?? "");
      if (/^https?:\/\//.test(href)) {
        tokens[idx].attrSet("target", "_blank");
        tokens[idx].attrSet("rel", "noopener");
      }
      return link(tokens, idx, options, env, self);
    };
  });

  config.addFilter("md", (text: string) => md.render(text ?? ""));

  config.addDataExtension("ts", {
    parser: async (path: string) => (await import(path)).default,
    read: false,
  });

  config.addPassthroughCopy({
    "../assets/logo/soru-icon-dark.svg": "assets/soru-dark.svg",
    "../assets/logo/soru-icon-light.svg": "assets/soru-light.svg",
    "../assets/logo/soru-favicon-dark.svg": "favicon.svg",
    "../assets/logo/soru-social.png": "assets/social.png",
    "src/fonts": "assets/fonts",
    "node_modules/@fontsource-variable/jetbrains-mono/files/jetbrains-mono-latin-wght-normal.woff2":
      "assets/fonts/jetbrains-mono-latin-wght-normal.woff2",
    "node_modules/@fontsource-variable/jetbrains-mono/files/jetbrains-mono-latin-wght-italic.woff2":
      "assets/fonts/jetbrains-mono-latin-wght-italic.woff2",
    "node_modules/@fontsource-variable/jetbrains-mono/files/jetbrains-mono-latin-ext-wght-normal.woff2":
      "assets/fonts/jetbrains-mono-latin-ext-wght-normal.woff2",
    "node_modules/@fontsource-variable/jetbrains-mono/files/jetbrains-mono-latin-ext-wght-italic.woff2":
      "assets/fonts/jetbrains-mono-latin-ext-wght-italic.woff2",
  });
  config.addWatchTarget("src/assets/");

  const order = (p: Page) =>
    sections.findIndex((s) => s.id === p.data.section) * 1000 + (p.data.order ?? 0);
  config.addCollection("docs", (api: any) =>
    (api.getFilteredByGlob("src/docs/**/*.{md,njk}") as Page[]).sort((a, b) => order(a) - order(b)),
  );

  /** h2 and h3 headings of rendered content: [{ level, id, text }]. */
  config.addFilter("toc", (html: string | undefined) => {
    const out: { level: number; id: string; text: string }[] = [];
    const re = /<h([23]) id="([^"]+)"[^>]*>([\s\S]*?)<\/h\1>/g;
    for (const m of (html ?? "").matchAll(re)) {
      const text = m[3]
        .replace(/<a class="anchor"[\s\S]*?<\/a>/g, "")
        .replace(/<[^>]+>/g, "")
        .replace(/&amp;/g, "&")
        .replace(/&lt;/g, "<")
        .replace(/&gt;/g, ">")
        .replace(/&quot;/g, '"')
        .replace(/&#39;/g, "'")
        .trim();
      out.push({ level: Number(m[1]), id: m[2], text });
    }
    return out;
  });

  /** The pages before and after `url` in navigation order. */
  config.addFilter("neighbours", (docs: Page[], url: string) => {
    const i = docs.findIndex((p) => p.url === url);
    return { prev: i > 0 ? docs[i - 1] : null, next: i >= 0 && i < docs.length - 1 ? docs[i + 1] : null };
  });

  /** Plain text for the search index. */
  config.addFilter("plain", (html: string | undefined) =>
    (html ?? "")
      .replace(/<a class="anchor"[\s\S]*?<\/a>/g, "")
      .replace(/<pre[\s\S]*?<\/pre>/g, " ")
      .replace(/<[^>]+>/g, " ")
      .replace(/&[a-z#0-9]+;/g, " ")
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, 6000),
  );

  /** `~/guides/push` for `/guides/push/`. */
  config.addFilter("shellPath", (url: string) => {
    const path = url.replace(/^\/|\/$/g, "");
    return path ? `~/${path}` : "~";
  });

  config.addFilter("inSection", (docs: Page[], id: string) =>
    docs.filter((p) => p.data.section === id),
  );

  config.addFilter("sectionTitle", (id: string) => sections.find((s) => s.id === id)?.title ?? id);

  return {
    dir: { input: "src", includes: "_includes", data: "_data", output: "_site" },
    markdownTemplateEngine: "njk",
    htmlTemplateEngine: "njk",
    pathPrefix: process.env.SORU_DOCS_PREFIX ?? "/",
  };
}
