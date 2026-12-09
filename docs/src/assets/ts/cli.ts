// The web terminal (/cli/). The page holds every command, its rows (arguments and options),
// their explanations and the sample output of each case. This shows one command at a time,
// builds the command line from the rows that are switched on, and fills the panes.
//
// The address is the state that can be linked to: #push is a command, #push/--dry-run a row
// of it, switched on.
import { copyText } from "./copy.ts";
import { $, $$, busy } from "./dom.ts";

const pressed = (el: Element | null) => el?.getAttribute("aria-pressed") === "true";
const press = (el: Element, on: boolean) => el.setAttribute("aria-pressed", String(on));

export function cli(): void {
  const tui = $("[data-tui]");
  if (!tui) return;
  const commands = $$(".cmd", tui);
  const tabs = $$<HTMLAnchorElement>("[data-tab]", tui);
  const line = $("[data-cmdline]", tui)!;
  const explain = $("[data-explain]", tui)!;
  const output = $("[data-output]", tui)!;
  const exit = $("[data-exit-code]", tui)!;
  const initial = new Map($$("[aria-pressed]", tui).map((el) => [el, pressed(el)]));
  // Without scripts a command's id is where its tab's link jumps to. Here the tabs switch
  // commands instead, so take the ids away and nothing scrolls.
  for (const c of commands) {
    c.dataset.name = c.id;
    c.removeAttribute("id");
  }

  let command = commands[0];
  let focused: HTMLElement | null = null;

  const rows = () => $$(".param", command);
  const toggleOf = (row: Element) => $<HTMLButtonElement>(".toggle", row)!;

  /** Redraw everything from the rows of the current command. */
  function render(): void {
    const words = [command.dataset.invoke!];
    const on = new Set<string>();
    for (const row of rows()) {
      const toggle = toggleOf(row);
      if (!pressed(toggle)) continue;
      const value = $('.chip[aria-pressed="true"]', row)?.dataset.value ?? toggle.dataset.value;
      on.add(row.dataset.id!);
      if (value) on.add(`${row.dataset.id}=${value}`);
      // An option and its value, a value picked for an argument, or the argument itself.
      words.push([toggle.dataset.text, value].filter(Boolean).join(" "));
    }
    line.textContent = words.join(" ");

    // The first case whose conditions all hold: they're listed most specific first.
    const cases = $$("pre[data-when]", command);
    const shown = cases.find((pre) => pre.dataset.when!.split(" ").filter(Boolean).every((t) => on.has(t)));
    output.replaceChildren(...(shown ? [shown.cloneNode(true)] : []));
    exit.dataset.exitCode = shown?.dataset.exit ?? "0";
    exit.textContent = `exit ${exit.dataset.exitCode}`;

    for (const row of rows()) row.classList.toggle("is-focused", row === focused);
    const source = focused ? $(".explain", focused)! : $(".cmd-about", command)!;
    explain.replaceChildren(...Array.from(source.childNodes, (node) => node.cloneNode(true)));
  }

  function focus(row: HTMLElement | null): void {
    focused = row;
    render();
  }

  function toggle(row: HTMLElement, on = !pressed(toggleOf(row))): void {
    press(toggleOf(row), on);
    focus(row);
  }

  /** Show the command (and row) the address names. */
  function route(): void {
    const [name, id] = decodeURIComponent(location.hash.slice(1)).split("/");
    command = commands.find((c) => c.dataset.name === name) ?? command;
    for (const c of commands) c.hidden = c !== command;
    for (const tab of tabs) {
      if (tab.dataset.tab === command.dataset.name) tab.setAttribute("aria-current", "true");
      else tab.removeAttribute("aria-current");
    }
    const row = id ? rows().find((r) => r.dataset.id === id) : undefined;
    scrollTo(0, 0);
    if (row) {
      toggle(row, true);
      row.scrollIntoView({ block: "center" });
    } else {
      focus(null);
    }
  }

  function open(index: number): void {
    const next = commands[(index + commands.length) % commands.length];
    location.hash = next.dataset.name!;
  }

  function reset(): void {
    for (const [el, on] of initial) if (command.contains(el)) press(el, on);
    focus(null);
  }

  tui.addEventListener("click", (e) => {
    const target = e.target as Element;
    const row = target.closest<HTMLElement>(".param");
    const chip = target.closest(".chip");
    if (row && chip) {
      // Picking a value switches the option on.
      for (const other of $$(".chip", row)) press(other, other === chip);
      toggle(row, true);
    } else if (row && target.closest(".toggle")) {
      toggle(row);
    } else if (target.closest('[data-action="copy-command"]')) {
      void copyText(target.closest<HTMLElement>("[data-action]")!, line.textContent ?? "");
    }
  });
  // Tabbing through the rows explains each one.
  tui.addEventListener("focusin", (e) => {
    const row = (e.target as Element).closest<HTMLElement>(".param");
    if (row && row !== focused) focus(row);
  });

  const keys: Record<string, () => void> = {
    ArrowRight: () => open(commands.indexOf(command) + 1),
    ArrowLeft: () => open(commands.indexOf(command) - 1),
    ArrowDown: () => move(1),
    ArrowUp: () => move(-1),
    "?": () => toggle(rows().find((r) => r.dataset.id === "--help")!),
    c: () => $<HTMLElement>('[data-action="copy-command"]', tui)?.click(),
    r: reset,
    Escape: () => focus(null),
  };
  Object.assign(keys, { l: keys.ArrowRight, h: keys.ArrowLeft, j: keys.ArrowDown, k: keys.ArrowUp });

  /** Move to the next or previous row. Its button takes the focus, so space switches it. */
  function move(step: number): void {
    const all = rows();
    const at = focused ? all.indexOf(focused) : step > 0 ? -1 : 0;
    const next = all[(at + step + all.length) % all.length];
    toggleOf(next).focus();
    next.scrollIntoView({ block: "nearest" });
  }

  document.addEventListener("keydown", (e) => {
    if (busy(e)) return;
    const digit = Number(e.key);
    if (digit >= 1 && digit <= commands.length) open(digit - 1);
    else if (keys[e.key]) keys[e.key]();
    else return;
    e.preventDefault();
  });

  addEventListener("hashchange", route);
  route();
}
