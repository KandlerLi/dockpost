<script lang="ts">
  import {
    type AccountView,
    type MailboxView,
    addJmapAccount,
    addJmapAccountOAuth,
    errorMessage,
    hostOf,
    listAccounts,
    listMailboxes,
    onSyncEvents,
    removeAccount,
  } from "./core";
  import { shell } from "./shell.svelte";

  let accounts: AccountView[] = $state([]);
  let mailboxes: Record<string, MailboxView[] | string> = $state({});
  let confirming: string | null = $state(null);

  let method: "browser" | "password" = $state("browser");
  let server = $state("");
  let issuer = $state("");
  let clientId = $state("");
  let username = $state("");
  let password = $state("");
  let busy = $state(false);
  let error: string | null = $state(null);

  let dialog: HTMLDialogElement | undefined = $state();

  $effect(() => {
    onSyncEvents((event) => {
      if (event.error) mailboxes[event.account] = `Sync failed: ${event.error}`;
      else void showMailboxes(event.account);
    }).catch(() => {});
  });

  $effect(() => {
    if (shell.sheet === "accounts" && dialog && !dialog.open) {
      dialog.showModal();
      void load();
    }
  });

  async function load() {
    try {
      accounts = await listAccounts();
      for (const account of accounts) void showMailboxes(account.id);
    } catch (e) {
      error = errorMessage(e);
    }
  }

  async function showMailboxes(id: string) {
    try {
      mailboxes[id] = await listMailboxes(id);
    } catch (e) {
      mailboxes[id] = errorMessage(e);
    }
  }

  async function add(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    try {
      const account =
        method === "browser"
          ? await addJmapAccountOAuth(server, issuer, clientId)
          : await addJmapAccount(server, username, password);
      accounts = [...accounts.filter((a) => a.id !== account.id), account];
      server = username = password = issuer = clientId = "";
      void showMailboxes(account.id);
    } catch (e) {
      error = errorMessage(e);
    } finally {
      password = "";
      busy = false;
    }
  }

  async function remove(id: string) {
    try {
      await removeAccount(id);
      accounts = accounts.filter((a) => a.id !== id);
    } catch (e) {
      error = errorMessage(e);
    }
    confirming = null;
  }

  function summary(state: MailboxView[] | string | undefined): string {
    if (state === undefined || state.length === 0) return "Syncing…";
    if (typeof state === "string") return state;
    const inbox = state.find((m) => m.role === "inbox");
    const folders = `${state.length} ${state.length === 1 ? "folder" : "folders"}`;
    return inbox ? `${folders} · ${inbox.unread} unread in Inbox` : folders;
  }

  function close() {
    dialog?.close();
  }
</script>

<dialog bind:this={dialog} onclose={() => (shell.sheet = null)} aria-labelledby="accounts-title">
  <header>
    <h2 id="accounts-title">Accounts</h2>
    <button class="ghost" onclick={close} aria-label="Close">✕</button>
  </header>

  {#if accounts.length}
    <ul class="accounts">
      {#each accounts as account (account.id)}
        <li>
          <div class="who">
            <strong>{account.name}</strong>
            <span>{hostOf(account.server)} · {summary(mailboxes[account.id])}</span>
          </div>
          {#if confirming === account.id}
            <span class="confirm">
              Remove it and its cached mail?
              <button class="danger" onclick={() => remove(account.id)}>Remove</button>
              <button class="ghost" onclick={() => (confirming = null)}>Cancel</button>
            </span>
          {:else}
            <button class="ghost" onclick={() => (confirming = account.id)}>Remove</button>
          {/if}
        </li>
      {/each}
    </ul>
  {:else}
    <p class="muted">No accounts yet.</p>
  {/if}

  <form onsubmit={add}>
    <h3>Add an account</h3>
    <label>
      Server
      <input bind:value={server} placeholder="mail.example.com" required autocomplete="url" />
    </label>
    <div class="methods" role="radiogroup" aria-label="Sign-in method">
      <label class="method"><input type="radio" bind:group={method} value="browser" /> In the browser</label>
      <label class="method"><input type="radio" bind:group={method} value="password" /> App password</label>
    </div>
    {#if method === "browser"}
      <details>
        <summary>Identity provider (optional)</summary>
        <p class="muted small">
          Only if the server's accounts come from a separate identity provider. Leave empty to sign
          in with the mail server itself.
        </p>
        <label>
          Issuer URL
          <input bind:value={issuer} placeholder="https://id.example.com" autocomplete="off" />
        </label>
        <label>
          Client ID
          <input bind:value={clientId} placeholder="stillpost" autocomplete="off" />
        </label>
      </details>
    {:else}
      <label>
        Username
        <input bind:value={username} placeholder="jane@example.com" required autocomplete="username" />
      </label>
      <label>
        App password
        <input bind:value={password} type="password" required autocomplete="current-password" />
      </label>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <button class="primary" disabled={busy}>
      {#if busy}{method === "browser" ? "Waiting for the browser…" : "Signing in…"}{:else}Add account{/if}
    </button>
    <p class="muted small">
      {method === "browser"
        ? "You sign in on the provider's own page. Stillpost only receives a token, kept in your system's keychain."
        : "The password is kept in your system's keychain, never in Stillpost's files."}
    </p>
  </form>
</dialog>

<style>
  dialog {
    width: min(520px, calc(100vw - 32px));
    padding: 20px 22px;
    border: 1px solid var(--line);
    border-radius: 14px;
    background: var(--surface);
    color: var(--ink);
    box-shadow: var(--shadow);
  }
  dialog[open] {
    animation: rise var(--fast) var(--ease);
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 0.18);
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  h2 {
    margin: 0;
    font-size: 17px;
  }
  h3 {
    margin: 0 0 4px;
    font-size: 14px;
  }
  .accounts {
    list-style: none;
    margin: 14px 0 0;
    padding: 0;
  }
  .accounts li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 0;
    border-bottom: 1px solid var(--line);
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .who span,
  .muted {
    color: var(--muted);
  }
  .confirm {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 18px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
    color: var(--muted);
  }
  input {
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--paper);
  }
  button {
    border: 0;
    border-radius: 8px;
    padding: 8px 14px;
    cursor: pointer;
    background: transparent;
  }
  .ghost:hover {
    background: var(--hover);
  }
  .primary {
    align-self: flex-start;
    background: var(--accent);
    color: var(--accent-ink);
  }
  .primary:disabled {
    opacity: 0.6;
    cursor: progress;
  }
  .danger {
    background: #c2362f;
    color: #fff;
  }
  .error {
    margin: 0;
    color: #c2362f;
  }
  .small {
    margin: 0;
    font-size: 12px;
  }
  .methods {
    display: flex;
    gap: 16px;
  }
  .method {
    flex-direction: row;
    align-items: center;
    gap: 6px;
    color: var(--ink);
  }
  details {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  details[open] {
    padding-bottom: 4px;
  }
  details > label {
    margin-top: 8px;
  }
  summary {
    cursor: pointer;
    color: var(--muted);
    font-size: 13px;
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(-6px) scale(0.98);
    }
  }
</style>
