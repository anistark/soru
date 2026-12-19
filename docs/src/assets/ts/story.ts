// The rest of the landing page's story: "why now" (what a day of runs downloads), and the
// proof (a way's row and its shot on the target light up together).
import { $, $$, reducedMotion } from "./dom.ts";
import { bench, clamp, ease } from "./draw.ts";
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

/** A day of runs: the clones as one cube, which shrinks to what soru downloads for the same
 *  runs. The cube is to scale by volume at every frame, and the number under it is the size
 *  it stands for: both go down the same log scale together. */
function runs(): void {
  const stage = $("[data-runs]");
  if (!stage) return;
  const data = bench();
  const dial = $<HTMLInputElement>("input", stage)!;
  const figure = $("[data-squeeze]", stage)!;
  const read = Object.fromEntries($$("[data-read]", stage).map((el) => [el.dataset.read!, el]));
  const clone = data.clone.mb * 1000; // KB a run, cloning
  const folder = data.soru.native_kb[data.soru.native_kb.length - 1]; // KB a run, with soru
  const ratio = clone / folder;
  const HOLD = 700;
  const SHRINK = 1800;
  let shown = RUNS[Number(dial.value)];
  let stopCount = () => {};
  let frame = 0;

  /** `t` 0 is the clones, 1 is soru's download, for `n` runs. */
  const show = (t: number, n: number) => {
    figure.style.setProperty("--k", String(Math.pow(ratio, -t / 3)));
    figure.style.setProperty("--t", String(t));
    figure.classList.toggle("is-shrunk", t > 0);
    read["runs-size"].textContent = size(n * clone * Math.pow(ratio, -t));
    read["runs-what"].textContent = t > 0 ? "with soru" : "cloned";
    read["runs-note"].textContent =
      t > 0
        ? `The dashed cube is ${size(n * clone)} of clones, ${Math.round(ratio).toLocaleString("en")} times as much, drawn to scale by volume.`
        : `${n.toLocaleString("en")} ${n === 1 ? "clone" : "clones"} of the Linux kernel.`;
  };

  const play = (n: number) => {
    cancelAnimationFrame(frame);
    if (reducedMotion) {
      show(1, n);
      return;
    }
    const start = performance.now();
    const tick = (now: number) => {
      const t = ease(clamp((now - start - HOLD) / SHRINK));
      show(t, n);
      if (t < 1) frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
  };

  // Moving the dial counts to the new number of runs and plays it again.
  dial.addEventListener("input", () => {
    const n = RUNS[Number(dial.value)];
    stopCount();
    stopCount = count(shown, n, 500, (value) => {
      read.runs.textContent = Math.round(value).toLocaleString("en");
    });
    shown = n;
    play(n);
  });

  // The end state until the act is on screen, then it plays once.
  show(1, shown);
  const seen = new IntersectionObserver(
    (entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      seen.disconnect();
      play(shown);
    },
    { threshold: 0.6 },
  );
  seen.observe(figure);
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
