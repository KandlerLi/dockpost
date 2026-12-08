<script lang="ts">
  let { size = 28 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 48 48" aria-hidden="true">
  <rect x="13" y="8" width="29" height="21" rx="6" class="back" />
  <rect x="6" y="17" width="30" height="22" rx="6" class="front" />
  <path d="M10.5 22q10.5 8 21 0" class="flap" />
</svg>

<style>
  .back,
  .front {
    fill: currentColor;
  }
  .back {
    opacity: 0.45;
  }
  .flap {
    fill: none;
    stroke: var(--paper);
    stroke-width: 3;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
