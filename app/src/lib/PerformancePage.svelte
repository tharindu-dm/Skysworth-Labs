<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import RingGauge from "../ui/RingGauge.svelte";
  import Segmented from "../ui/Segmented.svelte";
  import { performance as ask, vitals as askVitals } from "./daemon";
  import { fanOptions, modeOptions, readings } from "./performance";
  import { getTempUnit } from "./temp.svelte";
  import type { ChassisKind, LaptopCommand, Performance, Vitals } from "./types";
  import { cpuDetail, formatGb, gpuDetail, memoryPct } from "./vitals";
  import { watch } from "./watch";

  let { chassis }: { chassis?: ChassisKind } = $props();

  let now = $state<Performance | null>(null);
  let vitals = $state<Vitals | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let page: ReturnType<typeof watch<Performance>>;
  let vitalsPage: ReturnType<typeof watch<Vitals>>;
  const unit = $derived(getTempUnit());

  async function change(command: LaptopCommand) {
    busy = true;
    await page.change(() => ask(command));
    busy = false;
  }

  onMount(() => {
    page = watch(() => ask({ cmd: "performance" }), { value: (v) => (now = v), error: (e) => (error = e) }, 2000);
    vitalsPage = watch(() => askVitals({ cmd: "vitals" }), { value: (v) => (vitals = v), error: () => {} }, 2000);
    return () => {
      page.stop();
      vitalsPage.stop();
    };
  });

  const modes = $derived(modeOptions(now?.root ?? null, now?.cool_blocked ?? null));
  const fans = $derived(fanOptions(now?.root ?? null, now?.fan_control ?? false, chassis, now?.fan_max ?? true));
</script>

{#if error}<p class="banner" role="alert">{error}</p>{/if}
{#if !now}
  {#if !error}<p class="empty">Reading system telemetry…</p>{/if}
{:else}
  {#if now.root}<p class="banner">{now.root}</p>{/if}
  <div class="grid">
    {#if vitals}
      <div class="wide">
        <Card>
          <div class="gauges">
            <RingGauge value={vitals.cpu.usage_pct} label="CPU" detail={cpuDetail(vitals)} />
            {#if vitals.gpu}
              <RingGauge value={vitals.gpu.usage_pct} label={vitals.gpu.name} detail={gpuDetail(vitals)} />
            {/if}
            <RingGauge
              value={memoryPct(vitals.memory)}
              label="Memory"
              detail={`${formatGb(vitals.memory.used_mb)} / ${formatGb(vitals.memory.total_mb)}`}
            />
          </div>
        </Card>
      </div>
    {/if}
    <div class="wide">
      <Card>
        <dl>
          {#each readings(now, unit) as reading (reading.label)}
            <div><dt>{reading.label}</dt><dd>{reading.value}</dd></div>
          {/each}
        </dl>
      </Card>
    </div>
    <Card>
      <h2>Mode</h2>
      <Segmented label="Mode" options={modes} value={now.mode} {busy}
        onpick={(mode) => change({ cmd: "set_mode", mode })} />
      <ul>{#each modes as mode (mode.id)}<li><b>{mode.label}.</b> {mode.about}</li>{/each}</ul>
    </Card>
    <Card>
      <h2>Fans</h2>
      <Segmented label="Fans" options={fans} value={now.fan} {busy}
        onpick={(mode) => change({ cmd: "set_fan", mode })} />
      <ul>{#each fans as fan (fan.id)}<li><b>{fan.label}.</b> {fan.about}</li>{/each}</ul>
      {#if !now.fan_control}
        <p class="dim">Firmware fan control is not supported on this hardware.</p>
      {:else}
        <p class="dim">Choosing a speed yourself is not built yet.</p>
      {/if}
    </Card>
  </div>
{/if}

<style>
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 320px), 1fr)); gap: 14px; padding: 0 24px 24px; }
  .wide { grid-column: 1 / -1; }
  .gauges { display: flex; flex-wrap: wrap; justify-content: space-around; gap: 20px; padding: 6px 0; }
  h2 { margin: 0 0 12px; font-size: 15px; }
  dl { display: flex; flex-wrap: wrap; gap: 16px 32px; margin: 0; }
  dt { font-size: 12px; color: var(--dim); }
  dd { margin: 0; font-size: 22px; }
  ul { margin: 14px 0 0; padding: 0; list-style: none; color: var(--dim); }
  li { margin-bottom: 6px; }
  b { color: var(--text); font-weight: 600; }
  .dim { margin: 4px 0 0; color: var(--dim); }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
