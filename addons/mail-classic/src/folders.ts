import type { Mailbox } from "@stillpost/sdk";

import type { IconName } from "./icons";

/** How the user arranged one account's folders. Kept in the add-on's storage. */
export interface FolderSettings {
  order: string[];
  hidden: string[];
  icons: Record<string, IconName>;
}

export const NO_SETTINGS: FolderSettings = { order: [], hidden: [], icons: {} };

export const settingsKey = (account: string) => `folders:${account}`;

const ROLE_ICONS: Record<NonNullable<Mailbox["role"]>, IconName> = {
  inbox: "inbox",
  archive: "archive",
  drafts: "pencil",
  sent: "send",
  junk: "ban",
  trash: "trash",
};

export const iconOf = (folder: Mailbox, settings: FolderSettings): IconName =>
  settings.icons[folder.id] ?? (folder.role ? ROLE_ICONS[folder.role] : "folder");

/** The folders in the user's order; folders it does not name yet follow in the server's order. */
export function arrange(folders: readonly Mailbox[], settings: FolderSettings): Mailbox[] {
  const server = [...folders].sort((a, b) => a.sortOrder - b.sortOrder || a.name.localeCompare(b.name));
  const position = (folder: Mailbox) => {
    const mine = settings.order.indexOf(folder.id);
    return mine === -1 ? settings.order.length + server.indexOf(folder) : mine;
  };
  return server.sort((a, b) => position(a) - position(b));
}

/** `order` with `id` moved to where `before` is, or to the end. */
export function moveBefore(order: readonly string[], id: string, before: string | null): string[] {
  const rest = order.filter((o) => o !== id);
  const at = before === null ? -1 : rest.indexOf(before);
  return at === -1 ? [...rest, id] : [...rest.slice(0, at), id, ...rest.slice(at)];
}
