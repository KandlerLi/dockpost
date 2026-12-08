import { invoke } from "@tauri-apps/api/core";
import { mount } from "svelte";

import App from "./App.svelte";
import "./lib/tokens.css";
import { notify, registerCommand, shell } from "./lib/shell.svelte";
import { applyTheme, loadTheme, saveTheme, type Theme } from "./lib/theme";

applyTheme(loadTheme(localStorage));

for (const theme of ["system", "light", "dark"] as const satisfies readonly Theme[]) {
  registerCommand({
    id: `theme-${theme}`,
    title: `Theme: ${theme[0]?.toUpperCase()}${theme.slice(1)}`,
    run: () => {
      saveTheme(localStorage, theme);
      applyTheme(theme);
    },
  });
}

registerCommand({
  id: "accounts",
  title: "Accounts",
  run: () => {
    shell.sheet = "accounts";
  },
});

registerCommand({
  id: "about",
  title: "About Stillpost",
  run: async () => {
    try {
      const info = await invoke<{ name: string; version: string }>("core_info");
      notify(`${info.name} ${info.version}`);
    } catch {
      notify("The core is not reachable outside the Stillpost window");
    }
  },
});

const target = document.getElementById("app");
if (!target) throw new Error("missing #app element");
mount(App, { target });
