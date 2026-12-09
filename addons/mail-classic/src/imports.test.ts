import { describe, expect, it } from "vitest";

const sources = import.meta.glob(["./**/*.{ts,svelte}", "!./**/*.test.ts"], {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

/** Mail Classic proves the public API is enough: packages outside it stay out. */
const PUBLIC = /^(\.|@stillpost\/sdk|@stillpost\/components|svelte)/;

describe("Mail Classic", () => {
  it("imports only the public SDK, the shared components and its own files", () => {
    const outside = Object.entries(sources).flatMap(([file, source]) =>
      [...source.matchAll(/(?:from|import)\s+["']([^"']+)["']/g)]
        .map((match) => match[1]!)
        .filter((path) => !PUBLIC.test(path))
        .map((path) => `${file}: ${path}`),
    );

    expect(Object.keys(sources).length).toBeGreaterThan(5);
    expect(outside).toEqual([]);
  });

  it("names no provider, so every backend gets the same view", () => {
    const naming = Object.entries(sources)
      .filter(([, source]) => /jmap|graph|outlook|microsoft|stalwart/i.test(source))
      .map(([file]) => file);

    expect(naming).toEqual([]);
  });
});
