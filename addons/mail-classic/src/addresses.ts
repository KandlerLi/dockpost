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

/** Up to two letters for a sender's avatar: from the name's words, else the address. */
export function initials(sender: { name: string | null; email: string } | undefined): string {
  const words = (sender?.name ?? "").match(/\p{L}[\p{L}\p{N}]*/gu) ?? [];
  const letters = words.length > 1 ? words[0]![0]! + words.at(-1)![0]! : (words[0] ?? sender?.email ?? "?")[0]!;
  return letters.toUpperCase();
}

/** A hue that stays the same for an address, so a sender keeps their colour. */
export function hue(email: string): number {
  let hash = 0;
  for (const char of email.toLowerCase()) hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
  return hash % 360;
}
