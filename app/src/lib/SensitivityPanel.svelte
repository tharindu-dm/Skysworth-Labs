<script lang="ts">
  import { STAGES, addStage, removeStage, setStage, stages } from "./profile";
  import type { Mouse, ProfileSettings } from "./types";

  let { mouse, settings, onchange }: {
    mouse: Mouse;
    settings: ProfileSettings;
    onchange: (settings: ProfileSettings) => void;
  } = $props();

  const used = $derived(stages(settings));
</script>

<h3>DPI speeds</h3>
<div class="head"><span>#</span><span>DPI</span><span>Default</span><span>Shift</span></div>
{#each used as dpi, i (i)}
  <div class="stage">
    <span class="number">{i + 1}</span>
    <input type="number" aria-label="Stage {i + 1} DPI" min={mouse.dpi_min} max={mouse.dpi_max}
      step={mouse.dpi_step} value={dpi}
      onchange={(e) => {
        const next = setStage(mouse, settings, i, e.currentTarget.valueAsNumber);
        e.currentTarget.value = String(next.dpi[i]);
        onchange(next);
      }} />
    <input type="radio" name="default" aria-label="Stage {i + 1} is default"
      checked={settings.default_dpi_index === i}
      onchange={() => onchange({ ...settings, default_dpi_index: i })} />
    <input type="radio" name="shift" aria-label="Stage {i + 1} is shift"
      checked={settings.shift_dpi_index === i}
      onchange={() => onchange({ ...settings, shift_dpi_index: i })} />
    <button aria-label="Remove stage {i + 1}" disabled={used.length <= 1}
      onclick={() => onchange(removeStage(settings, i))}>✕</button>
  </div>
{/each}
<button class="add" disabled={used.length >= STAGES} onclick={() => onchange(addStage(mouse, settings))}>
  + Add DPI speed
</button>

<h3>Report rate (per second)</h3>
<div class="rates">
  {#each [...mouse.supported_rates_ms].reverse() as ms (ms)}
    <button class:selected={settings.report_rate_ms === ms} aria-pressed={settings.report_rate_ms === ms}
      onclick={() => onchange({ ...settings, report_rate_ms: ms })}>{1000 / ms}</button>
  {/each}
</div>

<style>
  h3 { margin: 22px 0 10px; font-size: 12px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.06em; color: var(--dim); }
  .head, .stage { display: grid; grid-template-columns: 18px 1fr 56px 40px 34px; gap: 8px; align-items: center; }
  .head { font-size: 11px; color: var(--dim); margin-bottom: 6px; }
  .stage { margin-bottom: 8px; }
  .number { color: var(--dim); }
  input[type="radio"] { accent-color: var(--accent); justify-self: center; }
  input[type="number"] { background: #000; border: 1px solid var(--line); border-radius: 6px; padding: 6px 8px; width: 100%; min-width: 0; }
  .stage button { padding: 4px 0; background: none; border: none; color: var(--dim); }
  .add { width: 100%; }
  .rates { display: grid; grid-template-columns: repeat(4, 1fr); gap: 6px; }
  .rates button { padding: 8px 0; }
  .rates button.selected { background: var(--accent); border-color: var(--accent); color: #1a0800; font-weight: 700; }
</style>
