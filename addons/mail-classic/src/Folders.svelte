<script lang="ts">
  import { Button } from "@stillpost/components";
  import type { Account, Mailbox, Stillpost } from "@stillpost/sdk";

  import { type FolderSettings, NO_SETTINGS, arrange, iconOf, moveBefore, settingsKey } from "./folders";
  import { errorMessage, t } from "./i18n.svelte";
  import Icon from "./Icon.svelte";
  import { ICON_NAMES, type IconName } from "./icons";

  let {
    stillpost,
    accounts,
    folders,
    open,
    onopen,
  }: {
    stillpost: Stillpost;
    accounts: Account[];
    folders: Record<string, Mailbox[]>;
    open: { account: string; mailbox: string } | null;
    onopen: (account: string, mailbox: string) => void;
  } = $props();

  let settings: Record<string, FolderSettings> = $state({});
  let editing: string | null = $state(null);
  let picking: string | null = $state(null);
  let dragging: string | null = null;
  let error: string | null = $state(null);

  $effect(() => {
    for (const { id } of accounts) {
      if (id in settings) continue;
      settings[id] = NO_SETTINGS;
      stillpost.storage
        .get<FolderSettings>(settingsKey(id))
        .then((stored) => stored && (settings[id] = { ...NO_SETTINGS, ...stored }))
        .catch((e) => (error = errorMessage(e)));
    }
  });

  const mine = (account: string) => settings[account] ?? NO_SETTINGS;
  const arranged = (account: string) => arrange(folders[account] ?? [], mine(account));

  function save(account: string, change: Partial<FolderSettings>) {
    const next = { ...$state.snapshot(mine(account)), ...change };
    settings[account] = next;
    stillpost.storage.set(settingsKey(account), next).catch((e) => (error = errorMessage(e)));
  }

  function moveTo(account: string, id: string, before: string | null) {
    save(account, { order: moveBefore(arranged(account).map((f) => f.id), id, before) });
  }

  function shift(account: string, id: string, by: -1 | 1) {
    const order = arranged(account).map((f) => f.id);
    const at = order.indexOf(id);
    moveTo(account, id, by === -1 ? (order[at - 1] ?? order[0]!) : (order[at + 2] ?? null));
  }

  function toggleHidden(account: string, id: string) {
    const hidden = mine(account).hidden;
    save(account, { hidden: hidden.includes(id) ? hidden.filter((h) => h !== id) : [...hidden, id] });
  }

  function setIcon(account: string, id: string, icon: IconName) {
    save(account, { icons: { ...mine(account).icons, [id]: icon } });
    picking = null;
  }
</script>

<nav aria-label={t("folders")} class:wide={editing !== null}>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if accounts.length === 0}<p class="muted">{t("noAccounts")}</p>{/if}
  {#each accounts as account (account.id)}
    {@const isEditing = editing === account.id}
    {@const hidden = mine(account.id).hidden}
    <div class="account">
      <h2>{account.name}</h2>
      <Button variant="quiet" aria-pressed={isEditing} onclick={() => ((editing = isEditing ? null : account.id), (picking = null))}>
        {t(isEditing ? "folders.done" : "folders.edit")}
      </Button>
    </div>
    <ul>
      {#each arranged(account.id).filter((f) => isEditing || !hidden.includes(f.id)) as folder, i (folder.id)}
        {@const icon = iconOf(folder, mine(account.id))}
        {#if isEditing}
          <li
            class="editing"
            class:hidden={hidden.includes(folder.id)}
            draggable="true"
            ondragstart={(e) => {
              dragging = folder.id;
              e.dataTransfer?.setData("text/plain", folder.id);
            }}
            ondragover={(e) => e.preventDefault()}
            ondrop={(e) => {
              e.preventDefault();
              if (dragging && dragging !== folder.id) moveTo(account.id, dragging, folder.id);
              dragging = null;
            }}
          >
            <span class="grip" aria-hidden="true">⠿</span>
            <button
              class="icon"
              aria-label={t("folders.changeIcon", { name: folder.name })}
              aria-expanded={picking === folder.id}
              onclick={() => (picking = picking === folder.id ? null : folder.id)}
            >
              <Icon name={icon} />
            </button>
            <span class="name" title={folder.name}>{folder.name}</span>
            <button aria-label={t("folders.up", { name: folder.name })} disabled={i === 0} onclick={() => shift(account.id, folder.id, -1)}>↑</button>
            <button aria-label={t("folders.down", { name: folder.name })} onclick={() => shift(account.id, folder.id, 1)}>↓</button>
            <button
              aria-label={t(hidden.includes(folder.id) ? "folders.showLabel" : "folders.hideLabel", { name: folder.name })}
              onclick={() => toggleHidden(account.id, folder.id)}
            >
              {t(hidden.includes(folder.id) ? "folders.show" : "folders.hide")}
            </button>
          </li>
          {#if picking === folder.id}
            <li class="picker" role="group" aria-label={t("folders.icons", { name: folder.name })}>
              {#each ICON_NAMES as name (name)}
                <button aria-label={t(`icon.${name}`)} title={t(`icon.${name}`)} aria-pressed={icon === name} onclick={() => setIcon(account.id, folder.id, name)}>
                  <Icon {name} size={18} />
                </button>
              {/each}
            </li>
          {/if}
        {:else}
          <li>
            <button
              class="folder"
              class:active={open?.account === account.id && open.mailbox === folder.id}
              onclick={() => onopen(account.id, folder.id)}
            >
              <Icon name={icon} />
              <span class="name" title={folder.name}>{folder.name}</span>
              {#if folder.unread}<span class="count">{folder.unread}</span>{/if}
            </button>
          </li>
        {/if}
      {/each}
    </ul>
  {/each}
</nav>

<style>
  nav {
    width: 240px;
    flex: none;
    box-sizing: border-box;
    padding: 12px 10px;
    overflow-y: auto;
    border-right: 1px solid var(--line);
    background: var(--surface);
  }
  /* The edit controls need room beside the names. */
  nav.wide {
    width: 360px;
  }
  .account {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 0 0 4px 8px;
  }
  h2 {
    margin: 0;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  ul {
    list-style: none;
    margin: 0 0 16px;
    padding: 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: 6px;
    border-radius: var(--radius);
  }
  button {
    all: unset;
    box-sizing: border-box;
    cursor: pointer;
    border-radius: 6px;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  button:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .folder {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    color: var(--muted);
  }
  .folder .name {
    color: var(--ink);
  }
  .folder:hover,
  .folder.active {
    background: var(--hover);
  }
  .folder.active {
    box-shadow: inset 3px 0 var(--accent);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    color: var(--accent);
    font-weight: 600;
  }
  .editing {
    padding: 3px 4px;
    cursor: grab;
  }
  .editing.hidden .name,
  .editing.hidden .icon {
    opacity: 0.45;
  }
  .editing button {
    padding: 3px 6px;
    color: var(--muted);
    font-size: 12px;
  }
  .editing button:hover:not(:disabled) {
    background: var(--hover);
    color: var(--ink);
  }
  .editing .icon {
    color: var(--ink);
  }
  .grip {
    color: var(--muted);
  }
  .picker {
    flex-wrap: wrap;
    gap: 2px;
    margin: 2px 0 6px 22px;
    padding: 6px;
    background: var(--paper);
    border: 1px solid var(--line);
  }
  .picker button {
    padding: 5px;
    color: var(--ink);
  }
  .picker button:hover,
  .picker button[aria-pressed="true"] {
    background: var(--hover);
  }
  .picker button[aria-pressed="true"] {
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .error {
    color: #c2362f;
    margin: 8px;
  }
  .muted {
    color: var(--muted);
    margin: 8px;
  }
</style>
