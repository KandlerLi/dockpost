<script lang="ts">
  import type { Account, Email, Mailbox, RenderedMessage, Stillpost } from "@stillpost/sdk";

  let { stillpost }: { stillpost: Stillpost } = $props();

  let accounts: Account[] = $state([]);
  let folders: Record<string, Mailbox[]> = $state({});
  let open: { account: string; mailbox: string } | null = $state(null);
  let emails: Email[] = $state([]);
  let reading: Email | null = $state(null);
  let message: RenderedMessage | null = $state(null);
  let error: string | null = $state(null);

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

  $effect(() => {
    void load();
    return stillpost.on("mail.synced", () => void load());
  });

  async function openFolder(account: string, mailbox: string) {
    open = { account, mailbox };
    reading = null;
    message = null;
    await load();
  }

  async function read(email: Email) {
    if (!open) return;
    reading = email;
    message = null;
    try {
      message = await stillpost.mail.message({ account: open.account, email: email.id });
      if (!message) error = "This message is no longer on the server.";
    } catch (e) {
      error = describe(e);
    }
  }

  async function trustSender() {
    if (!open || !reading) return;
    try {
      await stillpost.mail.allowRemoteContent({ account: open.account, email: reading.id });
      await read(reading);
    } catch (e) {
      error = describe(e);
    }
  }

  const sorted = (list: Mailbox[] = []) =>
    [...list].sort((a, b) => a.sortOrder - b.sortOrder || a.name.localeCompare(b.name));
  const sender = (email: Email) => email.from[0]?.name || email.from[0]?.email || "(no sender)";
  const when = (iso: string) =>
    new Date(iso).toLocaleString(undefined, { dateStyle: "short", timeStyle: "short" });
</script>

<div class="panes">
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
        <li>
          <button class:active={reading?.id === email.id} class:unread={!email.flags.seen} onclick={() => read(email)}>
            <span class="row"><span class="from">{sender(email)}</span><time>{when(email.receivedAt)}</time></span>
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
        <h1>{reading.subject || "(no subject)"}</h1>
        <p class="muted">{sender(reading)} · {when(reading.receivedAt)}</p>
      </header>
      {#if message?.remoteBlocked}
        <p class="banner">
          Remote images are blocked to protect your privacy.
          <button onclick={trustSender}>Always load from {reading.from[0]?.email}</button>
        </p>
      {/if}
      {#if message}
        <iframe src={message.url} title="Message body" sandbox="" referrerpolicy="no-referrer"></iframe>
      {/if}
    {:else}
      <p class="muted empty">Select a message to read it.</p>
    {/if}
  </article>
</div>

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
    padding: 16px 20px 8px;
    border-bottom: 1px solid var(--line);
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
  .banner button {
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 4px 10px;
    background: var(--paper);
    color: var(--ink);
    font: inherit;
    cursor: pointer;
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
