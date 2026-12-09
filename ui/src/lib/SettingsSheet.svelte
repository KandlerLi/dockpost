<script lang="ts">
  import { CATALOGS, chooseLanguage, language, languageName, systemLanguage, t } from "./i18n.svelte";
  import { shell } from "./shell.svelte";

  let dialog: HTMLDialogElement | undefined = $state();

  $effect(() => {
    if (shell.sheet === "settings" && dialog && !dialog.open) dialog.showModal();
  });
</script>

<dialog bind:this={dialog} onclose={() => (shell.sheet = null)} aria-labelledby="settings-title">
  <header>
    <h2 id="settings-title">{t("settings.title")}</h2>
    <button class="ghost" onclick={() => dialog?.close()} aria-label={t("close")}>✕</button>
  </header>
  <label>
    {t("settings.language")}
    <select value={language.chosen ?? ""} onchange={(e) => chooseLanguage(e.currentTarget.value || null)}>
      <option value="">{t("settings.system", { language: languageName(systemLanguage()) })}</option>
      {#each Object.keys(CATALOGS) as tag (tag)}
        <option value={tag} lang={tag}>{languageName(tag)}</option>
      {/each}
    </select>
  </label>
  <p class="muted">{t("settings.languageHelp")}</p>
</dialog>

<style>
  dialog {
    width: min(440px, calc(100vw - 32px));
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
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 16px;
  }
  h2 {
    margin: 0;
    font-size: 17px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
    color: var(--muted);
  }
  select {
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--paper);
    color: var(--ink);
    font: inherit;
  }
  .muted {
    margin: 10px 0 0;
    color: var(--muted);
    font-size: 12px;
  }
  .ghost {
    border: 0;
    padding: 6px 10px;
    border-radius: 8px;
    background: transparent;
    color: var(--ink);
    font: inherit;
    cursor: pointer;
  }
  .ghost:hover {
    background: var(--hover);
  }
</style>
