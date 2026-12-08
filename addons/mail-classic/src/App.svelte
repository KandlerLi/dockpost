<script lang="ts">
  import type { Account, Mailbox, Stillpost } from "@stillpost/sdk";

  let { stillpost }: { stillpost: Stillpost } = $props();

  let accounts: Account[] = $state([]);
  let folders: Record<string, Mailbox[]> = $state({});
  let error: string | null = $state(null);

  async function load() {
    try {
      accounts = await stillpost.mail.accounts();
      for (const account of accounts) {
        folders[account.id] = await stillpost.mail.mailboxes(account.id);
      }
      error = null;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  $effect(() => {
    void load();
    return stillpost.on("mail.synced", () => void load());
  });

  const sorted = (list: Mailbox[] = []) =>
    [...list].sort((a, b) => a.sortOrder - b.sortOrder || a.name.localeCompare(b.name));
</script>

<nav aria-label="Folders">
  {#if error}
    <p class="error" role="alert">{error}</p>
  {:else if accounts.length === 0}
    <p class="muted">No accounts yet.</p>
  {/if}
  {#each accounts as account (account.id)}
    <h2>{account.name}</h2>
    <ul>
      {#each sorted(folders[account.id]) as folder (folder.id)}
        <li>
          <span>{folder.name}</span>
          {#if folder.unread}<span class="count">{folder.unread}</span>{/if}
        </li>
      {/each}
    </ul>
  {/each}
</nav>

<style>
  nav {
    width: 260px;
    height: 100vh;
    padding: 16px 10px;
    box-sizing: border-box;
    overflow-y: auto;
    border-right: 1px solid var(--line);
    background: var(--surface);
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
  li {
    display: flex;
    justify-content: space-between;
    padding: 6px 8px;
    border-radius: var(--radius);
  }
  li:hover {
    background: var(--hover);
  }
  .count {
    color: var(--accent);
    font-weight: 600;
  }
  .muted {
    color: var(--muted);
    margin: 8px;
  }
  .error {
    color: #c2362f;
    margin: 8px;
  }
</style>
