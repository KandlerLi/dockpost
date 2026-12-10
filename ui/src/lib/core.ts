import { errorText } from "@stillpost/sdk/i18n";
import type { ErrorInfo } from "@stillpost/sdk/protocol";
import { Channel, invoke } from "@tauri-apps/api/core";

import { type AddonView, type CoreCall, isErrorInfo } from "./addons";
import { t } from "./i18n.svelte";

export interface AccountView {
  id: string;
  name: string;
  server: string;
  /** The contracts it offers, such as `mail.store`, and whether the user uses each. */
  contracts: { name: string; enabled: boolean }[];
}

export interface MailboxView {
  name: string;
  role: string | null;
  total: number;
  unread: number;
}

export const listAccounts = () => invoke<AccountView[]>("list_accounts");

/** A server a provider can serve for an address, and the ways to sign in to it. */
export interface Service {
  provider: string;
  server: string;
  signIn: ("browser" | "password")[];
  /** Browser sign-in may need an identity provider from the user: the provider names none. */
  askIdentityProvider: boolean;
}

/** The servers the installed providers find for an email address or a server address. */
export const discoverAccount = (address: string) => invoke<Service[]>("discover_account", { address });

/** An installed provider that accounts can be set up with. */
export interface AccountProvider {
  id: string;
  signIn: Service["signIn"];
  askIdentityProvider: boolean;
}

/** The providers to pick from when discovery finds nothing. */
export const accountProviders = () => invoke<AccountProvider[]>("account_providers");

export const addAccount = (service: Service, username: string, password: string) =>
  invoke<AccountView>("add_account", { provider: service.provider, server: service.server, username, password });

export const addAccountOAuth = (service: Service, issuer: string, clientId: string) =>
  invoke<AccountView>("add_account_oauth", {
    provider: service.provider,
    server: service.server,
    issuer: issuer.trim() || null,
    clientId: clientId.trim() || null,
  });

/** Switches one of an account's contracts on or off. */
export const setContract = (id: string, contract: string, enabled: boolean) =>
  invoke<void>("set_contract", { id, contract, enabled });

export const removeAccount = (id: string) => invoke<void>("remove_account", { id });

/** The cached mailboxes; the core syncs them in the background. */
export const listMailboxes = (id: string) => invoke<MailboxView[]>("list_mailboxes", { id });

/** A background sync of one account finished: `error` is null when it succeeded. */
export interface SyncEvent {
  account: string;
  error: ErrorInfo | null;
}

const syncListeners = new Set<(event: SyncEvent) => void>();
let syncChannel: Promise<void> | undefined;

/** Hands every sync event to `listener` until the returned function is called. */
export function onSyncEvents(listener: (event: SyncEvent) => void): () => void {
  syncListeners.add(listener);
  if (!syncChannel) {
    const channel = new Channel<SyncEvent>();
    channel.onmessage = (event) => syncListeners.forEach((l) => l(event));
    syncChannel = invoke<void>("sync_events", { channel }).catch(() => {
      syncChannel = undefined;
    });
  }
  return () => syncListeners.delete(listener);
}

/** Writes a line to the app's terminal; only builds made with VITE_MEASURE=1 call it. */
export interface AvailableUpdate {
  version: string;
  notes: string | null;
}

/** A newer release, or null; the next call to updateInstall installs it and restarts. */
export const updateCheck = () => invoke<AvailableUpdate | null>("update_check");
export const updateInstall = () => invoke<void>("update_install");

export const measureLog = (line: string) => void invoke("measure_log", { line }).catch(() => {});

export const listAddonViews = () => invoke<AddonView[]>("list_addon_views");

/** What a package asks for, compared with the installed version. */
export interface AddonSummary {
  id: string;
  version: string;
  title: string;
  provides: string[];
  permissions: string[];
  network: string[];
  actions: string[];
  signsIn: boolean;
  installed: string | null;
  newPermissions: string[];
  newNetwork: string[];
  signed: boolean;
  key: string | null;
  keyChanged: boolean;
}

export interface InstalledAddon {
  id: string;
  version: string;
  title: string;
  builtIn: boolean;
  /** Its author's key was revoked in the registry. */
  revoked: boolean;
}

/** The add-on registry's index; see docs/decisions/0007. */
export interface RegistryIndex {
  addons: {
    id: string;
    name: string;
    description: string;
    key: string;
    source: string;
    versions: { version: string; permissions: string[]; network: string[]; verified: boolean }[];
  }[];
}

export const listAddons = () => invoke<InstalledAddon[]>("list_addons");
export const inspectAddon = (bytes: Uint8Array) => invoke<AddonSummary>("inspect_addon", bytes);
export const installAddon = (bytes: Uint8Array) => invoke<void>("install_addon", bytes);
export const uninstallAddon = (id: string) => invoke<void>("uninstall_addon", { id });
export const registryIndex = () => invoke<RegistryIndex>("registry_index");
/** A listed package, already checked against the index. */
export const registryDownload = (id: string, version: string) =>
  invoke<ArrayBuffer>("registry_download", { id, version }).then((bytes) => new Uint8Array(bytes));

export const addonCall: CoreCall = (addon, method, params) =>
  invoke("addon_call", { addon, method, params: params ?? null });

/** What to show for a rejected core call, in the user's language where the shell knows the code. */
export function errorMessage(error: unknown): string {
  if (typeof error === "string" || isErrorInfo(error)) return errorText(t, error);
  return t("core.unreachable");
}

export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

/** A link clicked in a message, for the user to confirm before it opens. */
export interface ClickedLink {
  url: string;
  /** The domain uses international letters, which can imitate another domain. */
  lookalike: boolean;
}

/** Hands every link clicked in a message to `listener`; the latest listener wins. */
export function onLinkClicked(listener: (link: ClickedLink) => void): Promise<void> {
  const channel = new Channel<ClickedLink>();
  channel.onmessage = listener;
  return invoke<void>("link_events", { channel });
}

export const openLink = (url: string) => invoke<void>("open_link", { url });
