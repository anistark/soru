// Act two of the landing page: the same job done the usual way and with soru's two engines,
// side by side, as a race you can run. Each lane is the repository as an exploded view
// (partials/stack.njk).
//
// - A clone takes every piece: its plate of files fills row by row, every listing goes red.
// - soru on the system git reads every folder listing (the whole plate lights) but no files.
// - soru's built-in engine reads only the listings down to the path.
// Both soru lanes then drop the folder in and add a commit. The files stay as they were.
//
// Time runs `data-speed` times faster than it was measured, the same in every lane, so soru
// really is done that much sooner. The picker sets how deep the path is, along one of the
// deepest paths in the repository (`bench.deep`), with the benchmark's own figure for each
// depth.
import { $, $$, reducedMotion, root } from "./dom.ts";
import { bench, clamp, dots, fit, palette } from "./draw.ts";

/** A lane's pieces, by what scripts do to them. */
function pieces(lane: HTMLElement) {
  return {
    lane,
    files: $<HTMLCanvasElement>("[data-files]", lane)!,
    plate: $(".plate-listings", lane)!,
    listings: $$(".plate-listings .tile", lane),
    folder: $("[data-folder]", lane)!,
    commit: $(".plate-commit", lane)!,
  };
}

const listings = (n: number) => `${n} folder ${n === 1 ? "listing" : "listings"}`;
const size = (kb: number) => (kb >= 1000 ? `${+(kb / 1000).toFixed(1)} MB` : `${kb.toFixed(1)} KB`);

export function race(): void {
  const stage = $("[data-race]");
  if (!stage) return;
  const data = bench();
  const speed = Number(stage.dataset.speed);
  const them = pieces($('[data-stack="clone"]', stage)!);
  // soru's lanes: the system git reads every listing, the built-in engine the path's.
  const ours = [
    { name: "git", every: true, ...pieces($('[data-stack="git"]', stage)!) },
    { name: "native", every: false, ...pieces($('[data-stack="native"]', stage)!) },
  ];
  // The read-outs are in the lanes, and one (the path) in the act's first line above them.
  const read = Object.fromEntries($$("[data-read]", stage.closest("section")!).map((el) => [el.dataset.read!, el]));
  them.lane.classList.add("is-clone");

  let started = -Infinity; // long ago: the race is over until someone runs it
  let frame = 0;
  let quiet: HTMLCanvasElement; // every file, at rest
  let hot: HTMLCanvasElement; // every file, downloaded

  const depth = () => Number($('[data-depth][aria-pressed="true"]', stage)!.dataset.depth);

  function measure(): void {
    const colors = palette();
    const box = fit(them.files);
    quiet = dots(data.files, colors.dim, box).layer;
    hot = dots(data.files, colors.red, box).layer;
    for (const lane of ours) {
      fit(lane.files);
      lane.files.getContext("2d")!.drawImage(quiet, 0, 0);
    }
    draw();
  }

  function draw(): void {
    // Seconds on the benchmark's clock.
    const clock = reducedMotion ? Infinity : ((performance.now() - started) / 1000) * speed;
    const cloned = clamp(clock / data.clone.seconds);
    const pushed = clamp(clock / data.soru.seconds);
    const deep = depth();

    // The clone: files row by row, and with them every listing and the history's tip.
    const ctx = them.files.getContext("2d")!;
    ctx.clearRect(0, 0, them.files.width, them.files.height);
    ctx.drawImage(quiet, 0, 0);
    const rows = Math.round(them.files.height * cloned);
    if (rows > 0) ctx.drawImage(hot, 0, 0, them.files.width, rows, 0, 0, them.files.width, rows);
    // A deep path names only its first and last listing: the act's first line spells it out.
    for (const lane of [them, ...ours]) {
      lane.lane.toggleAttribute("data-crowded", deep > 6);
      lane.listings.forEach((tile, i) => tile.classList.toggle("is-end", i === 0 || i === deep - 1));
    }
    them.lane.style.setProperty("--depth", String(deep));
    $(".plate-name", them.plate)!.textContent = listings(deep);
    them.listings.forEach((tile, i) => {
      tile.hidden = i >= deep;
      tile.classList.toggle("is-on", cloned * deep > i);
    });
    them.commit.classList.toggle("is-on", cloned > 0);
    read["clone-size"].textContent = `${Math.round(cloned * data.clone.mb)} MB`;
    read["clone-time"].textContent = `${Math.round(cloned * data.clone.seconds)} s`;

    // soru: the listings, then the folder and its commit.
    for (const lane of ours) {
      const kb = lane.every ? data.soru.git_mb * 1000 : data.deep.native_kb[data.deep.depths.indexOf(deep)];
      lane.lane.style.setProperty("--depth", String(deep));
      lane.plate.classList.toggle("is-on", lane.every && pushed > 0);
      if (!lane.every) $(".plate-name", lane.plate)!.textContent = listings(deep);
      lane.listings.forEach((tile, i) => {
        tile.hidden = i >= deep;
        tile.classList.toggle("is-on", pushed * deep > i);
      });
      lane.folder.classList.toggle("is-on", pushed >= 1);
      lane.commit.classList.toggle("is-on", pushed >= 1);
      read[`${lane.name}-size`].textContent = size(pushed * kb);
      read[`${lane.name}-time`].textContent = pushed >= 1 ? `${data.soru.seconds} s, done` : `${(pushed * data.soru.seconds).toFixed(1)} s`;
      read[`${lane.name}-ratio`].textContent = cloned >= 1 ? `${Math.round((data.clone.mb * 1000) / kb).toLocaleString("en")} times less` : "";
    }
    // The path being pushed to, as soru's target would spell it.
    read.path.textContent = [...data.deep.path.slice(1, deep), data.folder].join("").replace(/\/$/, "");

    if (cloned < 1) frame = requestAnimationFrame(draw);
  }

  function run(): void {
    cancelAnimationFrame(frame);
    started = performance.now();
    draw();
  }

  stage.addEventListener("click", (e) => {
    const button = (e.target as Element).closest("button");
    if (!button) return;
    const group = button.closest(".picker");
    if (group) for (const other of $$("button", group)) other.setAttribute("aria-pressed", String(other === button));
    run();
  });

  measure();
  // The first run is when the race scrolls into view.
  const seen = new IntersectionObserver(
    (entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      seen.disconnect();
      run();
    },
    { threshold: 0.3 },
  );
  seen.observe(stage);
  let settle = 0;
  addEventListener("resize", () => {
    clearTimeout(settle);
    settle = window.setTimeout(measure, 150);
  });
  new MutationObserver(measure).observe(root, { attributeFilter: ["data-theme"] });
}
