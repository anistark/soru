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
};
