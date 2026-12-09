import { describe, expect, it } from "vitest";

import de from "../locales/de.json";
import manifest from "../addon.toml?raw";
import en from "../locales/en.json";

describe("Mail Classic strings", () => {
  it("exist in German for every English key", () => {
    expect(Object.keys(de).sort()).toEqual(Object.keys(en).sort());
  });

  it("come in every language the manifest lists", () => {
    expect(/^languages\s*=\s*\[(.*)\]/m.exec(manifest)?.[1]).toBe('"en", "de"');
  });
});
