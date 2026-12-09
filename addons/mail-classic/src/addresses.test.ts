import { describe, expect, it } from "vitest";

import { formatRecipients, hue, initials, parseRecipients } from "./addresses";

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

describe("avatars", () => {
  it("take initials from the name, else the address", () => {
    expect(initials({ name: "Nikol Viktorova", email: "n@example.com" })).toBe("NV");
    expect(initials({ name: "ImmoScout24", email: "news@example.com" })).toBe("I");
    expect(initials({ name: "Jane Q. Public", email: "j@example.com" })).toBe("JP");
    expect(initials({ name: null, email: "kai@example.com" })).toBe("K");
    expect(initials(undefined)).toBe("?");
  });

  it("give one address one colour", () => {
    expect(hue("Jane@Example.com")).toBe(hue("jane@example.com"));
    expect(hue("jane@example.com")).not.toBe(hue("joe@example.com"));
  });
});
