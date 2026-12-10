import type { ShellMessage } from "@stillpost/sdk/protocol";

import type { AddonView } from "./addons";
import type { Command } from "./commands";

/** An add-on's entry in the rail, the docking point for switching between add-ons. */
export interface RailEntry {
  id: string;
  title: string;
  icon: string | null;
}

export const shell = $state({
  views: [] as AddonView[],
  rail: [] as RailEntry[],
  active: null as string | null,
  commands: [] as Command[],
  paletteOpen: false,
  sheet: null as "accounts" | "settings" | null,
  notice: null as string | null,
  /** Counts installs and uninstalls, so the views are listed again. */
  addonsChanged: 0,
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

const senders = new Map<string, (message: ShellMessage) => void>();
const waiting = new Map<string, ShellMessage[]>();

/** Registers a connected view's sender and hands it what waited for it. Returns the undo. */
export function connected(view: string, send: (message: ShellMessage) => void): () => void {
  senders.set(view, send);
  for (const message of waiting.get(view) ?? []) send(message);
  waiting.delete(view);
  return () => senders.delete(view);
}

/** Sends a view a message now, or once it connects. */
export function deliver(view: string, message: ShellMessage): void {
  const send = senders.get(view);
  if (send) send(message);
  else waiting.set(view, [...(waiting.get(view) ?? []), message]);
}
