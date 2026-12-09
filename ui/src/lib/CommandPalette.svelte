<script lang="ts">
  import { type Command, filterCommands } from "./commands";
  import { t } from "./i18n.svelte";
  import { shell } from "./shell.svelte";

  let query = $state("");
  let selected = $state(0);
  let input: HTMLInputElement | undefined = $state();
  let returnFocus: HTMLElement | null = null;

  const results = $derived(filterCommands(shell.commands, query));
  const activeId = $derived.by(() => {
    const command = results[selected];
    return command ? `command-${command.id}` : undefined;
  });

  $effect(() => {
    if (shell.paletteOpen && input) {
      returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      query = "";
      selected = 0;
      input.focus();
    }
  });

  function close() {
    shell.paletteOpen = false;
    returnFocus?.focus();
  }

  function run(command: Command | undefined) {
    if (!command) return;
    close();
    void command.run();
  }

  function onKeydown(event: KeyboardEvent) {
    const count = results.length;
    if (event.key === "ArrowDown" && count) {
      selected = (selected + 1) % count;
    } else if (event.key === "ArrowUp" && count) {
      selected = (selected - 1 + count) % count;
    } else if (event.key === "Enter") {
      run(results[selected]);
    } else if (event.key === "Escape") {
      close();
    } else {
      return;
    }
    event.preventDefault();
  }
</script>

{#if shell.paletteOpen}
  <div class="backdrop" role="presentation" onclick={close}></div>
  <div class="palette" role="dialog" aria-modal="true" aria-label={t("palette.label")}>
    <input
      bind:this={input}
      bind:value={query}
      oninput={() => (selected = 0)}
      onkeydown={onKeydown}
      role="combobox"
      aria-expanded="true"
      aria-controls="command-results"
      aria-activedescendant={activeId}
      placeholder={t("palette.placeholder")}
      autocomplete="off"
      spellcheck="false"
    />
    <ul id="command-results" role="listbox" aria-label={t("palette.results")}>
      {#each results as command, i (command.id)}
        <!-- Keyboard selection runs through the combobox input (aria-activedescendant). -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li
          id="command-{command.id}"
          role="option"
          aria-selected={i === selected}
          onclick={() => run(command)}
          onmousemove={() => (selected = i)}
        >
          {command.title}
          {#if command.shortcut}<kbd>{command.shortcut}</kbd>{/if}
        </li>
      {:else}
        <li class="none">{t("palette.none")}</li>
      {/each}
    </ul>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgb(0 0 0 / 0.18);
    animation: fade var(--fast) var(--ease);
  }
  .palette {
    position: fixed;
    top: 18vh;
    left: 50%;
    width: min(560px, calc(100vw - 32px));
    translate: -50% 0;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 14px;
    box-shadow: var(--shadow);
    overflow: hidden;
    animation: rise var(--fast) var(--ease);
  }
  input {
    width: 100%;
    padding: 16px 18px;
    border: 0;
    border-bottom: 1px solid var(--line);
    background: transparent;
    font-size: 16px;
    outline: none;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 6px;
    max-height: 320px;
    overflow-y: auto;
  }
  li {
    display: flex;
    justify-content: space-between;
    padding: 9px 12px;
    border-radius: 8px;
    cursor: pointer;
  }
  kbd {
    color: var(--muted);
    font: inherit;
    font-size: 12px;
  }
  li[aria-selected="true"] {
    background: var(--hover);
  }
  .none {
    color: var(--muted);
    cursor: default;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(-6px) scale(0.98);
    }
  }
</style>
