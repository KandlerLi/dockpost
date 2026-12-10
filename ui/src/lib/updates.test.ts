import { expect, test } from "vitest";

import { setUpdatesEnabled, updatesEnabled } from "./updates";

test("looks for updates unless the user turned it off", () => {
  const values = new Map<string, string>();
  const storage = { getItem: (k: string) => values.get(k) ?? null, setItem: (k: string, v: string) => void values.set(k, v) };

  expect(updatesEnabled(storage)).toBe(true);
  setUpdatesEnabled(storage, false);
  expect(updatesEnabled(storage)).toBe(false);
  setUpdatesEnabled(storage, true);
  expect(updatesEnabled(storage)).toBe(true);
});
