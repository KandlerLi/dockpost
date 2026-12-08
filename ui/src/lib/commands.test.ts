import { describe, expect, it } from "vitest";

import { type Command, filterCommands, shortcutLabel } from "./commands";
import { loadTheme } from "./theme";

const command = (id: string, title: string): Command => ({ id, title, run: () => {} });

describe("filterCommands", () => {
  const commands = [
    command("theme-dark", "Theme: Dark"),
    command("theme-light", "Theme: Light"),
    command("about", "About Stillpost"),
  ];

  it("returns everything for an empty query", () => {
    expect(filterCommands(commands, "  ")).toEqual(commands);
  });

  it("matches every word, case-insensitively, in any order", () => {
    expect(filterCommands(commands, "DARK theme").map((c) => c.id)).toEqual(["theme-dark"]);
    expect(filterCommands(commands, "post")).toEqual([commands[2]]);
    expect(filterCommands(commands, "dark about")).toEqual([]);
  });
});

describe("shortcutLabel", () => {
  it("uses the command key on Apple platforms and Ctrl elsewhere", () => {
    expect(shortcutLabel("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)")).toBe("⌘ K");
    expect(shortcutLabel("Mozilla/5.0 (X11; Linux x86_64)")).toBe("Ctrl K");
  });
});

describe("loadTheme", () => {
  it("falls back to the system theme for missing or unknown values", () => {
    expect(loadTheme({ getItem: () => "dark" })).toBe("dark");
    expect(loadTheme({ getItem: () => null })).toBe("system");
    expect(loadTheme({ getItem: () => "neon" })).toBe("system");
  });
});
