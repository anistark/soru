// The rest of the landing page's story: "why now" (what a day of runs downloads), and the
// proof (a way's row and its shot on the target light up together).
import { $, $$ } from "./dom.ts";
import { bench } from "./draw.ts";
import { count } from "./motion.ts";

const RUNS = [1, 10, 50, 100, 250, 500, 1000];

/** Kilobytes as the largest unit that keeps the number short: 25 KB, 2.5 MB, 30.1 GB. */
function size(kb: number): string {
  const units = ["KB", "MB", "GB", "TB"];
  let unit = 0;
  while (kb >= 1000 && unit < units.length - 1) {
    kb /= 1000;
    unit++;
  }
  return `${+kb.toPrecision(3)} ${units[unit]}`;
}

/** One box per run: a whole repository each on one side, a folder each on the other. */
function runs(): void {
  const stage = $("[data-runs]");
  if (!stage) return;
  const data = bench();
  const dial = $<HTMLInputElement>("input", stage)!;
  const read = Object.fromEntries($$("[data-read]", stage).map((el) => [el.dataset.read!, el]));
  const folder = data.soru.native_kb[data.soru.native_kb.length - 1];
  let shown = 0;
  let stop = () => {};
  // Moving the dial changes only the difference: new boxes pop in as a ripple (css), extra
  // ones go, and the numbers count to their new values.
  const update = () => {
    const runs = RUNS[Number(dial.value)];
    for (const boxes of $$("[data-boxes]", stage)) {
      while (boxes.childElementCount > runs) boxes.lastElementChild?.remove();
      for (let i = boxes.childElementCount; i < runs; i++) {
        const box = document.createElement("i");
        box.style.animationDelay = `${Math.round(((i - shown) / Math.max(1, runs - shown)) * 450)}ms`;
        boxes.append(box);
      }
    }
    stop();
    stop = count(shown, runs, 500, (value) => {
      read.runs.textContent = Math.round(value).toLocaleString("en");
      read["runs-clone"].textContent = size(value * data.clone.mb * 1000);
      read["runs-soru"].textContent = size(value * folder);
    });
    shown = runs;
  };
  dial.addEventListener("input", update);
  update();
}

function proof(): void {
  const stage = $("[data-proof]");
  if (!stage) return;
  const light = (e: Event) => {
    const id = (e.target as Element).closest<HTMLElement>("[data-method]")?.dataset.method;
    for (const el of $$("[data-method]", stage)) el.classList.toggle("is-on", el.dataset.method === id);
  };
  for (const type of ["pointerover", "focusin", "pointerleave", "focusout"]) stage.addEventListener(type, light);
}

export function story(): void {
  runs();
  proof();
}
