// The logo, inline, so its pixels can be animated one by one (the hero of the landing page).
// Both of the repository's variants are read as they are: the page shows the one for its
// theme. Each pixel gets its place in line (--i), and the accent ones are marked (and
// numbered, --j) so they can pulse in turn.
import { readFileSync } from "node:fs";

function variant(theme: "dark" | "light"): string {
  const svg = readFileSync(new URL(`../../assets/logo/soru-icon-${theme}.svg`, import.meta.url), "utf8");
  // The accent is the colour fewer pixels use.
  const fills = [...svg.matchAll(/fill="([^"]+)"/g)].map((m) => m[1]);
  const uses = (fill: string) => fills.filter((f) => f === fill).length;
  const accent = [...new Set(fills)].sort((a, b) => uses(a) - uses(b))[0];
  let i = 0;
  let j = 0;
  return svg
    .replace(/ role="img" aria-label="[^"]*"/, ` class="logo-${theme}"`)
    .replace(/ width="\d+" height="\d+"/, "")
    .replace(/<title>[^<]*<\/title>/, "")
    .replace(/<rect ([^>]*?)fill="([^"]+)"\/>/g, (_m, attrs: string, fill: string) =>
      fill === accent
        ? `<rect class="hot" style="--i: ${i++}; --j: ${j++}" ${attrs}fill="${fill}"/>`
        : `<rect style="--i: ${i++}" ${attrs}fill="${fill}"/>`,
    );
}

export const logo = () => `<div class="hero-art" aria-hidden="true">${variant("dark")}${variant("light")}</div>`;
