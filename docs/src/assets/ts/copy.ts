// Copy buttons: on code blocks, on commands, and the web terminal's command line.
import { $, $$ } from "./dom.ts";

/** Copy `text`, and say so on `button` for a moment. */
export async function copyText(button: HTMLElement, text: string): Promise<void> {
  const label = button.textContent;
  try {
    await navigator.clipboard.writeText(text.replace(/\n$/, ""));
    button.textContent = "copied";
    button.classList.add("done");
  } catch {
    button.textContent = "select + ⌘C";
  }
  setTimeout(() => {
    button.textContent = label;
    button.classList.remove("done");
  }, 1600);
}

/** Add a copy button to every code block in the docs and every `.command`. A terminal
 *  session copies only its commands (`data-copy`, as JSON). */
export function copyButtons(): void {
  for (const host of $$(".prose pre, .command")) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "copy";
    button.textContent = "copy";
    button.setAttribute("aria-label", "copy to the clipboard");
    button.addEventListener("click", () => {
      const data = host.dataset.copy ?? "";
      const commands = host.matches("pre") && data ? (JSON.parse(data) as string) : data;
      void copyText(button, commands || ($("code", host)?.textContent ?? ""));
    });
    host.append(button);
  }
}
