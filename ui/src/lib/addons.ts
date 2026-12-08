import type { Request, ShellMessage } from "@stillpost/sdk/protocol";

/** An add-on view the core offers: where to load it and what it may do. */
export interface AddonView {
  id: string;
  title: string;
  slot: string | null;
  url: string;
  permissions: string[];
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

/** Answers an add-on view's calls on `port`. Returns a function that sends it messages. */
export function serve(port: MessagePort, addon: string, call: CoreCall) {
  const send = (message: ShellMessage) => port.postMessage(message);
  port.onmessage = async (event: MessageEvent<Request>) => {
    const { id, method, params } = event.data;
    if (typeof id !== "number" || typeof method !== "string") return;
    try {
      send({ kind: "result", id, result: await call(addon, method, params) });
    } catch (error) {
      send({ kind: "error", id, error: typeof error === "string" ? error : String(error) });
    }
  };
  return send;
}

export function tokens(style: CSSStyleDeclaration): ShellMessage {
  const values = Object.fromEntries(TOKENS.map((name) => [name, style.getPropertyValue(name).trim()]));
  const scheme = style.getPropertyValue("color-scheme").trim() === "dark" ? "dark" : "light";
  return { kind: "tokens", tokens: values, scheme };
}
