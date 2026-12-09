// The landing page's target: how much each way of putting one folder into the Linux kernel
// downloads, as a shot on a target. Each ring is ten times the one inside it, so the
// distance from the centre is the logarithm of the bytes.
//
// The target is an exploded view: the rings are separate pieces lifted apart in depth, the
// middle highest, and a shot sits on the ring it hit (see css/depth.css).
import { escape } from "./html.ts";

export type Method = { id: string; name: string; size: string; kb: number | null; angle: number };

const RINGS = ["100 KB", "1 MB", "10 MB", "100 MB", "1 GB"];

/** A shot's distance from the centre, in rings: 10 KB is the centre, every tenfold one out. */
const reach = (kb: number) => Math.log10(kb / 10);

export function bullseye(methods: Method[]): string {
  const rings = RINGS.map((name, i) => `<i class="ring${i === 0 ? " bull" : ""}" style="--k: ${i + 1}"><b class="face">${name}</b></i>`);
  const shots = methods
    .filter((m) => m.kb !== null)
    .map((m) => {
      const angle = (m.angle * Math.PI) / 180;
      const r = (reach(m.kb!) / RINGS.length) * 50;
      const x = (50 + Math.cos(angle) * r).toFixed(2);
      const y = (50 + Math.sin(angle) * r).toFixed(2);
      return `<i class="shot" data-method="${m.id}" style="--x: ${x}%; --y: ${y}%; --k: ${Math.ceil(reach(m.kb!))}" tabindex="0" role="img" aria-label="${escape(`${m.name}: ${m.size}`)}"><b class="face pixel">${escape(m.size)}</b></i>`;
    });
  return `<div class="scene3d" data-scene3d><div class="stack target">${rings.reverse().join("")}${shots.join("")}</div></div>`;
}
