import type { Task, TaskList } from "@stillpost/sdk";
import { describe, expect, it } from "vitest";

import { dueState, shown, targetList } from "./tasks";

const task = (id: string, list: string, due: string | null, done = false): Task => ({
  account: "a1",
  id,
  list,
  title: id,
  notes: "",
  due,
  done,
  important: false,
});

const tasks = [
  task("rent", "l1", "2026-12-14"),
  task("overdue", "l2", "2026-12-01"),
  task("later", "l1", "2026-12-20"),
  task("someday", "l1", null),
  task("done", "l1", "2026-12-10", true),
];

describe("the tasks module's logic", () => {
  it("shows what is due by today across lists, overdue included", () => {
    expect(shown(tasks, { kind: "today" }, "2026-12-14", true).map((t) => t.id)).toEqual(["rent", "overdue"]);
  });

  it("shows one list, finished tasks last and only when asked for", () => {
    const list = { kind: "list", account: "a1", id: "l1" } as const;

    expect(shown(tasks, list, "2026-12-14", false).map((t) => t.id)).toEqual(["rent", "later", "someday"]);
    expect(shown(tasks, list, "2026-12-14", true).map((t) => t.id).at(-1)).toBe("done");
  });

  it("marks due days against today", () => {
    expect(tasks.map((t) => dueState(t, "2026-12-14"))).toEqual(["today", "overdue", "later", null, "later"]);
  });

  it("adds to the open list, or else to the default one", () => {
    const lists: TaskList[] = [
      { account: "a1", id: "l2", name: "Groceries", isDefault: false },
      { account: "a1", id: "l1", name: "Tasks", isDefault: true },
    ];

    expect(targetList({ kind: "today" }, lists)?.id).toBe("l1");
    expect(targetList({ kind: "list", account: "a1", id: "l2" }, lists)?.id).toBe("l2");
  });
});
