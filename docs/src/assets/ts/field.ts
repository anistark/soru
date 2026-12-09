// Act one of the landing page, run by scrolling: what soru is.
//
// A canvas behind the text draws the wordmark out of particles, over a field of dots (the
// Linux kernel's files, one each). Scrolling packs the particles into a folder. Then the
// repository beside the text (an exploded view, partials/stack.njk) comes apart, its folder
// listings light up one by one, and the particles fly into the folder's place in it.
// Vanish here, appear there.
//
// A frame is drawn from scroll position alone, so scrolling back rewinds it.
import { $, $$, reducedMotion, root } from "./dom.ts";
import { type Point, bench, clamp, dots, ease, fit, label, lerp, palette, slot, span } from "./draw.ts";
import { follower } from "./motion.ts";

type Particle = { home: Point; from: Point; seed: number };

export function field(): void {
  const canvas = $<HTMLCanvasElement>("[data-field]");
  const mark = $(".wordmark");
  const repo = $('[data-stack="what"]');
  const ctx = canvas?.getContext("2d");
  if (!canvas || !mark || !repo || !ctx) return;

  const data = bench();
  const scenes = { hero: $('[data-scene="hero"]')!, what: $('[data-scene="what"]')!, after: $('[data-scene="after"]')! };
  const pieces = { files: $<HTMLCanvasElement>("[data-files]", repo)!, listings: $$(".plate-listings .tile", repo), folder: $("[data-folder]", repo)!, commit: $(".plate-commit", repo)! };
  let box = { width: 0, height: 0, ratio: 1 };
  let top = 0; // the top bar's height: the field starts under it
  let files: ReturnType<typeof dots>;
  let colors: Record<string, string> = {};
  let particles: Particle[] = [];
  let here: Point = { x: 0, y: 0 }; // where the folder waits
  let started = 0;
  let queued = false;
  // How far the scroll has got, eased (ts/motion.ts) so a wheel's clicks become movement:
  // out of the hero, through the scene, into the next act.
  let view = [0, 0, 0];
  const follow = follower((values) => {
    view = values;
    draw();
  });

  function scrolled(): number[] {
    const what = scenes.what.getBoundingClientRect();
    return [
      clamp(-scenes.hero.getBoundingClientRect().top / (box.height * 0.7)),
      clamp((top - what.top) / Math.max(1, what.height - (box.height - top))),
      clamp((box.height - scenes.after.getBoundingClientRect().top) / box.height),
    ];
  }

  /** The wordmark's shape as particles: its text drawn off screen, then sampled on a grid.
   *  Positions are relative to the wordmark's box, so they follow it as the page scrolls. */
  function sample(): void {
    const rect = mark!.getBoundingClientRect();
    const style = getComputedStyle(mark!);
    const sheet = document.createElement("canvas");
    sheet.width = Math.ceil(rect.width);
    sheet.height = Math.ceil(rect.height);
    const paint = sheet.getContext("2d", { willReadFrequently: true })!;
    paint.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    paint.textBaseline = "middle";
    paint.fillText(mark!.textContent ?? "", 0, rect.height / 2);
    const pixels = paint.getImageData(0, 0, sheet.width, sheet.height).data;
    const step = Math.max(3, Math.round(Math.sqrt((rect.width * rect.height) / 5000)));
    particles = [];
    for (let y = step / 2; y < sheet.height; y += step) {
      for (let x = step / 2; x < sheet.width; x += step) {
        if (pixels[(Math.floor(y) * sheet.width + Math.floor(x)) * 4 + 3] < 128) continue;
        particles.push({
          home: { x, y },
          from: { x: -Math.random() * box.width * 0.4, y: (Math.random() - 0.5) * box.height },
          seed: Math.random(),
        });
      }
    }
    root.classList.toggle("field-live", particles.length > 0);
  }

  function measure(): void {
    box = { width: innerWidth, height: innerHeight, ratio: Math.min(devicePixelRatio || 1, 2) };
    canvas!.width = Math.round(box.width * box.ratio);
    canvas!.height = Math.round(box.height * box.ratio);
    top = $(".topbar")?.getBoundingClientRect().height ?? 0;
    colors = palette();
    files = dots(data.files, colors.dim, box, top);
    // The same files, on the repository's bottom plate.
    const plate = fit(pieces.files);
    pieces.files.getContext("2d")!.drawImage(dots(data.files, colors.dim, plate).layer, 0, 0);
    here = box.width < 800 ? { x: box.width * 0.2, y: top + (box.height - top) * 0.62 } : { x: box.width * 0.2, y: top + (box.height - top) * 0.3 };
    sample();
    follow(scrolled());
  }

  function draw(): void {
    queued = false;
    const intro = reducedMotion ? 1 : clamp((performance.now() - started) / 1400);
    const packed = ease(view[0]);
    const [, played, after] = view;

    // The repository comes apart, then its listings are read, then the folder lands.
    const apart = ease(span(played, 0, 0.3));
    const read = span(played, 0.28, 0.58) * pieces.listings.length;
    const flight = span(played, 0.55, 0.9);
    repo!.style.setProperty("--spread", String(lerp(0.12, 1, apart)));
    pieces.listings.forEach((tile, i) => tile.classList.toggle("is-on", i < read));
    // The folder takes colour under the last of the particles, as they fade into it.
    const landing = span(flight, 0.86, 1);
    pieces.folder.classList.toggle("is-on", landing > 0);
    pieces.commit.classList.toggle("is-on", played > 0.96);

    ctx!.setTransform(box.ratio, 0, 0, box.ratio, 0, 0);
    ctx!.clearRect(0, 0, box.width, box.height);
    canvas!.style.opacity = String(1 - after);
    // The flat field gives way to the repository's own plate of files.
    ctx!.globalAlpha = lerp(0.22, 0.5, packed) * (1 - 0.8 * apart);
    ctx!.drawImage(files.layer, 0, 0, box.width, box.height);
    ctx!.globalAlpha = 1;
    if (landing >= 1) return; // the folder is in the repository now

    // The particles: the wordmark, then the folder here, then the folder at its path.
    const place = pieces.folder.getBoundingClientRect();
    const there = { x: place.left + place.width / 2, y: place.top + place.height / 2 };
    const rect = mark!.getBoundingClientRect();
    const grain = Math.max(2, rect.height / 60);
    const gap = Math.max(2, files.gap);
    const side = Math.ceil(Math.sqrt(particles.length));
    const tight = (Math.min(place.width, place.height) * 0.6) / side; // packed to the folder's size
    for (let i = 0; i < particles.length; i++) {
      const p = particles[i];
      const pack = ease(clamp(packed * 1.5 - p.seed * 0.5));
      const fly = ease(clamp(flight * 1.6 - p.seed * 0.6));
      const start = slot(i, particles.length, gap, here);
      let x = lerp(rect.left + p.home.x, start.x, pack);
      let y = lerp(rect.top + p.home.y, start.y, pack);
      if (fly > 0) {
        const end = slot(i, particles.length, tight, there);
        x = lerp(start.x, end.x, fly);
        y = lerp(start.y, end.y, fly) - Math.sin(Math.PI * fly) * box.height * 0.16 * (0.4 + p.seed);
      }
      if (intro < 1) {
        const arrive = ease(clamp(intro * 1.5 - p.seed * 0.5));
        x = lerp(rect.left + p.from.x, x, arrive);
        y = lerp(rect.top + p.home.y + p.from.y, y, arrive);
      }
      const size = lerp(lerp(grain, gap * 0.8, pack), Math.max(1, tight), fly);
      ctx!.globalAlpha = 1 - landing;
      ctx!.fillStyle = pack > 0.5 ? colors.amber : colors.green;
      ctx!.fillRect(x - size / 2, y - size / 2, size, size);
    }
    ctx!.globalAlpha = 1;
    if (packed > 0.95 && flight <= 0) label(ctx!, "here", { x: here.x, y: here.y + (side * gap) / 2 + 14 }, colors.amber, colors.bg, "center");

    if (intro < 1) queue();
  }

  function queue(): void {
    if (queued) return;
    queued = true;
    requestAnimationFrame(draw);
  }

  // The wordmark is set in Pixelspace: wait for it, or the sample is the fallback font's.
  void document.fonts.load(`${getComputedStyle(mark).fontSize} Pixelspace`).then(() => {
    started = performance.now();
    measure();
    addEventListener("scroll", () => follow(scrolled()), { passive: true });
    // Phones fire resize as their address bar slides: wait for it to settle.
    let settle = 0;
    addEventListener("resize", () => {
      clearTimeout(settle);
      settle = window.setTimeout(measure, 150);
    });
    new MutationObserver(measure).observe(root, { attributeFilter: ["data-theme"] });
  });
}
