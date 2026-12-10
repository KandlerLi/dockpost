<script lang="ts">
  import AccountsSheet from "./lib/AccountsSheet.svelte";
  import AddonFrame from "./lib/AddonFrame.svelte";
  import type { AddonView } from "./lib/addons";
  import CommandPalette from "./lib/CommandPalette.svelte";
  import { shortcutLabel } from "./lib/commands";
  import { listAddonViews } from "./lib/core";
  import { t, wanted } from "./lib/i18n.svelte";
  import LinkDialog from "./lib/LinkDialog.svelte";
  import Logo from "./lib/Logo.svelte";
  import Rail from "./lib/Rail.svelte";
  import SettingsSheet from "./lib/SettingsSheet.svelte";
  import UpdateNotice from "./lib/UpdateNotice.svelte";
  import { registerCommand, shell, unregisterCommands } from "./lib/shell.svelte";

  const shortcut = shortcutLabel(navigator.userAgent);

  let views: AddonView[] = $state([]);
  const showViews = (all: AddonView[]) => {
      views = all.filter((v) => v.slot?.endsWith(".view"));
      shell.views = views;
      shell.rail = views.map(({ id, title, icon }) => ({ id, title, icon }));
      if (!views.some((v) => v.id === shell.active)) {
        shell.active = (views.find((v) => v.slot === "mail.view") ?? views[0])?.id ?? null;
      }
      unregisterCommands("open-");
      for (const view of views) {
        registerCommand({
          id: `open-${view.id}`,
          get title() {
            return t("command.open", { title: view.title });
          },
          run: () => {
            shell.active = view.id;
          },
        });
      }
  };

  $effect(() => {
    void shell.addonsChanged;
    listAddonViews()
      .then(showViews)
      .catch(() => {});
  });

  $effect(() => {
    document.documentElement.lang = wanted();
  });

  function onKeydown(event: KeyboardEvent) {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      shell.paletteOpen = !shell.paletteOpen;
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="shell">
  <Rail />
  <main data-dock="main">
    {#each views as view (`${view.id}@${view.version}`)}
      <div class="view" hidden={shell.active !== view.id}><AddonFrame {view} /></div>
    {:else}
      <div class="empty">
        <div class="mark"><Logo size={56} /></div>
        <h1>{t("empty.title")}</h1>
        <p>{t("empty.before")} <kbd>{shortcut}</kbd> {t("empty.after")}</p>
      </div>
    {/each}
  </main>
</div>

<CommandPalette />
<AccountsSheet />
<LinkDialog />
<SettingsSheet />
<UpdateNotice />

{#if shell.notice}
  <div class="notice" role="status">{shell.notice}</div>
{/if}

<style>
  .shell {
    height: 100%;
    display: flex;
  }
  main {
    flex: 1;
    min-width: 0;
    display: grid;
    place-items: center;
  }
  .view {
    align-self: stretch;
    justify-self: stretch;
    min-height: 0;
  }
  .empty {
    text-align: center;
    color: var(--muted);
    animation: settle 400ms var(--ease);
  }
  .mark {
    color: var(--line);
    display: inline-block;
  }
  h1 {
    margin: 14px 0 6px;
    font-size: 17px;
    font-weight: 600;
    color: var(--ink);
  }
  p {
    margin: 0;
  }
  .notice {
    position: fixed;
    bottom: 24px;
    left: 50%;
    translate: -50% 0;
    padding: 10px 16px;
    border-radius: var(--radius);
    background: var(--ink);
    color: var(--paper);
    box-shadow: var(--shadow);
    animation: settle var(--fast) var(--ease);
  }
  @keyframes settle {
    from {
      opacity: 0;
      transform: translateY(4px);
    }
  }
</style>
