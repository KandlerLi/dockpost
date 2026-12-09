import type { Task, TaskList } from "@stillpost/sdk";

/** What the main pane shows: the tasks due by today, or one list. */
export type Selection = { kind: "today" } | { kind: "list"; account: string; id: string };

const pad = (n: number) => String(n).padStart(2, "0");

/** A local date as `2026-12-24`. */
export function isoDate(date: Date): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** The tasks a selection shows; done ones only when asked for, after the open ones. */
export function shown(tasks: Task[], selection: Selection, today: string, withDone: boolean): Task[] {
  const picked = tasks.filter((task) => {
    if (task.done && !withDone) return false;
    if (selection.kind === "today") return !task.done && task.due !== null && task.due <= today;
    return task.account === selection.account && task.list === selection.id;
  });
  return picked.sort((a, b) => Number(a.done) - Number(b.done));
}

/** How a due day reads against today. */
export function dueState(task: Task, today: string): "overdue" | "today" | "later" | null {
  if (!task.due) return null;
  if (task.done) return "later";
  return task.due < today ? "overdue" : task.due === today ? "today" : "later";
}

/** Where a new task goes: the open list, or the first account's default list. */
export function targetList(selection: Selection, lists: TaskList[]): TaskList | undefined {
  if (selection.kind === "list") return lists.find((l) => l.account === selection.account && l.id === selection.id);
  return lists.find((l) => l.isDefault) ?? lists[0];
}
