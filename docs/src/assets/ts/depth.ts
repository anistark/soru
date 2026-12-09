// Depth on the landing page: the exploded views lean towards the pointer, and each act knows
// where it is in the window, so its pieces can drift at different rates (css/depth.css).
// Both are followed with a little ease (ts/motion.ts), so nothing jumps.
import { $$, reducedMotion, root } from "./dom.ts";
import { follower } from "./motion.ts";

export function depth(): void {
  const acts = $$("[data-parallax]");
  if (!acts.length || reducedMotion) return;

  const lean = follower(([x, y]) => {
    root.style.setProperty("--px", x.toFixed(4));
    root.style.setProperty("--py", y.toFixed(4));
  }, 0.08);
  addEventListener("pointermove", (e) => lean([e.clientX / innerWidth - 0.5, e.clientY / innerHeight - 0.5]), { passive: true });

  // For each act: -1 when its middle is a window below the window's middle, 0 when they meet.
  const drift = follower((places) => {
    acts.forEach((act, i) => {
      act.style.setProperty("--p", places[i].toFixed(4));
      // An exploded view opens up as its act arrives.
      act.style.setProperty("--near", Math.min(1, Math.max(0.15, 1.25 - Math.abs(places[i]))).toFixed(4));
    });
  });
  const place = () =>
    drift(
      acts.map((act) => {
        const box = act.getBoundingClientRect();
        return (box.top + box.height / 2 - innerHeight / 2) / innerHeight;
      }),
    );
  addEventListener("scroll", place, { passive: true });
  addEventListener("resize", place);
  place();
}
