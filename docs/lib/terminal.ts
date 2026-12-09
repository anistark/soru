// A terminal session as HTML: `$ ` lines are commands, the rest is what soru printed. Used by
// ```console blocks in the docs, the landing page's demo, the web terminal and the 404 page.
import { escape } from "./html.ts";

const span = (cls: string, text: string) => `<span class="${cls}">${text}</span>`;

/** Colour the parts of an output line that mean something: links, commits, change letters. */
function tint(line: string): string {
  return escape(line)
    .replace(/^( {2})([AMD])( {2})/, (_m, a, letter, b) => `${a}${span(`ch-${letter}`, letter)}${b}`)
    .replace(/https?:\/\/[^\s<]+/g, (url) => span("url", url))
    .replace(/\b[0-9a-f]{12}\b/g, (hash) => span("hash", hash));
}

function line(text: string, commands: string[]): string {
  if (text.startsWith("$ ")) {
    commands.push(text.slice(2));
    return span("cmd", `<span class="prompt" aria-hidden="true">$ </span>${escape(text.slice(2))}`);
  }
  if (text.startsWith("# ")) return span("comment", escape(text));
  if (/^(soru: )?(warning|hint|error):/.test(text)) return span("note", tint(text));
  if (/^soru: (fetching|[^ ]+ doesn't exist yet)/.test(text)) return span("progress", tint(text));
  // The pixel wordmark on top of `soru --help`.
  const mark = /^([ ▄▀█]{19})( {3}.*)$/.exec(text);
  if (mark) return span("out", `${span("mark", mark[1])}${escape(mark[2])}`);
  // Help text: section headings, then flags and commands in their column.
  const heading = /^(Usage|Arguments|Options|Commands|Docs|Possible values):(.*)$/.exec(text);
  if (heading) return span("out", `${span("h", `${heading[1]}:`)}${tint(heading[2])}`);
  const flag = /^( {2,6})((?:-\w, )?--[\w-]+|\[[A-Z]+\]|[a-z]+(?= {2,}))(.*)$/.exec(text);
  if (flag && !/^ {2}[AMD] {2}/.test(text)) return span("out", `${flag[1]}${span("flag", escape(flag[2]))}${tint(flag[3])}`);
  return span("out", tint(text));
}

/** The lines of a session as HTML, and the commands in it (what a copy button copies). */
export function session(code: string): { html: string; commands: string[] } {
  const commands: string[] = [];
  const html = code
    .replace(/\n$/, "")
    .split("\n")
    .map((text) => line(text, commands))
    .join("\n");
  return { html, commands };
}

/** A whole `<pre class="terminal">`, with `attrs` added to it. */
export function terminal(code: string, attrs = ""): string {
  const { html, commands } = session(code);
  const copy = escape(JSON.stringify(commands.join("\n")));
  return `<pre class="terminal" data-lang="shell" data-copy="${copy}"${attrs ? ` ${attrs}` : ""}><code>${html}</code></pre>\n`;
}

/** A terminal window around `body`: the title bar with its lights. */
export function terminalWindow(body: string, title: string, cls = ""): string {
  const lights = '<span class="lights" aria-hidden="true"><i></i><i></i><i></i></span>';
  return `<div class="window ${cls}"><div class="window-bar">${lights}<span>${escape(title)}</span></div>${body}</div>`;
}

/** A command to copy: `$ cargo install soru` (assets/ts/copy.ts adds the button). */
export function command(text: string): string {
  const prompt = '<span class="prompt" aria-hidden="true">$ </span>';
  return `<p class="command" data-copy="${escape(text)}">${prompt}<code>${escape(text)}</code></p>`;
}
