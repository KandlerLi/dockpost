import type { ErrorInfo, Request, ShellMessage } from "@stillpost/sdk/protocol";

/** An add-on view the core offers: where to load it and what it may do. */
export interface AddonView {
  id: string;
  title: string;
  slot: string | null;
  url: string;
  permissions: string[];
  /** The languages its strings come in; always includes English. */
  languages: string[];
}

/** Calls a core function on an add-on's behalf; the core checks its permissions. */
export type CoreCall = (addon: string, method: string, params: unknown) => Promise<unknown>;

/** The design tokens handed to add-on views. */
export const TOKENS = [
  "--paper",
  "--surface",
  "--ink",
  "--muted",
  "--line",
  "--hover",
  "--accent",
  "--accent-ink",
  "--shadow",
  "--radius",
  "--ease",
  "--fast",
] as const;

/** A palette entry a view asked for, after checking its shape. */
export interface ViewCommand {
  id: string;
  title: string;
  shortcut?: string;
}

const MAX_COMMANDS = 50;

/** Checks a view's `shell.commands` call: strings only, bounded in number and length. */
export function viewCommands(params: unknown): ViewCommand[] {
  if (!Array.isArray(params) || params.length > MAX_COMMANDS) {
    throw `shell.commands takes a list of at most ${MAX_COMMANDS} commands`;
  }
  return params.map((command: Partial<Record<keyof ViewCommand, unknown>> | null) => {
    const { id, title, shortcut } = command ?? {};
    if (typeof id !== "string" || typeof title !== "string" || !["string", "undefined"].includes(typeof shortcut)) {
      throw "a command needs a string id and title, and an optional string shortcut";
    }
    return { id, title: title.slice(0, 80), shortcut: (shortcut as string | undefined)?.slice(0, 20) };
  });
}

/** Answers an add-on view's calls on `port`. Returns a function that sends it messages. */
export function serve(port: MessagePort, addon: string, call: CoreCall) {
  const send = (message: ShellMessage) => port.postMessage(message);
  port.onmessage = async (event: MessageEvent<Request>) => {
    const { id, method, params } = event.data;
    if (typeof id !== "number" || typeof method !== "string") return;
    try {
      send({ kind: "result", id, result: await call(addon, method, params) });
    } catch (error) {
      send({ kind: "error", id, error: errorInfo(error) });
    }
  };
  return send;
}

export function isErrorInfo(error: unknown): error is ErrorInfo {
  return typeof error === "object" && error !== null && "code" in error && "message" in error;
}

/** The core rejects with an ErrorInfo; the shell's own checks throw strings. */
function errorInfo(error: unknown): ErrorInfo {
  if (isErrorInfo(error)) return error;
  return { code: "shell", message: typeof error === "string" ? error : String(error), values: {} };
}

export function tokens(style: CSSStyleDeclaration): ShellMessage {
  const values = Object.fromEntries(TOKENS.map((name) => [name, style.getPropertyValue(name).trim()]));
  const scheme = style.getPropertyValue("color-scheme").trim() === "dark" ? "dark" : "light";
  return { kind: "tokens", tokens: values, scheme };
}
