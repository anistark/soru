// Copy buttons: on code blocks, on commands, and the web terminal's command line. Each is an
// icon (two sheets, a tick once copied) with a tip saying what it copies.
import { $, $$ } from "./dom.ts";
import { announce, refreshTip, showTip } from "./tip.ts";

const mac = /Mac|iPhone|iPad/.test(navigator.platform);

/** Copy `text`, and say so (`done`) on `button` for a moment. */
export async function copyText(button: HTMLElement, text: string, done = "Copied"): Promise<void> {
  const tip = button.dataset.idleTip ?? button.dataset.tip ?? "";
  button.dataset.idleTip = tip;
  try {
    await navigator.clipboard.writeText(text.replace(/\n$/, ""));
    button.classList.add("done");
    button.dataset.tip = done;
    button.dataset.tipTone = "ok";
    announce(`${done} to the clipboard`);
  } catch {
    button.dataset.tip = `Couldn't copy. Select it, then ${mac ? "⌘C" : "Ctrl+C"}`;
    button.dataset.tipTone = "error";
    announce(button.dataset.tip);
  }
  showTip(button);
  clearTimeout(Number(button.dataset.timer));
  button.dataset.timer = String(
    setTimeout(() => {
      button.classList.remove("done");
      button.dataset.tip = tip;
      delete button.dataset.tipTone;
      refreshTip(button);
    }, 1600),
  );
}

/** What a block's button copies, in words. A terminal session copies only its commands. */
function describe(host: HTMLElement, commands: string): string {
  if (host.matches(".command")) return "Copy the command";
  if (!host.matches(".terminal")) return "Copy the code";
  const count = commands.split("\n").filter(Boolean).length;
  if (!count) return "Copy the output";
  const what = count > 1 ? `Copy the ${count} commands` : "Copy the command";
  return $(".out, .note, .progress", host) ? `${what}, without the output` : what;
}

/** Add a copy button to every code block in the docs and every `.command`. */
export function copyButtons(): void {
  const icons = $<HTMLTemplateElement>("#copy-icons")?.content;
  for (const host of $$(".prose pre, .command")) {
    const data = host.dataset.copy ?? "";
    const commands = host.matches("pre") && data ? (JSON.parse(data) as string) : data;
    const tip = describe(host, commands);
    const button = document.createElement("button");
    button.type = "button";
    button.className = "copy";
    button.dataset.tip = tip;
    button.setAttribute("aria-label", tip);
    if (icons) button.append(icons.cloneNode(true));
    button.addEventListener("click", () => {
      void copyText(button, commands || ($("code", host)?.textContent ?? ""));
    });
    host.append(button);
  }
}
