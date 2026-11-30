<script lang="ts">
  import EffectPicker from "./EffectPicker.svelte";
  import type { Effect } from "./types";

  let { zones, unknown, onchange }: {
    zones: Effect[];
    /** True if the stored effect is one Skysworth Labs does not know. */
    unknown: boolean;
    onchange: (zones: Effect[]) => void;
  } = $props();

  const NAMES = ["DPI lights", "Logo"];
  let zone = $state(0);
  let both = $derived(JSON.stringify(zones[0]) === JSON.stringify(zones[1]));
</script>

{#if unknown}
  <p>This profile uses an effect Skysworth Labs does not know. Saving replaces it.</p>
{/if}
<label class="both">
  <input type="checkbox" checked={both}
    onchange={(e) => {
      both = e.currentTarget.checked;
      if (both) onchange([zones[zone], zones[zone]]);
    }} /> Same on both zones
</label>
{#if !both}
  <div class="tabs">
    {#each NAMES as name, i (name)}
      <button class:selected={zone === i} aria-pressed={zone === i} onclick={() => (zone = i)}>{name}</button>
    {/each}
  </div>
{/if}
<EffectPicker effect={zones[both ? 0 : zone]}
  onchange={(effect) => onchange(both ? [effect, effect] : zones.with(zone, effect))} />

<style>
  p { color: var(--warn); }
  .both { display: flex; gap: 8px; align-items: center; margin-top: 14px; }
  input { accent-color: var(--accent); }
  .tabs { display: flex; gap: 6px; margin-top: 12px; }
  .tabs button { flex: 1; }
  .tabs button.selected { border-color: var(--accent); background: #000; }
</style>
