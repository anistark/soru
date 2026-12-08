// `pnpm dev`: Eleventy's server, Tailwind and esbuild, all watching. Ctrl-C stops all three.
import { spawn } from "node:child_process";

const run = (cmd: string, args: string[]) =>
  spawn(cmd, args, { stdio: "inherit", shell: process.platform === "win32" });

const bin = (name: string) => `node_modules/.bin/${name}`;
const children = [
  run(bin("tsx"), ["node_modules/@11ty/eleventy/cmd.cjs", "--config=eleventy.config.ts", "--serve", "--quiet"]),
  run(bin("tailwindcss"), ["-i", "src/assets/main.css", "-o", "_site/assets/main.css", "--watch"]),
  run(bin("esbuild"), ["src/assets/main.ts", "--bundle", "--format=esm", "--target=es2022", "--outfile=_site/assets/main.js", "--watch=forever"]),
];
const stop = () => children.forEach((c) => c.kill());
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
