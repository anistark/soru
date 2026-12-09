// Eleventy config for the soru site: the landing page (/), the web terminal (/cli/), the docs
// (/docs/) and the 404 page. The work is in lib/: this file wires it up.
import { copyFileSync, mkdirSync } from "node:fs";

import { HtmlBasePlugin } from "@11ty/eleventy";
import syntaxHighlight from "@11ty/eleventy-plugin-syntaxhighlight";

import { bullseye } from "./lib/bullseye.ts";
import * as cli from "./lib/cli.ts";
import { plain } from "./lib/html.ts";
import { icons } from "./lib/icons.ts";
import { logo as heroLogo } from "./lib/logo.ts";
import { markdown } from "./lib/markdown.ts";
import { command, terminal, terminalWindow } from "./lib/terminal.ts";
import { sections } from "./src/_data/sections.ts";

type Page = {
  url: string;
  fileSlug: string;
  data: { title: string; section: string; order: number; nav?: string };
};

const fonts = "node_modules/@fontsource-variable/jetbrains-mono/files";
const logo = {
  "soru-icon-dark.svg": "assets/soru-dark.svg",
  "soru-icon-light.svg": "assets/soru-light.svg",
  "soru-favicon-dark.svg": "favicon.svg",
  "soru-social.png": "assets/social.png",
};

export default function (config: any) {
  config.addPlugin(HtmlBasePlugin);
  config.addPlugin(syntaxHighlight, { preAttributes: { tabindex: 0 } });

  const md = markdown();
  config.setLibrary("md", md);
  config.addDataExtension("ts", {
    parser: async (path: string) => (await import(path)).default,
    read: false,
  });

  // The logo lives in the repository's assets/, outside docs/. It's copied by hand: as a
  // passthrough its `..` path makes Eleventy's watcher report every change relative to the
  // repository root, and rebuild pages from stale templates.
  config.on("eleventy.before", ({ dir }: { dir: { output: string } }) => {
    mkdirSync(`${dir.output}/assets`, { recursive: true });
    for (const [from, to] of Object.entries(logo)) copyFileSync(`../assets/logo/${from}`, `${dir.output}/${to}`);
  });
  config.addPassthroughCopy({
    "src/fonts": "assets/fonts",
    ...Object.fromEntries(
      ["latin-wght-normal", "latin-wght-italic", "latin-ext-wght-normal", "latin-ext-wght-italic"].map(
        (face) => [`${fonts}/jetbrains-mono-${face}.woff2`, `assets/fonts/jetbrains-mono-${face}.woff2`],
      ),
    ),
  });
  config.addWatchTarget("src/assets/");
  config.addWatchTarget("lib/");

  // The docs pages, in navigation order.
  const order = (p: Page) =>
    sections.findIndex((s) => s.id === p.data.section) * 1000 + (p.data.order ?? 0);
  config.addCollection("docs", (api: any) =>
    (api.getFilteredByGlob("src/docs/*/*.{md,njk}") as Page[]).sort((a, b) => order(a) - order(b)),
  );

  config.addShortcode("icon", (name: string) => icons[name] ?? "");
  // `{% window "~/site" %}{% terminal %}$ soru push{% endterminal %}{% endwindow %}`
  config.addPairedShortcode("terminal", (code: string) => terminal(code.trim()));
  config.addPairedShortcode("window", terminalWindow);
  config.addShortcode("command", command);
  config.addShortcode("bullseye", bullseye);
  config.addShortcode("logo", heroLogo);
  config.addFilter("thousands", (n: number) => n.toLocaleString("en"));
  config.addFilter("terminal", (code: string, attrs?: string) => terminal(code, attrs));
  config.addFilter("md", (text: string) => md.render(text ?? ""));
  /** One line of text with `code` in it. Angle brackets stay text: `<remote>` isn't a tag. */
  config.addFilter("inline", (text: string) =>
    md.renderInline((text ?? "").replace(/</g, "&lt;").replace(/>/g, "&gt;")),
  );

  /** h2 and h3 headings of rendered content: [{ level, id, text }]. */
  config.addFilter("toc", (html: string | undefined) =>
    [...(html ?? "").matchAll(/<h([23]) id="([^"]+)"[^>]*>([\s\S]*?)<\/h\1>/g)].map((m) => ({
      level: Number(m[1]),
      id: m[2],
      text: plain(m[3]),
    })),
  );

  /** Plain text for the search index. */
  config.addFilter("plain", (html: string | undefined) =>
    plain((html ?? "").replace(/<pre[\s\S]*?<\/pre>/g, " ")).slice(0, 6000),
  );

  /** The pages before and after `url` in navigation order. */
  config.addFilter("neighbours", (docs: Page[], url: string) => {
    const i = docs.findIndex((p) => p.url === url);
    return { prev: docs[i - 1] ?? null, next: i >= 0 ? (docs[i + 1] ?? null) : null };
  });

  // The prompt in the top bar: `soru@docs:~/guides/push$` for `/docs/guides/push/`.
  const segments = (url: string) => url.replace(/\.html$/, "").split("/").filter(Boolean);
  config.addFilter("shellHost", (url: string) => segments(url)[0] ?? "home");
  config.addFilter("shellPath", (url: string) => ["~", ...segments(url).slice(1)].join("/"));

  config.addFilter("inSection", (docs: Page[], id: string) => docs.filter((p) => p.data.section === id));
  config.addFilter("sectionTitle", (id: string) => sections.find((s) => s.id === id)?.title ?? id);

  // The web terminal: a command's rows, usage line and sample output, from _data/cli.json.
  config.addFilter("cliRows", cli.rows);
  config.addFilter("cliUsage", cli.usage);
  config.addFilter("cliInvocation", cli.invocation);
  config.addFilter("cliOutputs", cli.outputs);

  return {
    dir: { input: "src", includes: "_includes", data: "_data", output: "_site" },
    markdownTemplateEngine: "njk",
    htmlTemplateEngine: "njk",
    pathPrefix: process.env.SORU_DOCS_PREFIX ?? "/",
  };
}
