// Tooltips. Any element with `data-tip` shows it on hover and on keyboard focus, with its
// shortcut (`data-tip-key`) beside it. One element for the whole page, placed above the
// control (below it when there's no room) and kept inside the window, so a scrolling code
// block never clips it. The control's own `aria-label` is what screen readers hear: the tip
// is for eyes, and `announce` says what changed (a copy) out loud.

let tip: HTMLElement | null = null;
let live: HTMLElement | null = null;
let owner: HTMLElement | null = null;

const GAP = 8;

function render(el: HTMLElement): void {
  if (!tip) return;
  tip.textContent = el.dataset.tip ?? "";
  for (const key of (el.dataset.tipKey ?? "").split(" ").filter(Boolean)) {
    const kbd = document.createElement("kbd");
    kbd.textContent = key;
    tip.append(kbd);
  }
  tip.dataset.tone = el.dataset.tipTone ?? "";
}

function place(el: HTMLElement): void {
  if (!tip) return;
  const box = el.getBoundingClientRect();
  const { width, height } = tip.getBoundingClientRect();
  const left = Math.min(Math.max(box.left + box.width / 2 - width / 2, GAP), innerWidth - width - GAP);
  const above = box.top - height - GAP;
  const top = above >= GAP ? above : box.bottom + GAP;
  tip.style.transform = `translate(${Math.round(left)}px, ${Math.round(top)}px)`;
}

/** Show `el`'s tip now (also on touch, where there's no hover: a copy says it worked). */
export function showTip(el: HTMLElement): void {
  if (!tip || !el.dataset.tip || !el.isConnected) return;
  owner = el;
  render(el);
  tip.hidden = false;
  place(el);
}

export function hideTip(): void {
  owner = null;
  if (tip) tip.hidden = true;
}

/** Redraw the tip if `el` owns it (its text changed). */
export function refreshTip(el: HTMLElement): void {
  if (owner === el) showTip(el);
}

/** Say `text` to screen readers. */
export function announce(text: string): void {
  if (!live) return;
  live.textContent = "";
  requestAnimationFrame(() => {
    if (live) live.textContent = text;
  });
}

const tipped = (target: EventTarget | null) =>
  target instanceof Element ? target.closest<HTMLElement>("[data-tip]") : null;

export function tips(): void {
  tip = document.createElement("div");
  tip.className = "tip";
  tip.hidden = true;
  tip.setAttribute("aria-hidden", "true");
  live = document.createElement("p");
  live.className = "sr-only";
  live.setAttribute("aria-live", "polite");
  document.body.append(tip, live);

  document.addEventListener("pointerover", (e) => {
    if (e.pointerType !== "mouse") return;
    const el = tipped(e.target);
    if (el && el !== owner) showTip(el);
  });
  document.addEventListener("pointerout", (e) => {
    if (!owner || e.pointerType !== "mouse") return;
    if (!(e.relatedTarget instanceof Node && owner.contains(e.relatedTarget))) hideTip();
  });
  document.addEventListener("focusin", (e) => {
    const el = tipped(e.target);
    if (el && el.matches(":focus-visible")) showTip(el);
  });
  document.addEventListener("focusout", () => hideTip());
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") hideTip();
  });
  // On scroll the tip follows its control (a heading link scrolls to its section and still
  // says "Link copied"), out of sight while the control is.
  addEventListener(
    "scroll",
    () => {
      if (!owner || !tip) return;
      const box = owner.getBoundingClientRect();
      tip.hidden = box.bottom < 0 || box.top > innerHeight;
      if (!tip.hidden) place(owner);
    },
    { capture: true, passive: true },
  );
  addEventListener("resize", () => hideTip());
}
