// Smooth movement from input that arrives in jumps (a wheel click, a pointer, a slider).
import { reducedMotion } from "./dom.ts";

/** Numbers that ease towards their targets a little every frame. Call the returned function
 *  with new targets whenever the input changes, and `apply` is called with the eased values
 *  until they arrive. The first targets apply at once, and so does everything when the
 *  reader asked for less motion. `rate` is the share of the gap closed in a 60th of a second. */
export function follower(apply: (values: number[]) => void, rate = 0.16): (targets: number[]) => void {
  let now: number[] | null = null;
  let goal: number[] = [];
  let last = 0;
  let running = false;

  const tick = (time: number) => {
    // The same speed at any frame rate (and no lurch after a dropped frame).
    const share = 1 - Math.pow(1 - rate, Math.min(4, (time - last) / (1000 / 60)));
    last = time;
    running = false;
    for (let i = 0; i < goal.length; i++) {
      const gap = goal[i] - now![i];
      if (Math.abs(gap) < 0.0004) {
        now![i] = goal[i];
      } else {
        now![i] += gap * share;
        running = true;
      }
    }
    apply(now!);
    if (running) requestAnimationFrame(tick);
  };

  return (targets) => {
    goal = targets;
    if (!now || reducedMotion) {
      now = targets.slice();
      apply(now);
    } else if (!running) {
      running = true;
      last = performance.now();
      requestAnimationFrame(tick);
    }
  };
}

/** Count from one number to another over `ms`, easing out, calling `show` on the way. Returns
 *  a function that stops it. */
export function count(from: number, to: number, ms: number, show: (value: number) => void): () => void {
  if (reducedMotion || from === to) {
    show(to);
    return () => {};
  }
  const start = performance.now();
  let frame = 0;
  const tick = (time: number) => {
    const t = Math.min(1, (time - start) / ms);
    show(from + (to - from) * (1 - Math.pow(1 - t, 3)));
    if (t < 1) frame = requestAnimationFrame(tick);
  };
  frame = requestAnimationFrame(tick);
  return () => cancelAnimationFrame(frame);
}
