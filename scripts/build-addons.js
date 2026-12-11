// Builds every add-on in addons/ into dist-addons/<id>/, which the app embeds.
import { copyFileSync, readdirSync, readFileSync, renameSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { svelte } from "@sveltejs/vite-plugin-svelte";
import { build, defaultClientConditions } from "vite";

const root = fileURLToPath(new URL("..", import.meta.url));

// Built aside and swapped in at the end: `tauri dev` compiles the app, which embeds
// dist-addons, while this runs, and must never find the folder empty.
const next = `${root}dist-addons.next`;
rmSync(next, { recursive: true, force: true });
for (const dir of readdirSync(`${root}addons`)) {
  const manifest = readFileSync(`${root}addons/${dir}/addon.toml`, "utf8");
  const id = /^id\s*=\s*"([^"]+)"/m.exec(manifest)?.[1];
  if (!id) throw new Error(`addons/${dir}/addon.toml has no id`);
  const outDir = `${next}/${id}`;
  await build({
    configFile: false,
    root: `${root}addons/${dir}`,
    base: "./",
    logLevel: "warn",
    plugins: [svelte()],
    resolve: { conditions: ["source", ...defaultClientConditions] },
    build: { outDir, emptyOutDir: true, target: "es2022" },
  });
  copyFileSync(`${root}addons/${dir}/addon.toml`, `${outDir}/addon.toml`);
}
rmSync(`${root}dist-addons`, { recursive: true, force: true });
renameSync(next, `${root}dist-addons`);
