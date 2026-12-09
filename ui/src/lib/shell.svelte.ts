import type { Command } from "./commands";

/** An add-on's entry in the rail, the docking point for switching between add-ons. */
export interface RailEntry {
  id: string;
  title: string;
}

export const shell = $state({
  rail: [] as RailEntry[],
  active: null as string | null,
  commands: [] as Command[],
  paletteOpen: false,
  sheet: null as "accounts" | "settings" | null,
  notice: null as string | null,
});

export function registerCommand(command: Command): void {
  shell.commands = [...shell.commands.filter((c) => c.id !== command.id), command];
}

/** Removes every command whose id starts with `prefix`, such as a view's. */
export function unregisterCommands(prefix: string): void {
  shell.commands = shell.commands.filter((c) => !c.id.startsWith(prefix));
}

let noticeTimer: ReturnType<typeof setTimeout> | undefined;

export function notify(message: string): void {
  shell.notice = message;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => (shell.notice = null), 4000);
}
