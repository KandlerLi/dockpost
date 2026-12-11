/**
 * The add-on SDK: what an add-on view uses to reach the core. Calls are checked
 * against the permissions in the add-on's manifest; refused calls reject.
 */
import { PROTOCOL, isConnect } from "./protocol.js";
export { errorText, resolveLanguage, translate } from "./i18n.js";
/** How a core call rejects; `code` is stable, see ErrorInfo. */
export class DockpostError extends Error {
    code;
    values;
    constructor(info) {
        super(info.message);
        this.name = "DockpostError";
        this.code = info.code;
        this.values = info.values ?? {};
    }
}
/** The sender and preview of an email, as a note for what an action makes from it. */
export function emailNote(email) {
    const from = email.from.map((a) => (a.name ? `${a.name} <${a.email}>` : a.email)).join(", ");
    return `${from}\n\n${email.preview}`.trim();
}
/** Announces this view to the shell, waits for it to connect, then returns the client. */
export function connect(win = window) {
    return new Promise((resolve) => {
        const onMessage = (event) => {
            const port = event.ports[0];
            if (event.source !== win.parent || !isConnect(event.data) || !port)
                return;
            win.removeEventListener("message", onMessage);
            const dockpost = client(port, win.document.documentElement, event.data.language);
            if (import.meta.env?.VITE_MEASURE) {
                // The bare MessagePort hop, away from start-up: calls only the shell answers.
                setTimeout(async () => {
                    for (let i = 0; i < 30; i++)
                        await dockpost.actions.list("email");
                }, 5000 + Math.random() * 5000);
            }
            // Keys pressed in the view never reach the shell, so the palette shortcut is passed on.
            win.addEventListener("keydown", (key) => {
                if ((key.ctrlKey || key.metaKey) && key.key.toLowerCase() === "k") {
                    key.preventDefault();
                    port.postMessage({ id: 0, method: "shell.palette", params: null });
                }
            });
            resolve(dockpost);
        };
        win.addEventListener("message", onMessage);
        const ready = { type: "dockpost:ready", protocol: PROTOCOL };
        // The shell's origin differs from the view's opaque one, so "*" is the only target.
        win.parent.postMessage(ready, "*");
    });
}
/** A client over an already connected port; `root` receives the design tokens. */
export function client(port, root, language = "en") {
    let next = 1;
    const pending = new Map();
    const listeners = new Map();
    if (root)
        root.lang = language;
    port.onmessage = (event) => {
        const message = event.data;
        switch (message.kind) {
            case "result":
                pending.get(message.id)?.resolve(message.result);
                pending.delete(message.id);
                break;
            case "error":
                pending.get(message.id)?.reject(new DockpostError(message.error));
                pending.delete(message.id);
                break;
            case "event":
                if (message.name === "language") {
                    language = message.data.language;
                    if (root)
                        root.lang = language;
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
    function call(method, params = null) {
        const id = next++;
        const sent = performance.now();
        return new Promise((resolve, reject) => {
            pending.set(id, { resolve: (v) => resolve(v), reject });
            // A JSON copy: the shell forwards JSON anyway, and reactive proxies (Svelte's $state) cannot be cloned.
            port.postMessage({ id, method, params: JSON.parse(JSON.stringify(params ?? null)) });
        }).finally(() => {
            // Only in builds made with VITE_MEASURE=1, for docs/decisions/0006; removed otherwise.
            if (import.meta.env?.VITE_MEASURE && method !== "shell.measure") {
                void call("shell.measure", { id, ms: performance.now() - sent }).catch(() => { });
            }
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
        calendar: {
            calendars: () => call("calendar.calendars"),
            events: (range) => call("calendar.events", range),
            create: (params) => call("calendar.create", params),
            update: (params) => call("calendar.update", params),
            remove: (params) => call("calendar.remove", params),
        },
        tasks: {
            lists: () => call("tasks.lists"),
            tasks: (query) => call("tasks.tasks", query ?? {}),
            create: (params) => call("tasks.create", params),
            update: (params) => call("tasks.update", params),
            remove: (params) => call("tasks.remove", params),
        },
        storage: {
            get: (key) => call("storage.get", { key }),
            set: (key, value) => call("storage.set", { key, value: value ?? null }),
        },
        shell: {
            commands: (commands) => call("shell.commands", commands),
        },
        actions: {
            list: (kind) => call("actions.list", { kind }),
            invoke: (action, data) => call("actions.invoke", { addon: action.addon, id: action.id, data }),
        },
        on(name, listener) {
            const set = listeners.get(name) ?? new Set();
            listeners.set(name, set);
            const wrapped = listener;
            set.add(wrapped);
            return () => set.delete(wrapped);
        },
    };
}
