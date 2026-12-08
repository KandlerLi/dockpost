import { Channel, invoke } from "@tauri-apps/api/core";

export interface AccountView {
  id: string;
  name: string;
  server: string;
}

export interface MailboxView {
  name: string;
  role: string | null;
  total: number;
  unread: number;
}

export const listAccounts = () => invoke<AccountView[]>("list_accounts");

export const addJmapAccount = (server: string, username: string, password: string) =>
  invoke<AccountView>("add_jmap_account", { server, username, password });

export const addJmapAccountOAuth = (server: string, issuer: string, clientId: string) =>
  invoke<AccountView>("add_jmap_account_oauth", {
    server,
    issuer: issuer.trim() || null,
    clientId: clientId.trim() || null,
  });

export const removeAccount = (id: string) => invoke<void>("remove_account", { id });

/** The cached mailboxes; the core syncs them in the background. */
export const listMailboxes = (id: string) => invoke<MailboxView[]>("list_mailboxes", { id });

/** A background sync of one account finished: `error` is null when it succeeded. */
export interface SyncEvent {
  account: string;
  error: string | null;
}

/** Hands every sync event to `onEvent`; a later call replaces the earlier listener. */
export function onSyncEvents(onEvent: (event: SyncEvent) => void): Promise<void> {
  const channel = new Channel<SyncEvent>();
  channel.onmessage = onEvent;
  return invoke("sync_events", { channel });
}

/** The message of a rejected core call: the core sends plain strings. */
export function errorMessage(error: unknown): string {
  return typeof error === "string" ? error : "The core is not reachable outside the Stillpost window";
}

export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}
