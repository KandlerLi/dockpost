import { invoke } from "@tauri-apps/api/core";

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

export const refreshMailboxes = (id: string) => invoke<MailboxView[]>("refresh_mailboxes", { id });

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
