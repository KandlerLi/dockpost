<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";

  let {
    variant = "default",
    children,
    ...rest
  }: HTMLButtonAttributes & { variant?: "default" | "primary" | "quiet"; children: Snippet } = $props();
</script>

<button class={variant} {...rest}>{@render children()}</button>

<style>
  button {
    padding: 5px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--paper);
    color: var(--ink);
    font: inherit;
    cursor: pointer;
    transition: background var(--fast) var(--ease);
  }
  button:hover {
    background: var(--hover);
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  button:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .primary {
    border-color: transparent;
    background: var(--accent);
    color: var(--accent-ink);
  }
  .quiet {
    border-color: transparent;
    background: transparent;
  }
</style>
