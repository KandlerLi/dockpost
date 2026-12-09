import type { Mailbox } from "@stillpost/sdk";
import { describe, expect, it } from "vitest";

import { NO_SETTINGS, arrange, iconOf, moveBefore } from "./folders";

const folder = (id: string, sortOrder: number, role: Mailbox["role"] = null): Mailbox => ({
  id,
  name: id,
  parent: null,
  role,
  sortOrder,
  total: 0,
  unread: 0,
});

const folders = [folder("trash", 9, "trash"), folder("inbox", 1, "inbox"), folder("work", 5)];
const ids = (list: Mailbox[]) => list.map((f) => f.id);

describe("folder arrangement", () => {
  it("follows the server's order until the user names one", () => {
    expect(ids(arrange(folders, NO_SETTINGS))).toEqual(["inbox", "work", "trash"]);
  });

  it("puts the user's order first and new folders after it", () => {
    const settings = { ...NO_SETTINGS, order: ["work", "inbox"] };
    expect(ids(arrange(folders, settings))).toEqual(["work", "inbox", "trash"]);
  });

  it("moves a folder before another or to the end", () => {
    expect(moveBefore(["a", "b", "c"], "c", "a")).toEqual(["c", "a", "b"]);
    expect(moveBefore(["a", "b", "c"], "a", null)).toEqual(["b", "c", "a"]);
  });

  it("gives system folders an icon by role unless the user chose one", () => {
    expect(iconOf(folders[0]!, NO_SETTINGS)).toBe("trash");
    expect(iconOf(folders[2]!, NO_SETTINGS)).toBe("folder");
    expect(iconOf(folders[2]!, { ...NO_SETTINGS, icons: { work: "briefcase" } })).toBe("briefcase");
  });
});
