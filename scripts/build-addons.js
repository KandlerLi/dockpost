// Builds every add-on in addons/ into dist-addons/<id>/, which the app embeds.
import { copyFileSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { svelte } from "@sveltejs/vite-plugin-svelte";
import { build } from "vite";

const root = fileURLToPath(new URL("..", import.meta.url));

rmSync(`${root}dist-addons`, { recursive: true, force: true });
for (const dir of readdirSync(`${root}addons`)) {
  const manifest = readFileSync(`${root}addons/${dir}/addon.toml`, "utf8");
  const id = /^id\s*=\s*"([^"]+)"/m.exec(manifest)?.[1];
  if (!id) throw new Error(`addons/${dir}/addon.toml has no id`);
  const outDir = `${root}dist-addons/${id}`;
  await build({
    configFile: false,
    root: `${root}addons/${dir}`,
    base: "./",
    logLevel: "warn",
    plugins: [svelte()],
    build: { outDir, emptyOutDir: true, target: "es2022" },
  });
  copyFileSync(`${root}addons/${dir}/addon.toml`, `${outDir}/addon.toml`);
}
