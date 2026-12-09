import { invoke } from "@tauri-apps/api/core";
import { mount } from "svelte";

import App from "./App.svelte";
import "./lib/tokens.css";
import { t } from "./lib/i18n.svelte";
import { notify, registerCommand, shell } from "./lib/shell.svelte";
import { applyTheme, loadTheme, saveTheme, type Theme } from "./lib/theme";

applyTheme(loadTheme(localStorage));

for (const theme of ["system", "light", "dark"] as const satisfies readonly Theme[]) {
  registerCommand({
    id: `theme-${theme}`,
    get title() {
      return t("command.theme", { theme: t(`theme.${theme}`) });
    },
    run: () => {
      saveTheme(localStorage, theme);
      applyTheme(theme);
    },
  });
}

registerCommand({
  id: "accounts",
  get title() {
    return t("command.accounts");
  },
  run: () => {
    shell.sheet = "accounts";
  },
});

registerCommand({
  id: "settings",
  get title() {
    return t("command.settings");
  },
  run: () => {
    shell.sheet = "settings";
  },
});

registerCommand({
  id: "about",
  get title() {
    return t("command.about");
  },
  run: async () => {
    try {
      const info = await invoke<{ name: string; version: string }>("core_info");
      notify(`${info.name} ${info.version}`);
    } catch {
      notify(t("core.unreachable"));
    }
  },
});

const target = document.getElementById("app");
if (!target) throw new Error("missing #app element");
mount(App, { target });
