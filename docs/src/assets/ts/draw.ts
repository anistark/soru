// Drawing shared by the landing page's canvases: the field of dots (one per file), and the
// numbers the page's pictures stand for.
import { $, root } from "./dom.ts";

export type Point = { x: number; y: number };

/** The benchmark figures, from `_data/bench.json` by way of the page. */
export type Bench = {
  files: number;
  path: string[];
  folder: string;
  clone: { mb: number; seconds: number };
  soru: { seconds: number; git_mb: number; native_kb: number[] };
  /** a deeper path for the race: the native engine's download at each of a few depths */
  deep: { path: string[]; depths: number[]; native_kb: number[] };
};

export const bench = () => JSON.parse($("[data-bench]")!.dataset.bench!) as Bench;

export const clamp = (v: number) => Math.min(1, Math.max(0, v));
export const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
export const ease = (t: number) => t * t * (3 - 2 * t);
/** `t` remapped so that it runs from 0 to 1 between `from` and `to`. */
export const span = (t: number, from: number, to: number) => clamp((t - from) / (to - from));

/** The theme's colours, by their CSS variable names. */
export function palette(): Record<string, string> {
  const css = getComputedStyle(root);
  const names = ["bg", "fg", "dim", "green", "amber", "red"];
  return Object.fromEntries(names.map((name) => [name, css.getPropertyValue(`--${name}`).trim()]));
}

/** Size a canvas to the box CSS gives it, at the screen's pixel ratio (2 at most). The box
 *  is its layout size: a canvas on a tilted plate still measures flat. */
export function fit(canvas: HTMLCanvasElement): { width: number; height: number; ratio: number } {
  const ratio = Math.min(devicePixelRatio || 1, 2);
  const width = canvas.offsetWidth;
  const height = canvas.offsetHeight;
  canvas.width = Math.round(width * ratio);
  canvas.height = Math.round(height * ratio);
  return { width, height, ratio };
}

/** `count` dots in one colour, filling a `width` by `height` box below `top` in square-ish
 *  cells. Drawn once on its own canvas, then stamped every frame. `gap` is a cell's size. */
export function dots(count: number, color: string, box: { width: number; height: number; ratio: number }, top = 0) {
  const side = Math.sqrt((box.width * (box.height - top)) / count);
  const cols = Math.max(1, Math.floor(box.width / side));
  const cell = { x: box.width / cols, y: (box.height - top) / Math.ceil(count / cols) };
  const gap = Math.min(cell.x, cell.y);
  const size = Math.max(1, gap * 0.5);
  const layer = document.createElement("canvas");
  // at least a pixel: a canvas that isn't laid out yet has no size, and can't be stamped
  layer.width = Math.max(1, Math.round(box.width * box.ratio));
  layer.height = Math.max(1, Math.round(box.height * box.ratio));
  const paint = layer.getContext("2d")!;
  paint.scale(box.ratio, box.ratio);
  paint.fillStyle = color;
  for (let i = 0; i < count; i++) {
    paint.fillRect((i % cols) * cell.x + (cell.x - size) / 2, top + Math.floor(i / cols) * cell.y + (cell.y - size) / 2, size, size);
  }
  return { layer, gap };
}

export function label(ctx: CanvasRenderingContext2D, text: string, at: Point, color: string, halo: string, align: CanvasTextAlign = "left"): void {
  ctx.font = `12px ${getComputedStyle(document.body).fontFamily}`;
  ctx.textAlign = align;
  ctx.textBaseline = "middle";
  ctx.lineWidth = 4;
  ctx.strokeStyle = halo;
  ctx.strokeText(text, at.x, at.y);
  ctx.fillStyle = color;
  ctx.fillText(text, at.x, at.y);
}

/** A folder as a block of `count` small squares centred on `at`: where square `i` goes. */
export function slot(i: number, count: number, gap: number, at: Point): Point {
  const side = Math.ceil(Math.sqrt(count));
  return { x: at.x + ((i % side) - side / 2) * gap, y: at.y + (Math.floor(i / side) - side / 2) * gap };
}
