<script lang="ts">
  import { Button, Toast } from "@stillpost/components";
  import type { Account, Command, Email, EmailRef, Mailbox, RenderedMessage, Stillpost } from "@stillpost/sdk";
  import { onMount } from "svelte";
  import { slide } from "svelte/transition";

  let { stillpost }: { stillpost: Stillpost } = $props();

  let accounts: Account[] = $state([]);
  let folders: Record<string, Mailbox[]> = $state({});
  let open: { account: string; mailbox: string } | null = $state(null);
  let emails: Email[] = $state([]);
  let reading: Email | null = $state(null);
  let message: RenderedMessage | null = $state(null);
  let error: string | null = $state(null);
  let focus = $state(false);
  let toast: { text: string; undo?: () => Promise<void> } | null = $state(null);
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  const motion = !matchMedia("(prefers-reduced-motion: reduce)").matches;
  const describe = (e: unknown) => (e instanceof Error ? e.message : String(e));

  async function load() {
    try {
      accounts = await stillpost.mail.accounts();
      for (const account of accounts) {
        folders[account.id] = await stillpost.mail.mailboxes(account.id);
      }
      if (open) emails = await stillpost.mail.emails({ ...open, limit: 100 });
      error = null;
    } catch (e) {
      error = describe(e);
    }
  }

  async function openFolder(account: string, mailbox: string) {
    open = { account, mailbox };
    reading = null;
    message = null;
    await load();
  }

  const refOf = (email: Email): EmailRef | null => (open ? { account: open.account, email: email.id } : null);

  async function read(email: Email | null) {
    reading = email;
    message = null;
    const ref = email && refOf(email);
    if (!email || !ref) return;
    document.getElementById(`m-${email.id}`)?.scrollIntoView({ block: "nearest" });
    try {
      if (!email.flags.seen) setFlags(email, { seen: true }).catch((e) => (error = describe(e)));
      const rendered = await stillpost.mail.message(ref);
      if (reading?.id !== email.id) return;
      message = rendered;
      if (!rendered) error = "This message is no longer on the server.";
    } catch (e) {
      error = describe(e);
    }
  }

  async function trustSender() {
    const ref = reading && refOf(reading);
    if (!ref) return;
    try {
      await stillpost.mail.allowRemoteContent(ref);
      await read(reading);
    } catch (e) {
      error = describe(e);
    }
  }

  function step(by: 1 | -1) {
    const index = emails.findIndex((e) => e.id === reading?.id);
    const next = emails[index === -1 ? 0 : index + by];
    if (next) void read(next);
  }

  async function setFlags(email: Email, flags: { seen?: boolean; flagged?: boolean }) {
    const ref = refOf(email);
    if (!ref) return;
    await stillpost.mail.update({ ...ref, ...flags });
    for (const e of [email, emails.find((e) => e.id === email.id), reading?.id === email.id ? reading : null]) {
      if (e) Object.assign(e.flags, flags);
    }
  }

  async function toggle(flag: "seen" | "flagged") {
    if (!reading) return;
    try {
      await setFlags(reading, { [flag]: !reading.flags[flag] });
    } catch (e) {
      error = describe(e);
    }
  }

  function notify(text: string, undo?: () => Promise<void>) {
    toast = { text, undo };
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = null), 6000);
  }

  async function archive() {
    const email = reading;
    const ref = email && refOf(email);
    if (!email || !ref || !open) return;
    const target = folders[open.account]?.find((f) => f.role === "archive");
    if (!target) {
      error = "This account has no Archive folder.";
      return;
    }
    if (email.mailboxes.includes(target.id)) return;
    const before = email.mailboxes;
    const from = open.mailbox;
    const index = emails.findIndex((e) => e.id === email.id);
    emails = emails.filter((e) => e.id !== email.id);
    void read(emails[index] ?? emails[index - 1] ?? null);
    try {
      await stillpost.mail.update({ ...ref, mailboxes: [...before.filter((m) => m !== from), target.id] });
      notify("Archived", async () => {
        await stillpost.mail.update({ ...ref, mailboxes: before });
        await load();
        await read(emails.find((e) => e.id === email.id) ?? null);
      });
    } catch (e) {
      error = describe(e);
      await load();
    }
  }

  async function undo() {
    const action = toast?.undo;
    if (!action) return;
    toast = null;
    try {
      await action();
    } catch (e) {
      error = describe(e);
    }
  }

  const actions: Record<string, { title: string; key: string; run: () => unknown }> = {
    next: { title: "Next message", key: "J", run: () => step(1) },
    previous: { title: "Previous message", key: "K", run: () => step(-1) },
    archive: { title: "Archive message", key: "E", run: archive },
    undo: { title: "Undo", key: "Z", run: undo },
    "toggle-read": { title: "Mark as read or unread", key: "U", run: () => toggle("seen") },
    "toggle-flag": { title: "Flag or unflag message", key: "S", run: () => toggle("flagged") },
    focus: { title: "Toggle focus mode", key: "F", run: () => (focus = !focus) },
  };
  const keys: Record<string, string> = { ArrowDown: "next", ArrowUp: "previous" };
  for (const [id, action] of Object.entries(actions)) keys[action.key.toLowerCase()] = id;

  function onkeydown(event: KeyboardEvent) {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === "Escape" && focus) {
      focus = false;
      return;
    }
    const id = keys[event.key];
    if (!id) return;
    event.preventDefault();
    void actions[id]?.run();
  }

  onMount(() => {
    void load();
    const commands: Command[] = Object.entries(actions).map(([id, a]) => ({ id, title: a.title, shortcut: a.key }));
    stillpost.shell.commands(commands).catch((e) => (error = describe(e)));
    const offSync = stillpost.on("mail.synced", () => void load());
    const offCommand = stillpost.on("command", ({ id }) => void actions[id]?.run());
    return () => {
      offSync();
      offCommand();
    };
  });

  const sorted = (list: Mailbox[] = []) =>
    [...list].sort((a, b) => a.sortOrder - b.sortOrder || a.name.localeCompare(b.name));
  const sender = (email: Email) => email.from[0]?.name || email.from[0]?.email || "(no sender)";
  const when = (iso: string) =>
    new Date(iso).toLocaleString(undefined, { dateStyle: "short", timeStyle: "short" });
</script>

<svelte:window {onkeydown} />

<div class="panes" class:focus>
  <nav aria-label="Folders">
    {#if accounts.length === 0 && !error}
      <p class="muted">No accounts yet.</p>
    {/if}
    {#each accounts as account (account.id)}
      <h2>{account.name}</h2>
      <ul>
        {#each sorted(folders[account.id]) as folder (folder.id)}
          <li>
            <button
              class:active={open?.account === account.id && open.mailbox === folder.id}
              onclick={() => openFolder(account.id, folder.id)}
            >
              <span>{folder.name}</span>
              {#if folder.unread}<span class="count">{folder.unread}</span>{/if}
            </button>
          </li>
        {/each}
      </ul>
    {/each}
  </nav>

  <section class="list" aria-label="Messages">
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    {#if open && emails.length === 0}<p class="muted">No messages.</p>{/if}
    <ul>
      {#each emails as email (email.id)}
        <li id="m-{email.id}" out:slide={{ duration: motion ? 180 : 0 }}>
          <button class:active={reading?.id === email.id} class:unread={!email.flags.seen} onclick={() => read(email)}>
            <span class="row">
              <span class="from">{#if email.flags.flagged}<span class="flag" aria-label="Flagged">⚑</span>{/if}{sender(email)}</span>
              <time>{when(email.receivedAt)}</time>
            </span>
            <span class="subject">{email.subject || "(no subject)"}</span>
            <span class="preview">{email.preview}</span>
          </button>
        </li>
      {/each}
    </ul>
  </section>

  <article aria-label="Message">
    {#if reading}
      <header>
        <div>
          <h1>{reading.subject || "(no subject)"}</h1>
          <p class="muted">{sender(reading)} · {when(reading.receivedAt)}</p>
        </div>
        <div class="tools">
          <Button variant="quiet" onclick={archive} title="Archive (E)">Archive</Button>
          <Button variant="quiet" onclick={() => (focus = !focus)} title="Focus mode (F)">
            {focus ? "Exit focus" : "Focus"}
          </Button>
        </div>
      </header>
      {#if message?.remoteBlocked}
        <p class="banner">
          Remote images are blocked to protect your privacy.
          <Button onclick={trustSender}>Always load from {reading.from[0]?.email}</Button>
        </p>
      {/if}
      {#if message}
        <iframe src={message.url} title="Message body" sandbox="" referrerpolicy="no-referrer"></iframe>
      {/if}
    {:else}
      <p class="muted empty">Select a message to read it. <kbd>J</kbd> and <kbd>K</kbd> move, <kbd>E</kbd> archives.</p>
    {/if}
  </article>
</div>

{#if toast}
  <Toast>
    {toast.text}
    {#snippet action()}
      {#if toast?.undo}<Button onclick={undo}>Undo</Button>{/if}
    {/snippet}
  </Toast>
{/if}

<style>
  .panes {
    display: flex;
    height: 100vh;
  }
  nav,
  .list {
    box-sizing: border-box;
    overflow-y: auto;
    border-right: 1px solid var(--line);
  }
  nav {
    width: 220px;
    flex: none;
    padding: 16px 10px;
    background: var(--surface);
  }
  .list {
    width: 320px;
    flex: none;
  }
  article {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  h2 {
    margin: 0 8px 6px;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
  }
  ul {
    list-style: none;
    margin: 0 0 16px;
    padding: 0;
  }
  li button {
    all: unset;
    box-sizing: border-box;
    width: 100%;
    display: flex;
    cursor: pointer;
  }
  nav li button {
    justify-content: space-between;
    padding: 6px 8px;
    border-radius: var(--radius);
  }
  .list li button {
    flex-direction: column;
    gap: 2px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--line);
  }
  li button:hover {
    background: var(--hover);
  }
  li button.active {
    background: var(--hover);
    box-shadow: inset 3px 0 var(--accent);
  }
  li button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .count {
    color: var(--accent);
    font-weight: 600;
  }
  .row {
    display: flex;
    justify-content: space-between;
    gap: 8px;
  }
  .from,
  .subject,
  .preview {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .unread .from,
  .unread .subject {
    font-weight: 600;
  }
  time,
  .preview {
    color: var(--muted);
    font-size: 12px;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
    padding: 16px 20px 8px;
    border-bottom: 1px solid var(--line);
  }
  .tools {
    display: flex;
    gap: 4px;
    flex: none;
  }
  .focus nav,
  .focus .list {
    display: none;
  }
  .flag {
    color: var(--accent);
    margin-right: 4px;
  }
  kbd {
    font: inherit;
    padding: 0 4px;
    border: 1px solid var(--line);
    border-radius: 4px;
  }
  h1 {
    margin: 0 0 4px;
    font-size: 17px;
  }
  header p {
    margin: 0;
  }
  .banner {
    margin: 0;
    padding: 8px 20px;
    display: flex;
    align-items: center;
    gap: 10px;
    background: var(--surface);
    border-bottom: 1px solid var(--line);
    font-size: 13px;
  }
  iframe {
    flex: 1;
    width: 100%;
    border: 0;
    background: #fff;
  }
  .muted {
    color: var(--muted);
    margin: 8px;
  }
  .empty {
    margin: auto;
  }
  .error {
    color: #c2362f;
    margin: 8px 14px;
  }
</style>
