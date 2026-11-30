<!-- Technical silhouette of a Desktop PC or Laptop matching MouseArt and KeyboardArt. -->
<script lang="ts">
  import type { ChassisKind } from "./types";

  let { chassis = "laptop", accent = true }: {
    chassis?: ChassisKind;
    accent?: boolean;
  } = $props();
</script>

{#if chassis === "desktop"}
  <svg viewBox="0 0 360 220" role="img" aria-label="Desktop PC">
    <!-- Monitor -->
    <rect class="body" x="24" y="28" width="196" height="122" rx="8" />
    <rect class="screen" x="34" y="38" width="176" height="102" rx="3" />
    <path class="seam" d="M122 150 v26 M84 176 h76" />
    <path class="hud" d="M52 114 l30 -24 l28 14 l38 -36 l40 22" />
    <!-- Tower -->
    <rect class="body" x="244" y="22" width="92" height="162" rx="8" />
    <rect class="screen" x="256" y="36" width="68" height="96" rx="4" />
    <circle class="fan" cx="290" cy="68" r="18" />
    <circle class="fan" cx="290" cy="108" r="14" />
    <path class:glow={accent} class="led" d="M256 150 h68" />
    <circle class:glow={accent} class="dot" cx="314" cy="166" r="4" />
  </svg>
{:else}
  <svg viewBox="0 0 360 220" role="img" aria-label="Laptop">
    <!-- Lid & display -->
    <rect class="body" x="56" y="24" width="248" height="136" rx="10" />
    <rect class="screen" x="68" y="36" width="224" height="112" rx="4" />
    <circle class="seam" cx="180" cy="30" r="2" />
    <path class="hud" d="M88 122 l38 -28 l34 16 l46 -38 l58 26" />
    <!-- Hinge & deck -->
    <path class="body" d="M40 164 h280 l18 22 c3 4 0 8 -5 8 H27 c-5 0 -8 -4 -5 -8 z" />
    <rect class="screen" x="92" y="169" width="176" height="8" rx="2" />
    <rect class="screen" x="150" y="180" width="60" height="9" rx="3" />
    <path class:glow={accent} class="led" d="M164 160 h32" />
  </svg>
{/if}

<style>
  svg { width: 100%; height: 100%; display: block; }
  .body { fill: #24272d; stroke: #4a4f58; stroke-width: 2; }
  .screen { fill: #131418; stroke: #3a3f48; stroke-width: 1.5; }
  .seam { fill: none; stroke: #565c66; stroke-width: 2.5; stroke-linecap: round; }
  .fan { fill: none; stroke: #424751; stroke-width: 2; stroke-dasharray: 5 4; }
  .hud { fill: none; stroke: #5f6672; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; }
  .led { fill: none; stroke: #4a4f58; stroke-width: 3.5; stroke-linecap: round; }
  .led.glow { stroke: var(--accent); }
  .dot { fill: #4a4f58; }
  .dot.glow { fill: var(--accent); }
</style>
