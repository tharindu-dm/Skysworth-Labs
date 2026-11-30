<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import { vitals as ask } from "./daemon";
  import { formatTemp } from "./temp";
  import { getTempUnit } from "./temp.svelte";
  import type { Vitals } from "./types";
  import { watch } from "./watch";

  let now = $state<Vitals | null>(null);
  let error = $state<string | null>(null);
  let page: ReturnType<typeof watch<Vitals>>;
  const unit = $derived(getTempUnit());

  onMount(() => {
    page = watch(() => ask({ cmd: "vitals" }), { value: (v) => (now = v), error: (e) => (error = e) }, 2000);
    return () => page.stop();
  });
</script>

{#if error}<p class="banner" role="alert">{error}</p>{/if}
{#if !now}
  {#if !error}<p class="empty">Reading system vitals…</p>{/if}
{:else}
  <div class="grid">
    <Card>
      <h2>Temperatures</h2>
      <dl>
        <div>
          <dt>Processor</dt>
          <dd>{formatTemp(now.cpu.temp_c, unit)}</dd>
        </div>
        {#if now.gpu}
          <div>
            <dt>Graphics</dt>
            <dd>{formatTemp(now.gpu.temp_c, unit)}</dd>
          </div>
        {/if}
        {#each now.drives as d (d.name)}
          <div>
            <dt>{d.name.toUpperCase()}</dt>
            <dd>{formatTemp(d.temp_c, unit)}</dd>
          </div>
        {/each}
      </dl>
    </Card>

    <Card>
      <h2>Storage Health</h2>
      {#if now.drives.length === 0}
        <p class="dim">No drives detected.</p>
      {:else}
        <ul class="drives">
          {#each now.drives as drive (drive.name)}
            <li class="drive-item">
              <div class="drive-head">
                <div>
                  <b>{drive.model}</b>
                  <span class="sub">{drive.kind} · {drive.name} · {drive.size_gb} GB</span>
                </div>
                <div class="right">
                  <span class:warn={drive.health && drive.health !== "Healthy"}>{drive.health ?? "Unknown"}</span>
                  {#if drive.wear_pct !== null}
                    <span class="sub">{drive.wear_pct}% used</span>
                  {/if}
                </div>
              </div>
              <div class="drive-stats">
                {#if drive.power_cycles !== null}
                  <span>{drive.power_cycles.toLocaleString()} cycles</span>
                {/if}
                {#if drive.power_on_hours !== null}
                  <span>{drive.power_on_hours.toLocaleString()} hrs</span>
                {/if}
                {#if drive.data_written_gb !== null}
                  <span>
                    {drive.data_written_gb >= 1000
                      ? `${(drive.data_written_gb / 1000).toFixed(1)} TB written`
                      : `${drive.data_written_gb} GB written`}
                  </span>
                {/if}
                {#if drive.unsafe_shutdowns !== null && drive.unsafe_shutdowns > 0}
                  <span class="warn">{drive.unsafe_shutdowns} unsafe shutdowns</span>
                {/if}
                {#if drive.media_errors !== null && drive.media_errors > 0}
                  <span class="warn">{drive.media_errors} media errors</span>
                {/if}
                <span>
                  {#if drive.kind === "SSD"}
                    {drive.trim_supported ? "TRIM supported (no defrag needed)" : "TRIM unavailable"}
                  {:else}
                    Defrag supported (HDD)
                  {/if}
                </span>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </Card>

    <div class="wide">
      <Card>
        <h2>Top Processes</h2>
        {#if now.processes.length === 0}
          <p class="dim">No process data available.</p>
        {:else}
          <div class="table-wrap">
            <table>
              <thead>
                <tr><th>Process</th><th class="num">PID</th><th class="num">CPU</th><th class="num">Memory</th></tr>
              </thead>
              <tbody>
                {#each now.processes as proc (proc.pid)}
                  <tr>
                    <td>{proc.name}</td>
                    <td class="num dim">{proc.pid}</td>
                    <td class="num">{proc.cpu_pct.toFixed(1)}%</td>
                    <td class="num">{proc.mem_mb} MB</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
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
  dd { margin: 0; font-size: 22px; }
  .drives { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 14px; }
  .drive-item { display: flex; flex-direction: column; gap: 6px; }
  .drive-head { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px 12px; }
  .drive-head > div { display: flex; flex-direction: column; min-width: 0; }
  .drive-stats { display: flex; flex-wrap: wrap; gap: 6px 14px; font-size: 12px; color: var(--dim); }
  .right { text-align: right; }
  .sub, .dim { font-size: 12px; color: var(--dim); }
  .warn { color: var(--warn); }
  .table-wrap { overflow-x: auto; }
  table { width: 100%; border-collapse: collapse; }
  th { text-align: left; font-size: 12px; color: var(--dim); font-weight: 600; padding: 0 8px 8px 0; border-bottom: 1px solid var(--line); }
  td { padding: 7px 8px 7px 0; border-bottom: 1px solid rgba(255, 255, 255, 0.04); }
  .num { text-align: right; }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
