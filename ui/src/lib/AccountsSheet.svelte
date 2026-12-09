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
  import { t } from "./i18n.svelte";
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

  $effect(() =>
    onSyncEvents((event) => {
      if (event.error) mailboxes[event.account] = t("accounts.syncFailed", { error: errorMessage(event.error) });
      else void showMailboxes(event.account);
    }),
  );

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
    if (state === undefined || state.length === 0) return t("accounts.syncing");
    if (typeof state === "string") return state;
    const inbox = state.find((m) => m.role === "inbox");
    const folders = t("accounts.folders", { count: state.length });
    return inbox ? t("accounts.inbox", { folders, count: inbox.unread }) : folders;
  }

  /** A contract's name for people; contracts the shell does not know keep their ID. */
  function offerName(contract: string): string {
    const key = `contract.${contract}`;
    const name = t(key);
    return name === key ? contract : name;
  }

    function close() {
    dialog?.close();
  }
</script>

<dialog bind:this={dialog} onclose={() => (shell.sheet = null)} aria-labelledby="accounts-title">
  <header>
    <h2 id="accounts-title">{t("accounts.title")}</h2>
    <button class="ghost" onclick={close} aria-label={t("close")}>✕</button>
  </header>

  {#if accounts.length}
    <ul class="accounts">
      {#each accounts as account (account.id)}
        <li>
          <div class="who">
            <strong>{account.name}</strong>
            <span>{hostOf(account.server)} · {summary(mailboxes[account.id])}</span>
            <span class="offers">{account.offers.map(offerName).join(" · ")}</span>
          </div>
          {#if confirming === account.id}
            <span class="confirm">
              {t("accounts.confirmRemove")}
              <button class="danger" onclick={() => remove(account.id)}>{t("accounts.remove")}</button>
              <button class="ghost" onclick={() => (confirming = null)}>{t("cancel")}</button>
            </span>
          {:else}
            <button class="ghost" onclick={() => (confirming = account.id)}>{t("accounts.remove")}</button>
          {/if}
        </li>
      {/each}
    </ul>
  {:else}
    <p class="muted">{t("accounts.none")}</p>
  {/if}

  <form onsubmit={add}>
    <h3>{t("accounts.add")}</h3>
    <label>
      {t("accounts.server")}
      <input bind:value={server} placeholder="mail.example.com" required autocomplete="url" />
    </label>
    <div class="methods" role="radiogroup" aria-label={t("accounts.method")}>
      <label class="method"><input type="radio" bind:group={method} value="browser" /> {t("accounts.browser")}</label>
      <label class="method"><input type="radio" bind:group={method} value="password" /> {t("accounts.appPassword")}</label>
    </div>
    {#if method === "browser"}
      <details>
        <summary>{t("accounts.idp")}</summary>
        <p class="muted small">{t("accounts.idpHelp")}</p>
        <label>
          {t("accounts.issuer")}
          <input bind:value={issuer} placeholder="https://id.example.com" autocomplete="off" />
        </label>
        <label>
          {t("accounts.clientId")}
          <input bind:value={clientId} placeholder="stillpost" autocomplete="off" />
        </label>
      </details>
    {:else}
      <label>
        {t("accounts.username")}
        <input bind:value={username} placeholder="jane@example.com" required autocomplete="username" />
      </label>
      <label>
        {t("accounts.appPassword")}
        <input bind:value={password} type="password" required autocomplete="current-password" />
      </label>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <button class="primary" disabled={busy}>
      {#if busy}{t(method === "browser" ? "accounts.waiting" : "accounts.signingIn")}{:else}{t("accounts.submit")}{/if}
    </button>
    <p class="muted small">
      {t(method === "browser" ? "accounts.browserHelp" : "accounts.passwordHelp")}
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
