<script lang="ts">
  import { Button, Toast } from "@stillpost/components";
  import type {
    Account,
    Action,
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

  import { hue, initials } from "./addresses";
  import Compose from "./Compose.svelte";
  import Folders from "./Folders.svelte";
  import { errorMessage, lang, t } from "./i18n.svelte";

  let { stillpost }: { stillpost: Stillpost } = $props();

  let accounts: Account[] = $state([]);
  let folders: Record<string, Mailbox[]> = $state({});
  let open: { account: string; mailbox: string } | null = $state(null);
  let emails: Email[] = $state([]);
  let reading: Email | null = $state(null);
  let message: RenderedMessage | null = $state(null);
  let error: string | null = $state(null);
  let loadError: string | null = $state(null);
  let focus = $state(false);
  let drafts: Draft[] = $state([]);
  let outbox: QueuedMessage[] = $state([]);
  let offered: Action[] = $state([]);
  let composing: { account: string; draft?: string; message: OutgoingMessage } | null = $state(null);
  let toast: { text: string; undo?: () => Promise<void> } | null = $state(null);
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  const motion = !matchMedia("(prefers-reduced-motion: reduce)").matches;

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
      loadError = null;
    } catch (e) {
      loadError = errorMessage(e);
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
      if (!email.flags.seen) setFlags(email, { seen: true }).catch((e) => (error = errorMessage(e)));
      const rendered = await stillpost.mail.message(ref);
      if (reading?.id !== email.id) return;
      message = rendered;
      if (!rendered) error = t("message.gone");
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function trustSender() {
    const ref = reading && refOf(reading);
    if (!ref) return;
    try {
      await stillpost.mail.allowRemoteContent(ref);
      await read(reading);
    } catch (e) {
      error = errorMessage(e);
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
    await refreshCounts(ref.account);
  }

  /** The folders' counts, which the core shifts with each local change. */
  async function refreshCounts(account: string) {
    folders[account] = await stillpost.mail.mailboxes(account);
  }

  async function toggle(flag: "seen" | "flagged") {
    if (!reading) return;
    try {
      await setFlags(reading, { [flag]: !reading.flags[flag] });
    } catch (e) {
      error = errorMessage(e);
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
      error = t("archive.none");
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
      await refreshCounts(ref.account);
      notify(t("toast.archived"), async () => {
        await stillpost.mail.update({ ...ref, mailboxes: before });
        await load();
        await read(emails.find((e) => e.id === email.id) ?? null);
      });
    } catch (e) {
      error = errorMessage(e);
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
      error = errorMessage(e);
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
    notify(t(result.queued ? "toast.queued" : result.sent ? "toast.sent" : result.discarded ? "toast.discarded" : "toast.saved"));
    void load();
  }

  async function resolve(entry: QueuedMessage, edit: boolean) {
    if (!open) return;
    try {
      if (edit) await stillpost.mail.editSend({ account: open.account, id: entry.id });
      else await stillpost.mail.retrySend({ account: open.account, id: entry.id });
    } catch (e) {
      error = errorMessage(e);
    }
    await load();
  }

  const actions: Record<string, { key: string; run: () => unknown }> = {
    compose: { key: "C", run: () => compose() },
    reply: { key: "R", run: reply },
    next: { key: "J", run: () => step(1) },
    previous: { key: "K", run: () => step(-1) },
    archive: { key: "E", run: archive },
    undo: { key: "Z", run: undo },
    "toggle-read": { key: "U", run: () => toggle("seen") },
    "toggle-flag": { key: "S", run: () => toggle("flagged") },
    focus: { key: "F", run: () => (focus = !focus) },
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

  /** Hands the email being read to another view, which shows it and saves only what the user confirms. */
  function handOver(action: Action) {
    const ref = reading && refOf(reading);
    if (!reading || !ref) return;
    const { subject, from, receivedAt, preview } = reading;
    stillpost.actions
      .invoke(action, { account: ref.account, email: ref.email, subject, from: $state.snapshot(from), receivedAt, preview })
      .catch((e) => (error = errorMessage(e)));
  }

  onMount(() => {
    void load();
    const listActions = () =>
      stillpost.actions
        .list("email")
        .then((actions) => (offered = actions))
        .catch(() => {});
    const registerCommands = () => {
      void listActions();
      const commands: Command[] = Object.entries(actions).map(([id, a]) => ({ id, title: t(`command.${id}`), shortcut: a.key }));
      stillpost.shell.commands(commands).catch((e) => (error = errorMessage(e)));
    };
    registerCommands();
    const offLanguage = stillpost.on("language", registerCommands);
    const offSync = stillpost.on("mail.synced", () => void load());
    const offCommand = stillpost.on("command", ({ id }) => void actions[id]?.run());
    return () => {
      offSync();
      offCommand();
      offLanguage();
    };
  });

  const sender = (email: Email) => email.from[0]?.name || email.from[0]?.email || t("noSender");
  const when = (iso: string) =>
    new Date(iso).toLocaleString(lang.current, { dateStyle: "short", timeStyle: "short" });
</script>

<svelte:window {onkeydown} />

<div class="panes" class:focus>
  <Folders {stillpost} {accounts} {folders} {open} onopen={openFolder} />

  <section class="list" aria-label={t("list")}>
    {#if loadError}<p class="error" role="alert">{loadError}</p>{/if}
    {#if error}
      <p class="error" role="alert">
        {error}
        <button class="dismiss" aria-label={t("error.dismiss")} onclick={() => (error = null)}>×</button>
      </p>
    {/if}
    {#each outbox as entry (entry.id)}
      <div class="outbox" class:failed={entry.failed} role="status">
        {#if entry.failed}
          <span><strong>{t("outbox.failed")}</strong> {entry.subject || t("noSubject")} · {entry.error ? errorMessage(entry.error) : ""}</span>
          <span class="actions">
            <Button onclick={() => resolve(entry, false)}>{t("outbox.retry")}</Button>
            <Button onclick={() => resolve(entry, true)}>{t("outbox.edit")}</Button>
          </span>
        {:else}
          <span><strong>{t("outbox.waiting")}</strong> {entry.subject || t("noSubject")}</span>
        {/if}
      </div>
    {/each}
    {#if role() === "drafts"}
      <ul aria-label={t("drafts.local")}>
        {#each drafts as draft (draft.id)}
          <li>
            <button onclick={() => compose(draft.message, draft.id)}>
              <span class="row">
                <span class="from">
                  {t("drafts.to", { names: draft.message.to.map((r) => r.name || r.email).join(", ") || t("drafts.nobody") })}
                </span>
                <time>{draft.saved ? "" : t("drafts.notSaved")}</time>
              </span>
              <span class="subject">{draft.message.subject || t("noSubject")}</span>
              <span class="preview">{draft.message.text}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    {#if open && listed.length === 0 && !(role() === "drafts" && drafts.length)}<p class="muted">{t("list.empty")}</p>{/if}
    <ul>
      {#each listed as email (email.id)}
        <li id="m-{email.id}" out:slide={{ duration: motion ? 180 : 0 }}>
          <button class:active={reading?.id === email.id} class:unread={!email.flags.seen} onclick={() => read(email)}>
            <span class="avatar" style:--hue={hue(email.from[0]?.email ?? "")} aria-hidden="true">{initials(email.from[0])}</span>
            <span class="text">
              <span class="row">
                <span class="from">{#if email.flags.flagged}<span class="flag" aria-label={t("list.flagged")}>⚑</span>{/if}{sender(email)}</span>
                <span class="meta">
                  {#if !email.flags.seen}<span class="dot" aria-label={t("list.unread")}></span>{/if}
                  <time>{when(email.receivedAt)}</time>
                </span>
              </span>
              <span class="subject">{email.subject || t("noSubject")}</span>
              <span class="preview">{email.preview}</span>
            </span>
          </button>
        </li>
      {/each}
    </ul>
  </section>

  <article aria-label={t("message")}>
    {#if composing}
      {#key composing}
        <Compose {stillpost} account={composing.account} draft={composing.draft} message={composing.message} onclose={composed} />
      {/key}
    {:else if reading}
      <header>
        <div>
          <h1>{reading.subject || t("noSubject")}</h1>
          <p class="muted">{sender(reading)} · {when(reading.receivedAt)}</p>
        </div>
        <div class="tools">
          <Button variant="quiet" onclick={reply} title="{t('message.reply')} (R)">{t("message.reply")}</Button>
          <Button variant="quiet" onclick={archive} title="{t('message.archive')} (E)">{t("message.archive")}</Button>
          {#each offered as action (action.addon + "/" + action.id)}
            <Button variant="quiet" onclick={() => handOver(action)}>{action.title}</Button>
          {/each}
          <Button variant="quiet" onclick={() => (focus = !focus)} title="{t('message.focus')} (F)">
            {t(focus ? "message.exitFocus" : "message.focus")}
          </Button>
        </div>
      </header>
      {#if message?.remoteBlocked}
        <p class="banner">
          {t("message.remoteBlocked")}
          <Button onclick={trustSender}>{t("message.alwaysLoad", { sender: reading.from[0]?.email ?? "" })}</Button>
        </p>
      {/if}
      {#if message}
        <iframe src={message.url} title={t("message.body")} sandbox="" referrerpolicy="no-referrer"></iframe>
      {/if}
    {:else}
      <p class="muted empty">{t("message.select")}</p>
    {/if}
  </article>
</div>

{#if toast}
  <Toast>
    {toast.text}
    {#snippet action()}
      {#if toast?.undo}<Button onclick={undo}>{t("toast.undo")}</Button>{/if}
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
    gap: 10px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--line);
  }
  .avatar {
    flex: none;
    width: 34px;
    height: 34px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-size: 13px;
    font-weight: 600;
    color: #fff;
    background: hsl(var(--hue) 45% 46%);
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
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
  .list button:not(.unread) .subject {
    color: var(--muted);
  }
  .unread .from,
  .unread .subject {
    font-weight: 700;
  }
  .unread time {
    color: var(--accent);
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
  .dismiss {
    border: 0;
    background: none;
    color: inherit;
    cursor: pointer;
  }
</style>
