import * as esbuild from "esbuild";
import { cp, mkdir } from "node:fs/promises";

const out = "dist";

async function copyAssets() {
  await mkdir(out, { recursive: true });
  await cp("index.html", `${out}/index.html`);
  await cp("favicon.svg", `${out}/favicon.svg`);
  await cp("style", `${out}/style`, { recursive: true });
}

await esbuild.build({
  entryPoints: ["src/desktop.ts"],
  bundle: true,
  format: "esm",
  target: "es2022",
  outfile: `${out}/app.js`,
  sourcemap: true,
  minify: true,
  plugins: [{ name: "assets", setup: (build) => build.onEnd(copyAssets) }],
});
