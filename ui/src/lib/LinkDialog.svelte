<script lang="ts">
  import { type ClickedLink, errorMessage, onLinkClicked, openLink } from "./core";
  import { t } from "./i18n.svelte";
  import { notify } from "./shell.svelte";

  let link: ClickedLink | null = $state(null);
  let dialog: HTMLDialogElement | undefined = $state();

  $effect(() => {
    onLinkClicked((clicked) => {
      link = clicked;
      if (dialog && !dialog.open) dialog.showModal();
    }).catch(() => {});
  });

  async function open() {
    const url = link?.url;
    dialog?.close();
    if (!url) return;
    try {
      await openLink(url);
    } catch (e) {
      notify(errorMessage(e));
    }
  }
</script>

<dialog bind:this={dialog} onclose={() => (link = null)} aria-labelledby="link-title">
  <h2 id="link-title">{t("link.title")}</h2>
  {#if link}
    <p class="target">{link.url}</p>
    {#if link.lookalike}<p class="warning" role="alert">{t("link.lookalike", { host: new URL(link.url).host })}</p>{/if}
  {/if}
  <div class="actions">
    <button class="ghost" onclick={() => dialog?.close()}>{t("cancel")}</button>
    <button class="primary" onclick={open}>{t("link.open")}</button>
  </div>
</dialog>

<style>
  dialog {
    width: min(480px, calc(100vw - 32px));
    padding: 20px 22px;
    border: 1px solid var(--line);
    border-radius: 14px;
    background: var(--surface);
    color: var(--ink);
    box-shadow: var(--shadow);
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 0.18);
  }
  h2 {
    margin: 0 0 10px;
    font-size: 17px;
  }
  .target {
    margin: 0;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--paper);
    font-family: ui-monospace, monospace;
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  .warning {
    margin: 10px 0 0;
    color: #c2362f;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
  button {
    border: 0;
    padding: 8px 14px;
    border-radius: 8px;
    font: inherit;
    cursor: pointer;
  }
  .ghost {
    background: transparent;
    color: var(--ink);
  }
  .ghost:hover {
    background: var(--hover);
  }
  .primary {
    background: var(--accent);
    color: var(--accent-ink);
  }
</style>
