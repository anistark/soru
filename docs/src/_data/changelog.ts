import { readFileSync } from "node:fs";

/** CHANGELOG.md from the repository root, without its title and intro. */
const text = readFileSync(new URL("../../../CHANGELOG.md", import.meta.url), "utf8");
export default text.slice(text.indexOf("\n## ") + 1);
