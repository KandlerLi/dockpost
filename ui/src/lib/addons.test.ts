import { client } from "@stillpost/sdk";
import { describe, expect, it } from "vitest";

import { type AddonView, checkedInvocation, isNewer, needsConsent, type CoreCall, offeredActions, serve, tokens, viewCommands } from "./addons";

/** A core that grants mail.accounts to org.example.reader only. */
const core: CoreCall = async (addon, method) => {
  if (method !== "mail.accounts") {
    throw { code: "unknown-method", message: `there is no core function ${method}`, values: { method } };
  }
  if (addon !== "org.example.reader") {
    const message = `${addon} needs the mail:read permission to call ${method}`;
    throw { code: "not-permitted", message, values: { detail: message } };
  }
  return [{ id: "a1", name: "jane@example.com", server: "https://mail.example.com" }];
};

function connected(addon: string) {
  const { port1, port2 } = new MessageChannel();
  const send = serve(port1, addon, core);
  return { send, sdk: client(port2), close: () => (port1.close(), port2.close()) };
}

describe("add-on views", () => {
  it("call permitted core functions through the SDK", async () => {
    const { sdk, close } = connected("org.example.reader");

    await expect(sdk.mail.accounts()).resolves.toEqual([
      { id: "a1", name: "jane@example.com", server: "https://mail.example.com" },
    ]);
    close();
  });

  it("are refused core functions their manifest does not grant", async () => {
    const { sdk, close } = connected("org.example.stranger");

    await expect(sdk.mail.accounts()).rejects.toThrow("needs the mail:read permission");
    await expect(sdk.mail.mailboxes("a1")).rejects.toThrow("no core function mail.mailboxes");
    await expect(sdk.mail.accounts()).rejects.toMatchObject({ name: "StillpostError", code: "not-permitted" });
    close();
  });

  it("receive events from the shell", async () => {
    const { send, sdk, close } = connected("org.example.reader");
    const received = new Promise((resolve) => sdk.on("mail.synced", resolve));

    send({ kind: "event", name: "mail.synced", data: { account: "a1", error: null } });

    await expect(received).resolves.toEqual({ account: "a1", error: null });
    close();
  });

  it("reads the design tokens and the colour scheme", () => {
    const style = {
      getPropertyValue: (name: string) => ({ "--ink": " #ecebe7", "color-scheme": "dark" })[name] ?? "",
    } as CSSStyleDeclaration;

    const message = tokens(style);

    expect(message).toMatchObject({ kind: "tokens", scheme: "dark" });
    expect(message.kind === "tokens" && message.tokens["--ink"]).toBe("#ecebe7");
  });
});

describe("view commands", () => {
  it("keep only well-formed entries, with bounded titles", () => {
    expect(viewCommands([{ id: "archive", title: "Archive message", shortcut: "E" }])).toEqual([
      { id: "archive", title: "Archive message", shortcut: "E" },
    ]);
    expect(viewCommands([{ id: "x", title: "y".repeat(200) }])[0]?.title).toHaveLength(80);
    expect(() => viewCommands([{ id: 1, title: "x" }])).toThrow();
    expect(() => viewCommands("archive")).toThrow();
    expect(() => viewCommands(Array.from({ length: 51 }, (_, i) => ({ id: `${i}`, title: "x" })))).toThrow();
  });
});

describe("actions between views", () => {
  const view = (id: string, actions: AddonView["actions"]): AddonView => ({
    id,
    version: "1.0.0",
    icon: null,
    title: id,
    slot: "tasks.view",
    url: "",
    permissions: [],
    languages: ["en", "de"],
    actions,
  });
  const views = [
    view("stillpost.tasks", [{ id: "create-task", title: "Create task", titles: { de: "Aufgabe anlegen" }, accepts: "email" }]),
    view("stillpost.mail-classic", []),
  ];
  const email = { account: "a1", email: "m1", subject: "Lunch?", receivedAt: "2026-12-14T09:00:00Z", preview: "", from: [] };

  it("are offered to other views, titled in the user's language", () => {
    expect(offeredActions(views, "email", "de-AT", "stillpost.mail-classic")).toEqual([
      { addon: "stillpost.tasks", id: "create-task", title: "Aufgabe anlegen" },
    ]);
    expect(offeredActions(views, "email", "fr", "stillpost.tasks")).toEqual([]);
  });

  it("take only the data their kind describes", () => {
    expect(checkedInvocation(views, { addon: "stillpost.tasks", id: "create-task", data: email }).addon).toBe("stillpost.tasks");
    expect(() => checkedInvocation(views, { addon: "stillpost.tasks", id: "create-task", data: { subject: 1 } })).toThrow("takes email");
    expect(() => checkedInvocation(views, { addon: "stillpost.tasks", id: "delete-all", data: email })).toThrow("no add-on");
    expect(() =>
      checkedInvocation(views, { addon: "stillpost.tasks", id: "create-task", data: { ...email, preview: "x".repeat(70_000) } }),
    ).toThrow("at most");
  });
});

describe("registry versions", () => {
  it("compares numerically, not as text", () => {
    expect(isNewer("1.10.0", "1.9.0")).toBe(true);
    expect(isNewer("1.9.0", "1.10.0")).toBe(false);
    expect(isNewer("2.0.0", "2.0.0")).toBe(false);
    expect(isNewer("2.0.0-beta.1", "1.9.9")).toBe(true);
  });
});

describe("installing a package", () => {
  it("asks for a new add-on and for an update that asks for more, not for a plain update", () => {
    const plain = { installed: "1.0.0", newPermissions: [], newNetwork: [], signed: true, keyChanged: false };
    expect(needsConsent({ ...plain, installed: null })).toBe(true);
    expect(needsConsent(plain)).toBe(false);
    expect(needsConsent({ ...plain, newPermissions: ["mail:send"] })).toBe(true);
    expect(needsConsent({ ...plain, newNetwork: ["api.example.com"] })).toBe(true);
    expect(needsConsent({ ...plain, keyChanged: true })).toBe(true);
    expect(needsConsent({ ...plain, signed: false })).toBe(true);
  });
});
