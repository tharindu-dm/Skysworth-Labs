<!-- The stages on one scale. Dragging a marker changes that stage. -->
<script lang="ts">
  import { setStage, stages } from "./profile";
  import type { Mouse, ProfileSettings } from "./types";

  let { mouse, settings, onchange }: {
    mouse: Mouse;
    settings: ProfileSettings;
    onchange: (settings: ProfileSettings) => void;
  } = $props();

  const used = $derived(stages(settings));
  // The common range, widened when a stage is faster.
  const max = $derived(Math.max(6400, ...used));
</script>

<div class="track">
  {#each used as dpi, i (i)}
    <input type="range" aria-label="Stage {i + 1} on the DPI scale" min={mouse.dpi_min} {max}
      step={mouse.dpi_step} value={dpi}
      class:default={settings.default_dpi_index === i}
      class:shift={settings.shift_dpi_index === i}
      oninput={(e) => onchange(setStage(mouse, settings, i, e.currentTarget.valueAsNumber))} />
  {/each}
</div>
<div class="scale"><span>{mouse.dpi_min}</span><span>{max} DPI</span></div>
<p><i class="default"></i> Default <i class="shift"></i> Shift</p>

<style>
  .track { position: relative; height: 28px; }
  .track::before { content: ""; position: absolute; inset: 12px 0; background: #2b2e34; border-radius: 2px; }
  input { position: absolute; inset: 0; width: 100%; margin: 0; appearance: none; background: none; pointer-events: none; }
  input::-webkit-slider-thumb { appearance: none; width: 18px; height: 18px; border-radius: 50%; background: #fff; border: 3px solid #6b7280; pointer-events: auto; cursor: ew-resize; }
  input.default::-webkit-slider-thumb { border-color: var(--accent); }
  input.shift::-webkit-slider-thumb { border-color: var(--warn); }
  input:focus-visible::-webkit-slider-thumb { outline: 2px solid var(--accent); outline-offset: 2px; }
  .scale { display: flex; justify-content: space-between; font-size: 12px; color: var(--dim); }
  p { display: flex; gap: 6px; align-items: center; justify-content: center; font-size: 12px; color: var(--dim); }
  i { width: 10px; height: 10px; border-radius: 50%; margin-left: 10px; }
  i.default { background: var(--accent); }
  i.shift { background: var(--warn); }
</style>
