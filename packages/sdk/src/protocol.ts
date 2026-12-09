/**
 * The messages between the shell and an add-on view. The view announces itself
 * with `ready`; the shell answers with a MessagePort in `connect`, and everything
 * else goes over that port.
 */

export const PROTOCOL = 1;

/** Posted by the view to its parent once the SDK listens for `connect`. */
export interface ReadyMessage {
  type: "stillpost:ready";
  protocol: typeof PROTOCOL;
}

/** Posted by the shell to the view's window, with the port as its only transfer. */
export interface ConnectMessage {
  type: "stillpost:connect";
  protocol: typeof PROTOCOL;
  /** The user's language, resolved against the add-on's `languages`. */
  language: string;
}

/** A call from the view to a core function. */
export interface Request {
  id: number;
  method: string;
  params: unknown;
}

/**
 * A failed call: `code` is stable and meant for translations, `values` are what `message`
 * names, and `message` is the English text for codes a translation does not know.
 */
export interface ErrorInfo {
  code: string;
  message: string;
  values: Record<string, string>;
}

export type ShellMessage =
  | { kind: "result"; id: number; result: unknown }
  | { kind: "error"; id: number; error: ErrorInfo }
  | { kind: "event"; name: string; data: unknown }
  | { kind: "tokens"; tokens: Record<string, string>; scheme: "light" | "dark" };

export function isConnect(data: unknown): data is ConnectMessage {
  return (
    typeof data === "object" &&
    data !== null &&
    (data as ConnectMessage).type === "stillpost:connect" &&
    (data as ConnectMessage).protocol === PROTOCOL
  );
}

export function isReady(data: unknown): data is ReadyMessage {
  return (
    typeof data === "object" &&
    data !== null &&
    (data as ReadyMessage).type === "stillpost:ready" &&
    (data as ReadyMessage).protocol === PROTOCOL
  );
}
