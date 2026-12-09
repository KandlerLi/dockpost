export interface Command {
  id: string;
  title: string;
  /** Shown next to the title; whoever registers the command handles the key. */
  shortcut?: string;
  run: () => void | Promise<void>;
}

/** Commands whose title contains every word of the query, in registration order. */
export function filterCommands(commands: readonly Command[], query: string): Command[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return commands.filter((command) => {
    const title = command.title.toLowerCase();
    return words.every((word) => title.includes(word));
  });
}

export function shortcutLabel(platform: string): string {
  return /mac|iphone|ipad/i.test(platform) ? "⌘ K" : "Ctrl K";
}
