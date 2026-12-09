<script lang="ts">
  import { Button, Toast } from "@stillpost/components";
  import type {
    Account,
    Command,
    Draft,
    Email,
    EmailRef,
    Mailbox,
    OutgoingMessage,
    QueuedMessage,
    RenderedMessage,
    Stillpost,
  } from "@stillpost/sdk";
  import { onMount } from "svelte";
  import { slide } from "svelte/transition";

  import Compose from "./Compose.svelte";
  import Folders from "./Folders.svelte";

  let { stillpost }: { stillpost: Stillpost } = $props();

  let accounts: Account[] = $state([]);
  let folders: Record<string, Mailbox[]> = $state({});
  let open: { account: string; mailbox: string } | null = $state(null);
  let emails: Email[] = $state([]);
  let reading: Email | null = $state(null);
  let message: RenderedMessage | null = $state(null);
  let error: string | null = $state(null);
  let focus = $state(false);
  let drafts: Draft[] = $state([]);
  let outbox: QueuedMessage[] = $state([]);
  let composing: { account: string; draft?: string; message: OutgoingMessage } | null = $state(null);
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
      if (open) {
        emails = await stillpost.mail.emails({ ...open, limit: 100 });
        drafts = await stillpost.mail.drafts(open.account);
        outbox = await stillpost.mail.outbox(open.account);
      }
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

  const role = () => (open ? folders[open.account]?.find((f) => f.id === open?.mailbox)?.role : null);
  const localDraftIds = $derived(new Set(drafts.map((d) => d.remoteId)));
  const listed = $derived(role() === "drafts" ? emails.filter((e) => !localDraftIds.has(e.id)) : emails);

  function compose(message: OutgoingMessage = { to: [], subject: "", text: "" }, draft?: string) {
    const account = open?.account ?? accounts[0]?.id;
    if (account) composing = { account, draft, message };
  }

  function reply() {
    if (!reading) return;
    const subject = /^re:/i.test(reading.subject) ? reading.subject : `Re: ${reading.subject}`;
    compose({ to: reading.from, subject, text: "", replyToEmail: reading.id });
  }

  function composed(result: { sent?: boolean; queued?: boolean; discarded?: boolean }) {
    composing = null;
    notify(
      result.queued
        ? "Waiting in the outbox; it goes out when the server is back"
        : result.sent
          ? "Sent"
          : result.discarded
            ? "Draft discarded"
            : "Draft saved",
    );
    void load();
  }

  async function resolve(entry: QueuedMessage, edit: boolean) {
    if (!open) return;
    try {
      if (edit) await stillpost.mail.editSend({ account: open.account, id: entry.id });
      else await stillpost.mail.retrySend({ account: open.account, id: entry.id });
    } catch (e) {
      error = describe(e);
    }
    await load();
  }

  const actions: Record<string, { title: string; key: string; run: () => unknown }> = {
    compose: { title: "New message", key: "C", run: () => compose() },
    reply: { title: "Reply", key: "R", run: reply },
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
    if (event.ctrlKey || event.metaKey || event.altKey || composing) return;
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

  const sender = (email: Email) => email.from[0]?.name || email.from[0]?.email || "(no sender)";
  const when = (iso: string) =>
    new Date(iso).toLocaleString(undefined, { dateStyle: "short", timeStyle: "short" });
</script>

<svelte:window {onkeydown} />

<div class="panes" class:focus>
  <Folders {stillpost} {accounts} {folders} {open} onopen={openFolder} />

  <section class="list" aria-label="Messages">
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    {#each outbox as entry (entry.id)}
      <div class="outbox" class:failed={entry.failed} role="status">
        {#if entry.failed}
          <span><strong>Not sent:</strong> {entry.subject || "(no subject)"} · {entry.error}</span>
          <span class="actions">
            <Button onclick={() => resolve(entry, false)}>Retry</Button>
            <Button onclick={() => resolve(entry, true)}>Edit</Button>
          </span>
        {:else}
          <span><strong>Waiting to send:</strong> {entry.subject || "(no subject)"}</span>
        {/if}
      </div>
    {/each}
    {#if role() === "drafts"}
      <ul aria-label="Drafts on this device">
        {#each drafts as draft (draft.id)}
          <li>
            <button onclick={() => compose(draft.message, draft.id)}>
              <span class="row">
                <span class="from">To {draft.message.to.map((r) => r.name || r.email).join(", ") || "(nobody yet)"}</span>
                <time>{draft.saved ? "" : "Not on the server yet"}</time>
              </span>
              <span class="subject">{draft.message.subject || "(no subject)"}</span>
              <span class="preview">{draft.message.text}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    {#if open && listed.length === 0 && !(role() === "drafts" && drafts.length)}<p class="muted">No messages.</p>{/if}
    <ul>
      {#each listed as email (email.id)}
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
    {#if composing}
      {#key composing}
        <Compose {stillpost} account={composing.account} draft={composing.draft} message={composing.message} onclose={composed} />
      {/key}
    {:else if reading}
      <header>
        <div>
          <h1>{reading.subject || "(no subject)"}</h1>
          <p class="muted">{sender(reading)} · {when(reading.receivedAt)}</p>
        </div>
        <div class="tools">
          <Button variant="quiet" onclick={reply} title="Reply (R)">Reply</Button>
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
      <p class="muted empty">Select a message to read it. <kbd>J</kbd> and <kbd>K</kbd> move, <kbd>E</kbd> archives, <kbd>C</kbd> writes a new message.</p>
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
  .list {
    width: 320px;
    flex: none;
    box-sizing: border-box;
    overflow-y: auto;
    border-right: 1px solid var(--line);
  }
  article {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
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
  .focus :global(nav),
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
  .outbox {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 14px;
    border-bottom: 1px solid var(--line);
    background: var(--surface);
    font-size: 13px;
  }
  .outbox.failed strong {
    color: #c2362f;
  }
  .outbox .actions {
    display: flex;
    gap: 4px;
    flex: none;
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
