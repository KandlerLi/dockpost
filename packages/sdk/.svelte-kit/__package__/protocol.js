/**
 * The messages between the shell and an add-on view. The view announces itself
 * with `ready`; the shell answers with a MessagePort in `connect`, and everything
 * else goes over that port.
 */
export const PROTOCOL = 1;
export function isConnect(data) {
    return (typeof data === "object" &&
        data !== null &&
        data.type === "dockpost:connect" &&
        data.protocol === PROTOCOL);
}
export function isReady(data) {
    return (typeof data === "object" &&
        data !== null &&
        data.type === "dockpost:ready" &&
        data.protocol === PROTOCOL);
}
