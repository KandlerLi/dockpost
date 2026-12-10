<script lang="ts">
  import { isNewer, needsConsent } from "./addons";
  import {
    type AddonSummary,
    errorMessage,
    inspectAddon,
    type InstalledAddon,
    installAddon,
    listAddons,
    registryDownload,
    registryIndex,
    type RegistryIndex,
    uninstallAddon,
  } from "./core";
  import { CATALOGS, chooseLanguage, language, languageName, systemLanguage, t } from "./i18n.svelte";
  import { notify, shell } from "./shell.svelte";
  import { setUpdatesEnabled, updatesEnabled } from "./updates";

  let dialog: HTMLDialogElement | undefined = $state();
  let addons: InstalledAddon[] = $state([]);
  let pending: { bytes: Uint8Array; summary: AddonSummary } | null = $state(null);
  let error: string | null = $state(null);
  let busy = $state(false);
  let registry: RegistryIndex | null = $state(null);
  let registryError: string | null = $state(null);
  /** The add-on whose Remove was pressed once; a second press removes it. */
  let removing: string | null = $state(null);

  $effect(() => {
    if (shell.sheet === "settings" && dialog && !dialog.open) {
      dialog.showModal();
      void refresh();
      registryIndex()
        .then((index) => ((registry = index), (registryError = null)))
        .catch((e) => (registryError = errorMessage(e)));
    }
  });

  async function refresh() {
    addons = await listAddons().catch(() => []);
  }

  async function picked(event: Event & { currentTarget: HTMLInputElement }) {
    const file = event.currentTarget.files?.[0];
    event.currentTarget.value = "";
    if (file) await offer(() => file.arrayBuffer().then((b) => new Uint8Array(b)));
  }

  /** Shows what a package asks for, or installs it at once when it asks nothing new. */
  async function offer(read: () => Promise<Uint8Array>) {
    error = null;
    busy = true;
    try {
      const bytes = await read();
      const summary = await inspectAddon(bytes);
      if (needsConsent(summary)) pending = { bytes, summary };
      else await install(bytes, summary);
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  const installedVersion = (id: string) => addons.find((a) => a.id === id)?.version;
  const latest = (listing: RegistryIndex["addons"][number]) =>
    listing.versions.reduce((a, b) => (isNewer(b.version, a.version) ? b : a));

  async function install(bytes: Uint8Array, summary: AddonSummary) {
    busy = true;
    try {
      await installAddon(bytes);
      pending = null;
      notify(t("addons.installed", { title: summary.title, version: summary.version }));
      shell.addonsChanged++;
      await refresh();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  async function uninstall(addon: InstalledAddon) {
    if (removing !== addon.id) {
      removing = addon.id;
      return;
    }
    removing = null;
    error = null;
    try {
      await uninstallAddon(addon.id);
      notify(t("addons.removed", { title: addon.title }));
      shell.addonsChanged++;
      await refresh();
    } catch (e) {
      error = errorMessage(e);
    }
  }

  const permission = (p: string) => {
    const key = `permission.${p}`;
    const text = t(key);
    return text === key ? p : text;
  };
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
  <label class="check">
    <input type="checkbox" checked={updatesEnabled(localStorage)} onchange={(e) => setUpdatesEnabled(localStorage, e.currentTarget.checked)} />
    {t("settings.updates")}
  </label>

  <h3>{t("addons.title")}</h3>
  {#if pending}
    {@const s = pending.summary}
    <section class="consent" aria-label={t("addons.consent", { title: s.title })}>
      <strong>{s.title}</strong>
      <span class="muted">{s.installed ? t("addons.update", { from: s.installed, to: s.version }) : s.version} · {s.id}</span>
      {#if !s.signed}
        <p class="warning" role="alert">{t("addons.unsigned")}</p>
      {:else if s.keyChanged}
        <p class="warning" role="alert">{t("addons.keyChanged", { key: s.key ?? "" })}</p>
      {:else}
        <span class="muted">{t("addons.signed", { key: s.key ?? "" })}</span>
      {/if}
      <p>{t("addons.asks")}</p>
      <ul>
        {#each s.permissions as p (p)}
          <li>{permission(p)}{#if s.installed && s.newPermissions.includes(p)} <em>{t("addons.new")}</em>{/if}</li>
        {/each}
        {#each s.network as host (host)}
          <li>{t("addons.network", { host })}{#if s.installed && s.newNetwork.includes(host)} <em>{t("addons.new")}</em>{/if}</li>
        {/each}
        {#if s.signsIn}<li>{t("addons.signsIn")}</li>{/if}
        {#each s.actions as action (action)}<li>{t("addons.action", { action })}</li>{/each}
        {#if !s.permissions.length && !s.network.length && !s.signsIn}<li>{t("addons.nothing")}</li>{/if}
      </ul>
      <div class="buttons">
        <button class="ghost" onclick={() => (pending = null)}>{t("addons.cancel")}</button>
        <button class="primary" disabled={busy} onclick={() => pending && install(pending.bytes, pending.summary)}>
          {t("addons.install")}
        </button>
      </div>
    </section>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <ul class="addons">
    {#each addons as addon (addon.id)}
      <li>
        <span class="name">
          {addon.title} <span class="muted">{addon.version}</span>
          {#if addon.revoked}<span class="warning" role="alert">{t("addons.revoked")}</span>{/if}
        </span>
        {#if addon.builtIn}
          <span class="muted">{t("addons.builtIn")}</span>
        {:else}
          <button class="ghost" class:danger={removing === addon.id} onclick={() => uninstall(addon)}>
            {t(removing === addon.id ? "addons.confirmRemove" : "addons.remove")}
          </button>
        {/if}
      </li>
    {/each}
  </ul>
  <label class="file">
    <input type="file" accept=".zip,application/zip" onchange={picked} />
    <span class="ghost">{t("addons.fromFile")}</span>
  </label>

  <h3>{t("registry.title")}</h3>
  {#if registryError}
    <p class="muted">{registryError}</p>
  {:else if !registry}
    <p class="muted">{t("registry.loading")}</p>
  {:else}
    <ul class="addons registry">
      {#each registry.addons.filter((l) => l.versions.length) as listing (listing.id)}
        {@const release = latest(listing)}
        {@const installed = installedVersion(listing.id)}
        <li>
          <span class="name">
            {listing.name} <span class="muted">{release.version}</span>
            {#if release.verified}<span class="verified" title={t("registry.verifiedHelp")}>{t("registry.verified")}</span>{/if}
            <span class="muted description">{listing.description}</span>
          </span>
          {#if !installed}
            <button class="ghost" disabled={busy} onclick={() => offer(() => registryDownload(listing.id, release.version))}>
              {t("addons.install")}
            </button>
          {:else if isNewer(release.version, installed)}
            <button class="ghost" disabled={busy} onclick={() => offer(() => registryDownload(listing.id, release.version))}>
              {t("registry.update", { version: release.version })}
            </button>
          {:else}
            <span class="muted">{t("registry.installed")}</span>
          {/if}
        </li>
      {:else}
        <li class="muted">{t("registry.empty")}</li>
      {/each}
    </ul>
  {/if}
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
  label.check {
    flex-direction: row;
    align-items: center;
    margin-top: 12px;
    color: var(--ink);
  }
  select {
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--paper);
    color: var(--ink);
    font: inherit;
  }
  h3 {
    margin: 22px 0 8px;
    font-size: 14px;
  }
  .consent {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 12px;
    margin-bottom: 10px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--paper);
    font-size: 13px;
  }
  .consent p {
    margin: 8px 0 0;
  }
  .consent ul {
    margin: 4px 0;
    padding-left: 18px;
  }
  em {
    color: var(--accent);
    font-style: normal;
    font-weight: 600;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .primary {
    border: 0;
    padding: 6px 12px;
    border-radius: 8px;
    background: var(--accent);
    color: var(--accent-ink);
    font: inherit;
    cursor: pointer;
  }
  .addons {
    list-style: none;
    margin: 0 0 8px;
    padding: 0;
    font-size: 13px;
  }
  .addons li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 4px 0;
  }
  .description {
    display: block;
    margin: 2px 0 0;
  }
  .name .warning {
    display: block;
  }
  .verified {
    margin-left: 4px;
    padding: 1px 6px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
    font-size: 11px;
  }
  .file input {
    position: absolute;
    opacity: 0;
    width: 1px;
    height: 1px;
  }
  .file span {
    color: var(--accent);
    align-self: flex-start;
  }
  .file:focus-within span {
    outline: 2px solid var(--accent);
  }
  .warning {
    margin: 6px 0 0;
    padding: 8px 10px;
    border-radius: 8px;
    background: rgb(192 57 43 / 0.1);
    color: #c0392b;
  }
  .danger {
    color: #c0392b;
  }
  .error {
    color: #c0392b;
    font-size: 13px;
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
