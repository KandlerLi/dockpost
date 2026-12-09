/**
 * The add-on SDK: what an add-on view uses to reach the core. Calls are checked
 * against the permissions in the add-on's manifest; refused calls reject.
 */

import { type ErrorInfo, PROTOCOL, isConnect, type ReadyMessage, type Request, type ShellMessage } from "./protocol";

export { type Catalogs, errorText, resolveLanguage, translate } from "./i18n";
export type { ErrorInfo } from "./protocol";

/** How a core call rejects; `code` is stable, see ErrorInfo. */
export class StillpostError extends Error implements ErrorInfo {
  readonly code: string;
  readonly values: Record<string, string>;

  constructor(info: ErrorInfo) {
    super(info.message);
    this.name = "StillpostError";
    this.code = info.code;
    this.values = info.values ?? {};
  }
}

export interface Account {
  id: string;
  name: string;
  server: string;
}

export interface Mailbox {
  id: string;
  name: string;
  parent: string | null;
  role: "inbox" | "archive" | "drafts" | "sent" | "junk" | "trash" | null;
  sortOrder: number;
  total: number;
  unread: number;
}

export interface Address {
  name: string | null;
  email: string;
}

export interface Email {
  id: string;
  thread: string;
  mailboxes: string[];
  flags: { seen: boolean; flagged: boolean; answered: boolean; draft: boolean };
  from: Address[];
  to: Address[];
  subject: string;
  /** RFC 3339. */
  receivedAt: string;
  preview: string;
  size: number;
  hasAttachment: boolean;
}

export interface EmailPage {
  account: string;
  mailbox: string;
  offset?: number;
  limit?: number;
}

export interface EmailRef {
  account: string;
  email: string;
}

/** A message rendered for display: load `url` into an iframe with `sandbox=""`. */
export interface RenderedMessage {
  url: string;
  /** The message has remote images that were not loaded. */
  remoteBlocked: boolean;
  /** The sender is trusted with remote images. */
  remoteAllowed: boolean;
}

/** Changes to one email; leave out what stays as it is. Moving replaces `mailboxes`. */
export interface EmailUpdate extends EmailRef {
  mailboxes?: string[];
  seen?: boolean;
  flagged?: boolean;
}

export interface Recipient {
  name?: string | null;
  email: string;
}

/** A text message being written. */
export interface OutgoingMessage {
  to: Recipient[];
  cc?: Recipient[];
  bcc?: Recipient[];
  subject: string;
  text: string;
  /** The email this one answers, for the thread headers. */
  replyToEmail?: string | null;
}

/** A draft kept on this device; `saved` once the server has its latest version. */
export interface Draft {
  id: string;
  message: OutgoingMessage;
  saved: boolean;
  /** Its copy among the server's emails, if saved. */
  remoteId: string | null;
}

/** A message waiting to be sent. A `failed` one was refused and waits for the user. */
export interface QueuedMessage {
  id: number;
  subject: string;
  to: Recipient[];
  attempts: number;
  error: ErrorInfo | null;
  failed: boolean;
}

/** An entry in the shell's command palette; `shortcut` is only shown, the view handles it. */
export interface Command {
  id: string;
  title: string;
  shortcut?: string;
}

export interface Events {
  /** An account finished a sync; `error` is null when it succeeded. */
  "mail.synced": { account: string; error: ErrorInfo | null };
  /** The user ran one of this view's commands from the palette. */
  command: { id: string };
  /** The user chose another language; already resolved against the add-on's languages. */
  language: { language: string };
}

export interface Stillpost {
  /** The language to show, one of the manifest's `languages`. Changes come as `language` events. */
  readonly language: string;
  mail: {
    accounts(): Promise<Account[]>;
    mailboxes(account: string): Promise<Mailbox[]>;
    /** One page of a mailbox, newest first. */
    emails(page: EmailPage): Promise<Email[]>;
    /** The message body, sanitized; null if the server no longer has it. Needs `mail:read`. */
    message(ref: EmailRef): Promise<RenderedMessage | null>;
    /** Loads remote images in this sender's messages from now on. Needs `mail:write`. */
    allowRemoteContent(ref: EmailRef): Promise<void>;
    /** Moves an email or sets its flags, on the server and in the cache. Needs `mail:write`. */
    update(update: EmailUpdate): Promise<void>;
    /** The drafts on this device, newest first. Needs `mail:read`. */
    drafts(account: string): Promise<Draft[]>;
    /** Keeps a draft here at once and on the server when reachable. Needs `mail:write`. */
    saveDraft(params: { account: string; draft?: string; message: OutgoingMessage }): Promise<{ id: string }>;
    discardDraft(params: { account: string; draft: string }): Promise<void>;
    /**
     * Sends a draft; `queued` means it waits in the outbox, such as while offline, and goes
     * out exactly once when the server is back. Needs `mail:send`.
     */
    send(params: { account: string; draft: string }): Promise<{ queued: boolean }>;
    outbox(account: string): Promise<QueuedMessage[]>;
    /** Tries a refused message again. Needs `mail:send`. */
    retrySend(params: { account: string; id: number }): Promise<void>;
    /** Turns a refused message back into a draft. Needs `mail:write`. */
    editSend(params: { account: string; id: number }): Promise<void>;
  };
  /** Settings of this add-on's own, kept by the core; no other add-on sees them. */
  storage: {
    /** The JSON value under `key`, or null. */
    get<T = unknown>(key: string): Promise<T | null>;
    /** Keeps `value` under `key`; null removes it. At most 1000 keys and 1 MiB in all. */
    set(key: string, value: unknown): Promise<void>;
  };
  shell: {
    /** Replaces this view's entries in the command palette; runs arrive as `command` events. */
    commands(commands: Command[]): Promise<void>;
  };
  on<E extends keyof Events>(name: E, listener: (data: Events[E]) => void): () => void;
}

/** Announces this view to the shell, waits for it to connect, then returns the client. */
export function connect(win: Window = window): Promise<Stillpost> {
  return new Promise((resolve) => {
    const onMessage = (event: MessageEvent) => {
      const port = event.ports[0];
      if (event.source !== win.parent || !isConnect(event.data) || !port) return;
      win.removeEventListener("message", onMessage);
      const stillpost = client(port, win.document.documentElement, event.data.language);
      // Keys pressed in the view never reach the shell, so the palette shortcut is passed on.
      win.addEventListener("keydown", (key) => {
        if ((key.ctrlKey || key.metaKey) && key.key.toLowerCase() === "k") {
          key.preventDefault();
          port.postMessage({ id: 0, method: "shell.palette", params: null } satisfies Request);
        }
      });
      resolve(stillpost);
    };
    win.addEventListener("message", onMessage);
    const ready: ReadyMessage = { type: "stillpost:ready", protocol: PROTOCOL };
    // The shell's origin differs from the view's opaque one, so "*" is the only target.
    win.parent.postMessage(ready, "*");
  });
}

/** A client over an already connected port; `root` receives the design tokens. */
export function client(port: MessagePort, root?: HTMLElement, language = "en"): Stillpost {
  let next = 1;
  const pending = new Map<number, { resolve(v: unknown): void; reject(e: Error): void }>();
  const listeners = new Map<string, Set<(data: unknown) => void>>();

  if (root) root.lang = language;
  port.onmessage = (event: MessageEvent<ShellMessage>) => {
    const message = event.data;
    switch (message.kind) {
      case "result":
        pending.get(message.id)?.resolve(message.result);
        pending.delete(message.id);
        break;
      case "error":
        pending.get(message.id)?.reject(new StillpostError(message.error));
        pending.delete(message.id);
        break;
      case "event":
        if (message.name === "language") {
          language = (message.data as { language: string }).language;
          if (root) root.lang = language;
        }
        listeners.get(message.name)?.forEach((listener) => listener(message.data));
        break;
      case "tokens":
        if (root) {
          for (const [name, value] of Object.entries(message.tokens)) {
            root.style.setProperty(name, value);
          }
          root.style.colorScheme = message.scheme;
        }
        break;
    }
  };

  function call<R>(method: string, params: unknown = null): Promise<R> {
    const id = next++;
    return new Promise<R>((resolve, reject) => {
      pending.set(id, { resolve: (v) => resolve(v as R), reject });
      port.postMessage({ id, method, params } satisfies Request);
    });
  }

  return {
    get language() {
      return language;
    },
    mail: {
      accounts: () => call("mail.accounts"),
      mailboxes: (account) => call("mail.mailboxes", { account }),
      emails: (page) => call("mail.emails", page),
      message: (ref) => call("mail.message", ref),
      allowRemoteContent: (ref) => call("mail.allowRemoteContent", ref),
      update: (update) => call("mail.update", update),
      drafts: (account) => call("mail.drafts", { account }),
      saveDraft: (params) => call("mail.saveDraft", params),
      discardDraft: (params) => call("mail.discardDraft", params),
      send: (params) => call("mail.send", params),
      outbox: (account) => call("mail.outbox", { account }),
      retrySend: (params) => call("mail.retrySend", params),
      editSend: (params) => call("mail.editSend", params),
    },
    storage: {
      get: (key) => call("storage.get", { key }),
      set: (key, value) => call("storage.set", { key, value: value ?? null }),
    },
    shell: {
      commands: (commands) => call("shell.commands", commands),
    },
    on(name, listener) {
      const set = listeners.get(name) ?? new Set();
      listeners.set(name, set);
      const wrapped = listener as (data: unknown) => void;
      set.add(wrapped);
      return () => set.delete(wrapped);
    },
  };
}
