import { readFileSync } from "node:fs";

const cargo = readFileSync(new URL("../../../Cargo.toml", import.meta.url), "utf8");
const version = /^version = "(.+)"$/m.exec(cargo)?.[1] ?? "dev";

export default {
  title: "soru",
  tagline: "Push a folder into any Git repo at an exact path, without cloning it.",
  version,
  url: "https://anistark.github.io/soru",
  repo: "https://github.com/anistark/soru",
  crate: "https://crates.io/crates/soru",
  edit: "https://github.com/anistark/soru/edit/main/docs/src/",
  /** The footer's icons. */
  socials: [
    { icon: "github", label: "soru on GitHub", url: "https://github.com/anistark/soru" },
    { icon: "x", label: "Ani on X", url: "https://x.com/kranirudha" },
    { icon: "mastodon", label: "Ani on Fosstodon", url: "https://fosstodon.org/@ani" },
    { icon: "discord", label: "nullorder on Discord", url: "https://discord.gg/AJMEeFXxXy" },
  ],
};
