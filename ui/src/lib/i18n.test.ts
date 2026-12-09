import { errorText, translate } from "@stillpost/sdk/i18n";
import { describe, expect, it } from "vitest";

import de from "./locales/de.json";
import en from "./locales/en.json";

describe("shell strings", () => {
  it("exist in German for every English key", () => {
    expect(Object.keys(de).sort()).toEqual(Object.keys(en).sort());
  });

  it("translate the core's errors, falling back to its English message", () => {
    const t = translate({ en, de }, "de");
    const signIn = { code: "unauthorized", message: "the server rejected the sign-in", values: {} };
    const sync = { code: "unreachable", message: "the server is unreachable: timeout", values: { detail: "timeout" } };
    const unknown = { code: "something-new", message: "something new happened", values: {} };

    expect(errorText(t, signIn)).toBe(de["error.unauthorized"]);
    expect(t("accounts.syncFailed", { error: errorText(t, sync) })).toBe(
      "Synchronisierung fehlgeschlagen: Der Server ist nicht erreichbar (timeout)",
    );
    expect(errorText(t, unknown)).toBe("something new happened");
  });
});
