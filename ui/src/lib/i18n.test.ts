import { describe, expect, it } from "vitest";

import de from "./locales/de.json";
import en from "./locales/en.json";

describe("shell strings", () => {
  it("exist in German for every English key", () => {
    expect(Object.keys(de).sort()).toEqual(Object.keys(en).sort());
  });
});
