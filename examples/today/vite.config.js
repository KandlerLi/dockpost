import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

// Relative paths: Stillpost serves each add-on's files under its own folder.
export default defineConfig({
  base: "./",
  plugins: [svelte()],
  build: { target: "es2022" },
});
