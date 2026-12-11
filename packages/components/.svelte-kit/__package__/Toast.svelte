<script lang="ts">
  import type { Snippet } from "svelte";

  /** A short-lived status line at the bottom of the view, with an optional action. */
  let { children, action }: { children: Snippet; action?: Snippet } = $props();
</script>

<div class="toast" role="status">
  <span>{@render children()}</span>
  {#if action}{@render action()}{/if}
</div>

<style>
  .toast {
    position: fixed;
    bottom: 20px;
    left: 50%;
    translate: -50% 0;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 8px 10px 8px 16px;
    border-radius: var(--radius);
    background: var(--ink);
    color: var(--paper);
    box-shadow: var(--shadow);
    animation: rise var(--fast) var(--ease);
  }
  .toast :global(button) {
    background: transparent;
    border-color: color-mix(in srgb, var(--paper) 40%, transparent);
    color: var(--paper);
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .toast {
      animation: none;
    }
  }
</style>
