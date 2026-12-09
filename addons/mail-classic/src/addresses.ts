import type { Recipient } from "@stillpost/sdk";

/** Recipients from what the user typed: `jane@example.com, Joe <joe@example.com>`. */
export function parseRecipients(input: string): { recipients: Recipient[]; invalid: string[] } {
  const recipients: Recipient[] = [];
  const invalid: string[] = [];
  for (const part of input.split(/[,;\n]/).map((p) => p.trim()).filter(Boolean)) {
    const named = /^(.*?)\s*<([^<>\s]+)>$/.exec(part);
    const email = named ? named[2]! : part;
    const name = named?.[1]?.replace(/^"|"$/g, "").trim() || null;
    if (/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email)) recipients.push({ name, email });
    else invalid.push(part);
  }
  return { recipients, invalid };
}

export const formatRecipients = (list: Recipient[] = []) =>
  list.map((r) => (r.name ? `${r.name} <${r.email}>` : r.email)).join(", ");
