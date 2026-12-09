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
  import { shell } from "./lib/shell.svelte";

  const shortcut = shortcutLabel(navigator.userAgent);

  let mailView: AddonView | undefined = $state();
  listAddonViews()
    .then((views) => (mailView = views.find((v) => v.slot === "mail.view")))
    .catch(() => {});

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
    {#if mailView}
      <AddonFrame view={mailView} />
    {:else}
      <div class="empty">
        <div class="mark"><Logo size={56} /></div>
        <h1>{t("empty.title")}</h1>
        <p>{t("empty.before")} <kbd>{shortcut}</kbd> {t("empty.after")}</p>
      </div>
    {/if}
  </main>
</div>

<CommandPalette />
<AccountsSheet />
<LinkDialog />
<SettingsSheet />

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
