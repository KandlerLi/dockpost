import type { ErrorInfo, Request, ShellMessage } from "@stillpost/sdk/protocol";

/** An add-on view the core offers: where to load it and what it may do. */
export interface AddonView {
  id: string;
  version: string;
  /** The rail icon's URL. */
  icon: string | null;
  title: string;
  slot: string | null;
  url: string;
  permissions: string[];
  /** The languages its strings come in; always includes English. */
  languages: string[];
  /** What it does for other add-ons when they hand it data. */
  actions: ActionEntry[];
}

/** An action from a view's manifest. */
export interface ActionEntry {
  id: string;
  title: string;
  /** `title` in other languages, by language tag. */
  titles: Record<string, string>;
  accepts: "email";
}

/** An action as the calling view sees it. */
export interface OfferedAction {
  addon: string;
  id: string;
  title: string;
}

/** The actions other views offer for `kind`, titled in `language`. */
export function offeredActions(views: AddonView[], kind: unknown, language: string, caller: string): OfferedAction[] {
  const primary = language.split("-")[0] ?? language;
  return views
    .filter((view) => view.id !== caller)
    .flatMap((view) =>
      view.actions
        .filter((action) => action.accepts === kind)
        .map((action) => ({
          addon: view.id,
          id: action.id,
          title: action.titles[language] ?? action.titles[primary] ?? action.title,
        })),
    );
}

/** Whether semver `a` is newer than `b`; pre-releases count as their release. */
export function isNewer(a: string, b: string): boolean {
  const parts = (v: string) => (v.split(/[-+]/)[0] ?? "").split(".").map(Number);
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < 3; i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  return false;
}

/** The most data one invocation carries, as JSON. */
const MAX_ACTION_DATA = 64 * 1024;

const isString = (value: unknown) => typeof value === "string";

/** What each kind of data must hold; more is passed on as it is. */
const SHAPES: Record<ActionEntry["accepts"], (data: Record<string, unknown>) => boolean> = {
  email: (data) =>
    ["account", "email", "subject", "receivedAt", "preview"].every((key) => isString(data[key])) &&
    Array.isArray(data.from),
};

/** Checks an `actions.invoke` call against the views: the target, its kind and the data. */
export function checkedInvocation(views: AddonView[], params: unknown): { addon: string; id: string; data: unknown } {
  const { addon, id, data } = (params ?? {}) as Record<string, unknown>;
  const action = views.find((view) => view.id === addon)?.actions.find((a) => a.id === id);
  if (!action || !isString(addon) || !isString(id)) throw `no add-on offers the action ${String(addon)}/${String(id)}`;
  if (typeof data !== "object" || data === null || JSON.stringify(data).length > MAX_ACTION_DATA) {
    throw `an action takes an object of at most ${MAX_ACTION_DATA} bytes`;
  }
  if (!SHAPES[action.accepts](data as Record<string, unknown>)) throw `${id} takes ${action.accepts} data`;
  return { addon, id, data };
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
export function serve(port: MessagePort, addon: string, call: CoreCall, measure?: (line: string) => void) {
  const send = (message: ShellMessage) => port.postMessage(message);
  /** The shell's own time and the result's size per request, until the view reports its round trip. */
  const timings = new Map<number, { method: string; shell: number; bytes: number }>();
  port.onmessage = async (event: MessageEvent<Request>) => {
    const { id, method, params } = event.data;
    if (typeof id !== "number" || typeof method !== "string") return;
    if (measure && method === "shell.measure") {
      const { id: of, ms } = params as { id: number; ms: number };
      const t = timings.get(of);
      timings.delete(of);
      if (t) {
        const ports = (ms - t.shell).toFixed(2);
        measure(`call ${addon} ${t.method} roundtrip=${ms.toFixed(2)} shell=${t.shell.toFixed(2)} ports=${ports} bytes=${t.bytes}`);
      }
      send({ kind: "result", id, result: null });
      return;
    }
    const started = performance.now();
    try {
      const result = await call(addon, method, params);
      if (measure) timings.set(id, { method, shell: performance.now() - started, bytes: JSON.stringify(result ?? null).length });
      send({ kind: "result", id, result });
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

/**
 * Whether installing needs the user's consent: a new add-on, an update that asks for more,
 * one signed by another key than the installed version, or any unsigned package.
 */
export const needsConsent = (summary: {
  installed: string | null;
  newPermissions: string[];
  newNetwork: string[];
  signed: boolean;
  keyChanged: boolean;
}) =>
  summary.installed === null ||
  summary.newPermissions.length > 0 ||
  summary.newNetwork.length > 0 ||
  summary.keyChanged ||
  !summary.signed;
