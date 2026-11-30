<!-- Clean hardware peripheral icons for My Gear Peripherals tab. -->
<script lang="ts">
  let { kind, active = false }: {
    kind: "headset" | "gamepad" | "display" | "drive";
    active?: boolean;
  } = $props();
</script>

{#if kind === "headset"}
  <svg viewBox="0 0 120 100" role="img" aria-label="Headset">
    <path class="seam" d="M26 56 C26 24 94 24 94 56" />
    <rect class="body" x="18" y="48" width="16" height="32" rx="7" />
    <rect class="body" x="86" y="48" width="16" height="32" rx="7" />
    <path class:glow={active} class="led" d="M22 58 v12 M98 58 v12" />
  </svg>
{:else if kind === "gamepad"}
  <svg viewBox="0 0 140 100" role="img" aria-label="Controller">
    <path class="body" d="M36 30 h68 c10 0 18 8 20 20 l4 24 c1 8 -7 12 -14 7 l-14 -12 H40 L26 81 c-7 5 -15 1 -14 -7 l4 -24 c2 -12 10 -20 20 -20 Z" />
    <path class="seam" d="M36 44 v14 M29 51 h14" />
    <circle class="part" cx="56" cy="58" r="6" />
    <circle class="part" cx="84" cy="58" r="6" />
    <circle class:glow={active} class="dot" cx="100" cy="45" r="3" />
    <circle class="part" cx="108" cy="52" r="3" />
  </svg>
{:else if kind === "display"}
  <svg viewBox="0 0 140 100" role="img" aria-label="Display">
    <rect class="body" x="18" y="16" width="104" height="60" rx="5" />
    <rect class="part" x="24" y="22" width="92" height="48" rx="2" />
    <path class="seam" d="M70 76 v12 M48 88 h44" />
    <path class:glow={active} class="led" d="M62 72 h16" />
  </svg>
{:else}
  <svg viewBox="0 0 120 100" role="img" aria-label="Storage drive">
    <rect class="body" x="28" y="16" width="64" height="68" rx="6" />
    <rect class="part" x="38" y="26" width="44" height="34" rx="3" />
    <path class="seam" d="M38 72 h26" />
    <circle class:glow={active} class="dot" cx="78" cy="72" r="3.5" />
  </svg>
{/if}

<style>
  svg { width: 100%; height: 100%; display: block; }
  .body { fill: #26282d; stroke: #4a4f58; stroke-width: 2; }
  .part { fill: #16171a; stroke: #4a4f58; stroke-width: 1.5; }
  .seam { fill: none; stroke: #6a707c; stroke-width: 3; stroke-linecap: round; }
  .led { fill: none; stroke: #4a4f58; stroke-width: 3; stroke-linecap: round; }
  .led.glow { stroke: var(--accent); }
  .dot { fill: #4a4f58; }
  .dot.glow { fill: var(--accent); }
</style>
