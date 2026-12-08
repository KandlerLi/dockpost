<script lang="ts">
  import Logo from "./Logo.svelte";
  import { shell } from "./shell.svelte";
</script>

<nav class="rail" aria-label="Add-ons">
  <div class="logo"><Logo /></div>

  <ul>
    {#each shell.rail as entry (entry.id)}
      <li>
        <button
          class:active={shell.active === entry.id}
          aria-current={shell.active === entry.id ? "page" : undefined}
          title={entry.title}
          onclick={() => (shell.active = entry.id)}
        >
          {entry.title.slice(0, 1)}
        </button>
      </li>
    {/each}
  </ul>

  <button title="Accounts" aria-label="Accounts" onclick={() => (shell.sheet = "accounts")}>
    <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8ZM4.5 20a7.5 7.5 0 0 1 15 0" />
    </svg>
  </button>
  <button class="palette" title="Commands" aria-label="Commands" onclick={() => (shell.paletteOpen = true)}>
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
  svg path {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
  }
</style>
