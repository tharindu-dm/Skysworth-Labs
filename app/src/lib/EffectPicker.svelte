<script lang="ts">
  import ColorPicker from "./ColorPicker.svelte";
  import { EFFECTS, changeEffect } from "./effect";
  import type { Effect } from "./types";

  let { effect, onchange }: { effect: Effect; onchange: (effect: Effect) => void } = $props();
</script>

<label class="field">Effect
  <select value={effect.effect}
    onchange={(e) => onchange(changeEffect(effect, e.currentTarget.value as Effect["effect"]))}>
    {#each Object.entries(EFFECTS) as [value, name] (value)}
      <option {value}>{name}</option>
    {/each}
  </select>
</label>

{#if effect.effect === "static" || effect.effect === "breathe"}
  <ColorPicker color={effect.color} onchange={(color) => onchange({ ...effect, color })} />
{/if}

{#if effect.effect === "breathe" || effect.effect === "cycle"}
  <label class="field">One cycle: {(effect.period_ms / 1000).toFixed(1)} s
    <input type="range" min="1000" max="20000" step="500" value={effect.period_ms}
      oninput={(e) => onchange({ ...effect, period_ms: e.currentTarget.valueAsNumber })} />
  </label>
  <label class="field">Brightness: {effect.brightness}%
    <input type="range" min="1" max="100" value={effect.brightness}
      oninput={(e) => onchange({ ...effect, brightness: e.currentTarget.valueAsNumber })} />
  </label>
{/if}

<style>
  .field { display: block; margin: 14px 0; font-size: 12px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.05em; color: var(--dim); }
  select { display: block; width: 100%; margin-top: 6px; background: #000; color: var(--text); border: 1px solid var(--line); border-radius: 6px; padding: 7px; }
  input { display: block; width: 100%; margin-top: 6px; accent-color: var(--accent); }
</style>
