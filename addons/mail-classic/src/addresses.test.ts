import { describe, expect, it } from "vitest";

import { formatRecipients, parseRecipients } from "./addresses";

describe("recipients", () => {
  it("reads plain and named addresses and flags the rest", () => {
    expect(parseRecipients('jane@example.com; "Joe B" <joe@example.com>, nope')).toEqual({
      recipients: [
        { name: null, email: "jane@example.com" },
        { name: "Joe B", email: "joe@example.com" },
      ],
      invalid: ["nope"],
    });
  });

  it("writes them back the way they are typed", () => {
    const { recipients } = parseRecipients("Joe <joe@example.com>, jane@example.com");
    expect(formatRecipients(recipients)).toBe("Joe <joe@example.com>, jane@example.com");
  });
});
