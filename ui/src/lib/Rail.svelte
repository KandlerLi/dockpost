<script lang="ts">
  import { t } from "./i18n.svelte";
  import Logo from "./Logo.svelte";
  import { shell } from "./shell.svelte";

  /** Sets the icon through the CSSOM, which the shell's CSP allows where a style attribute is not. */
  const icon = (url: string) => (node: HTMLElement) => node.style.setProperty("--icon", `url("${encodeURI(url).replaceAll('"', "%22")}")`);
</script>

<nav class="rail" aria-label={t("rail.addons")}>
  <div class="logo"><Logo /></div>

  <ul>
    {#each shell.rail as entry (entry.id)}
      <li>
        <button
          class:active={shell.active === entry.id}
          aria-current={shell.active === entry.id ? "page" : undefined}
          title={entry.title}
          onclick={() => (shell.active = entry.id)}
          aria-label={entry.title}
        >
          {#if entry.icon}
            <span class="icon" {@attach icon(entry.icon)} aria-hidden="true"></span>
          {:else}
            {entry.title.slice(0, 1)}
          {/if}
        </button>
      </li>
    {/each}
  </ul>

  <button title={t("rail.accounts")} aria-label={t("rail.accounts")} onclick={() => (shell.sheet = "accounts")}>
    <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8ZM4.5 20a7.5 7.5 0 0 1 15 0" />
    </svg>
  </button>
  <button title={t("rail.settings")} aria-label={t("rail.settings")} onclick={() => (shell.sheet = "settings")}>
    <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM12 3v2.5M12 18.5V21M3 12h2.5M18.5 12H21M5.6 5.6l1.8 1.8M16.6 16.6l1.8 1.8M5.6 18.4l1.8-1.8M16.6 7.4l1.8-1.8" />
    </svg>
  </button>
  <button class="palette" title={t("rail.commands")} aria-label={t("rail.commands")} onclick={() => (shell.paletteOpen = true)}>
    <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M5 7h14M5 12h14M5 17h9" />
    </svg>
  </button>
</nav>

<style>
  .rail {
    width: var(--rail);
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 14px 0;
    border-right: 1px solid var(--line);
  }
  .logo {
    color: var(--ink);
    padding-bottom: 10px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  button {
    width: 40px;
    height: 40px;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: var(--radius);
    background: transparent;
    color: var(--muted);
    cursor: pointer;
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  button:hover {
    background: var(--hover);
    color: var(--ink);
  }
  button.active {
    background: var(--accent);
    color: var(--accent-ink);
  }
  /* A silhouette in the button's colour, like the built-in icons, whatever colours the file has. */
  .icon {
    width: 20px;
    height: 20px;
    background: currentColor;
    mask: var(--icon) center / contain no-repeat;
  }
  svg path {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
  }
</style>
