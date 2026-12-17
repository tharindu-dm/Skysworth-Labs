<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import { overclock as ask } from "./daemon";
  import { defaultTuning, offsetBounds, pcieLabel } from "./overclock";
  import type { GpuTuning, OverclockCommand, OverclockView } from "./types";
  import { watch } from "./watch";
  import Untested from "../ui/Untested.svelte";

  let now = $state<OverclockView | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let draft = $state<GpuTuning | null>(null);
  let lockCore = $state(false);
  let lockMem = $state(false);
  let page: ReturnType<typeof watch<OverclockView>>;

  const coreLockMin = $derived(draft?.locked_core_min_mhz ?? 210);
  const coreLockMax = $derived(draft?.locked_core_max_mhz ?? now?.gpu?.core_max_mhz ?? null);
  const coreLockInvalid = $derived(
    lockCore && (coreLockMin == null || coreLockMin <= 0 || coreLockMax == null || coreLockMax <= 0),
  );

  const memLockMin = $derived(draft?.locked_mem_min_mhz ?? 405);
  const memLockMax = $derived(draft?.locked_mem_max_mhz ?? now?.gpu?.mem_max_mhz ?? null);
  const memLockInvalid = $derived(
    lockMem && (memLockMin == null || memLockMin <= 0 || memLockMax == null || memLockMax <= 0),
  );

  function syncDraft(view: OverclockView) {
    now = view;
    if (!draft && view.gpu) {
      draft = defaultTuning(view.gpu);
    }
  }

  async function apply(command: OverclockCommand) {
    busy = true;
    await page.change(() => ask(command));
    busy = false;
  }

  async function save() {
    if (!draft || !now?.gpu) return;
    if (coreLockInvalid || memLockInvalid) {
      error = "Enter both positive min and max MHz to lock clocks.";
      return;
    }
    const payload: GpuTuning = {
      ...$state.snapshot(draft),
      locked_core_min_mhz: lockCore ? (draft.locked_core_min_mhz ?? 210) : null,
      locked_core_max_mhz: lockCore ? (draft.locked_core_max_mhz ?? now.gpu.core_max_mhz) : null,
      locked_mem_min_mhz: lockMem ? (draft.locked_mem_min_mhz ?? 405) : null,
      locked_mem_max_mhz: lockMem ? (draft.locked_mem_max_mhz ?? now.gpu.mem_max_mhz) : null,
    };
    await apply({ cmd: "set_gpu_overclock", ...payload });
  }

  async function reset() {
    draft = null;
    lockCore = false;
    lockMem = false;
    await apply({ cmd: "reset_gpu_overclock" });
  }

  onMount(() => {
    page = watch(() => ask({ cmd: "overclock" }), { value: syncDraft, error: (e) => (error = e) }, 2000);
    return () => page.stop();
  });
</script>

<Untested>GPU tuning has not been tested on hardware. Applying or resetting these settings may fail or make the GPU unstable.</Untested>
{#if error}<p class="banner" role="alert">{error}</p>{/if}
{#if !now}
  {#if !error}<p class="empty">Reading GPU and CPU limits…</p>{/if}
{:else}
  {#if now.root}<p class="banner">{now.root}</p>{/if}
  <div class="grid">
    {#if now.gpu}
      {@const gpu = now.gpu}
      {@const bounds = offsetBounds(gpu)}
      <div class="wide">
        <Card>
          <h2>{gpu.name}</h2>
          <dl>
            <div><dt>Core Clock</dt><dd>{gpu.core_mhz ?? "—"} <span class="unit">/ {gpu.core_max_mhz ?? "—"} MHz</span></dd></div>
            <div><dt>Memory Clock</dt><dd>{gpu.mem_mhz ?? "—"} <span class="unit">/ {gpu.mem_max_mhz ?? "—"} MHz</span></dd></div>
            <div><dt>Power</dt><dd>{gpu.power_draw_w?.toFixed(1) ?? "—"} <span class="unit">/ {gpu.power_w ?? "—"} W</span></dd></div>
            <div><dt>P-State</dt><dd>{gpu.pstate ?? "—"}</dd></div>
            <div><dt>Link</dt><dd>{pcieLabel(gpu.pcie_gen, gpu.pcie_width)}</dd></div>
          </dl>
          {#if gpu.throttle_reasons.length > 0}
            <p class="dim">Active limiters: {gpu.throttle_reasons.join(", ")}</p>
          {/if}
        </Card>
      </div>

      {#if draft}
        {@const powerSupported = gpu.power_min_w != null && gpu.power_max_w != null && gpu.power_min_w < gpu.power_max_w}
        <Card>
          <h2>Clocks & Power</h2>
          <div class="field">
            <div class="row"><span>Core Clock Offset</span><b>{draft.core_offset_mhz >= 0 ? `+${draft.core_offset_mhz}` : draft.core_offset_mhz} MHz</b></div>
            <input type="range" min={bounds.min} max={bounds.max} step="5" bind:value={draft.core_offset_mhz} disabled={!!now.root || busy} />
          </div>
          <div class="field">
            <div class="row"><span>Memory Clock Offset</span><b>{draft.mem_offset_mhz >= 0 ? `+${draft.mem_offset_mhz}` : draft.mem_offset_mhz} MHz</b></div>
            <input type="range" min="-500" max="1000" step="25" bind:value={draft.mem_offset_mhz} disabled={!!now.root || busy} />
          </div>
          <div class="field">
            <div class="row"><span>Power Limit</span><b>{draft.power_w} W</b></div>
            <input type="range" min={gpu.power_min_w ?? draft.power_w} max={gpu.power_max_w ?? draft.power_w} step="1" bind:value={draft.power_w} disabled={!!now.root || busy || !powerSupported} />
            <span class="dim">
              {#if powerSupported}
                Default: {gpu.power_default_w ?? "—"} W · Max: {gpu.power_max_w ?? "—"} W
              {:else}
                Power limit adjustment is locked on this GPU ({gpu.power_default_w ?? gpu.power_w ?? "—"} W).
              {/if}
            </span>
          </div>
        </Card>

        <Card>
          <h2>Clock Locks & Driver</h2>
          <label class="check">
            <input type="checkbox" bind:checked={lockCore} disabled={!!now.root || busy} />
            <span>Lock Graphics Clock Range (MHz)</span>
          </label>
          {#if lockCore}
            <div class="pair">
              <label>Min <input type="number" min="210" max={gpu.core_max_mhz ?? 2100} bind:value={draft.locked_core_min_mhz} placeholder="210" /></label>
              <label>Max <input type="number" min="210" max={gpu.core_max_mhz ?? 2100} bind:value={draft.locked_core_max_mhz} placeholder={gpu.core_max_mhz != null ? String(gpu.core_max_mhz) : "Max"} /></label>
            </div>
            {#if coreLockInvalid}
              <p class="dim">Enter both positive min and max MHz to lock graphics clocks.</p>
            {/if}
          {/if}

          <label class="check">
            <input type="checkbox" bind:checked={lockMem} disabled={!!now.root || busy} />
            <span>Lock Memory Clock Range (MHz)</span>
          </label>
          {#if lockMem}
            <div class="pair">
              <label>Min <input type="number" min="200" max={gpu.mem_max_mhz ?? 8000} bind:value={draft.locked_mem_min_mhz} placeholder="405" /></label>
              <label>Max <input type="number" min="200" max={gpu.mem_max_mhz ?? 8000} bind:value={draft.locked_mem_max_mhz} placeholder={gpu.mem_max_mhz != null ? String(gpu.mem_max_mhz) : "Max"} /></label>
            </div>
            {#if memLockInvalid}
              <p class="dim">Enter both positive min and max MHz to lock memory clocks.</p>
            {/if}
          {/if}

          <label class="check">
            <input type="checkbox" bind:checked={draft.persistence} disabled={!!now.root || busy} />
            <span>NVML Persistence Mode</span>
          </label>

          <div class="actions">
            <button class="primary" onclick={save} disabled={!!now.root || busy || coreLockInvalid || memLockInvalid}>Apply</button>
            <button onclick={reset} disabled={!!now.root || busy}>Reset to Defaults</button>
          </div>
        </Card>
      {/if}
    {:else}
      <div class="wide"><Card><p class="dim">No NVIDIA GPU detected via NVML.</p></Card></div>
    {/if}

    <div class="wide">
      <Card>
        <h2>Processor: {now.cpu.model}</h2>
        <dl>
          <div><dt>PL1 (Sustained)</dt><dd>{now.cpu.pl1_w ?? "—"} W <span class="unit">(max {now.cpu.pl1_max_w ?? "—"} W)</span></dd></div>
          <div><dt>PL2 (Boost)</dt><dd>{now.cpu.pl2_w ?? "—"} W</dd></div>
        </dl>
        <div class="unsupported">
          <span class="tag">Unsupported</span>
          <span>{now.cpu.reason}</span>
        </div>
      </Card>
    </div>
  </div>
{/if}

<style>
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr)); gap: 14px; padding: 0 24px 24px; }
  .wide { grid-column: 1 / -1; }
  h2 { margin: 0 0 12px; font-size: 15px; }
  dl { display: flex; flex-wrap: wrap; gap: 16px 28px; margin: 0; }
  dt { font-size: 12px; color: var(--dim); }
  dd { margin: 0; font-size: 20px; }
  .unit { font-size: 13px; color: var(--dim); }
  .field { display: flex; flex-direction: column; gap: 6px; margin-bottom: 14px; }
  .row { display: flex; justify-content: space-between; gap: 8px; }
  .check { display: flex; align-items: center; gap: 8px; margin-bottom: 10px; cursor: pointer; }
  .pair { display: flex; flex-wrap: wrap; gap: 12px; margin: 0 0 12px 24px; }
  .pair label { display: flex; flex-direction: column; font-size: 12px; color: var(--dim); gap: 4px; }
  .pair input { width: 100px; max-width: 100%; background: var(--surface-1); border: 1px solid var(--line); border-radius: var(--radius); padding: 4px 8px; }
  .actions { display: flex; flex-wrap: wrap; gap: 10px; margin-top: 16px; }
  .unsupported { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; margin-top: 12px; color: var(--dim); font-size: 13px; }
  .tag { font-size: 11px; padding: 2px 7px; border-radius: var(--radius); background: var(--surface-1); border: 1px solid var(--line); color: var(--warn); }
  .dim { margin: 10px 0 0; font-size: 12px; color: var(--dim); }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
