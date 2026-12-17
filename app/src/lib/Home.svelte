<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import RingGauge from "../ui/RingGauge.svelte";
  import { performance as askPerf, vitals as askVitals } from "./daemon";
  import SystemArt from "./SystemArt.svelte";
  import { formatTemp } from "./temp";
  import { getTempUnit, setTempUnit } from "./temp.svelte";
  import type { Performance, State, Vitals } from "./types";
  import { cpuDetail, formatGb, gpuDetail, memoryPct } from "./vitals";
  import { watch } from "./watch";

  let { devices }: { devices: State | null } = $props();

  let vitals = $state<Vitals | null>(null);
  let perf = $state<Performance | null>(null);
  let error = $state<string | null>(null);
  let page: ReturnType<typeof watch<{ v: Vitals | null; p: Performance | null }>>;

  const tempUnit = $derived(getTempUnit());
  const isDesktop = $derived(devices?.chassis === "desktop");
  const hostTitle = $derived(devices?.laptop_name || (isDesktop ? "Desktop PC" : "Laptop"));
  const chassisBadge = $derived(isDesktop ? "Desktop PC" : "Laptop");

  const activeSetting = $derived.by(() => {
    const mode = perf?.mode;
    if (mode === "performance") return { label: "Performance", cls: "perf" };
    if (mode === "balanced") return { label: "Balanced", cls: "bal" };
    if (mode === "powersave") return { label: "Powersave", cls: "save" };
    if (mode === "cool") return { label: "Cool (25 W)", cls: "save" };
    const raw = perf?.power_profile;
    if (raw === "performance") return { label: "Performance", cls: "perf" };
    if (raw === "balanced") return { label: "Balanced", cls: "bal" };
    if (raw === "power-saver") return { label: "Powersave", cls: "save" };
    return { label: "Unavailable", cls: "dim" };
  });

  const storageSummary = $derived.by(() => {
    const drives = vitals?.drives ?? [];
    const totalGb = drives.reduce((acc, d) => acc + d.size_gb, 0);
    const warnings = drives.filter((d) => d.health && d.health !== "Healthy").length;
    return { drives, totalGb, warnings };
  });

  onMount(() => {
    page = watch(
      async () => {
        const [vRes, pRes] = await Promise.allSettled([askVitals({ cmd: "vitals" }), askPerf({ cmd: "performance" })]);
        if (vRes.status === "rejected" && pRes.status === "rejected") {
          throw vRes.reason;
        }
        return {
          v: vRes.status === "fulfilled" ? vRes.value : null,
          p: pRes.status === "fulfilled" ? pRes.value : null,
        };
      },
      {
        value: ({ v, p }) => {
          if (v) vitals = v;
          if (p) perf = p;
        },
        error: (e) => (error = e),
      },
      2000,
    );
    return () => page.stop();
  });
</script>

{#if error}<p class="banner" role="alert">{error}</p>{/if}

<div class="dashboard">
  <!-- System Hero Card: PC/Laptop icon, active mode, and °C/°F toggle -->
  <div class="span-12">
    <Card>
      <div class="hero">
        <div class="hero-left">
          <div class="art"><SystemArt chassis={devices?.chassis ?? "laptop"} /></div>
          <div class="identity">
            <div class="badges">
              <span class="chip">{chassisBadge}</span>
              <a class="mode-pill {activeSetting.cls}" href="#/laptop/performance" title="Change power mode">
                Mode: <b>{activeSetting.label}</b>
              </a>
            </div>
            <h2>{hostTitle}</h2>
            <p class="sub">
              {#if vitals}
                {vitals.cpu.cores} threads
                {#if vitals.cpu.freq_mhz !== null}· {(vitals.cpu.freq_mhz / 1000).toFixed(2)} GHz{/if}
                {#if perf?.limit_w !== null && perf?.limit_w !== undefined}· {perf.limit_w} W cap{/if}
                {#if perf?.fans_rpm.length}· Fans {perf.fans_rpm.join(" / ")} RPM{/if}
              {:else}
                Reading system telemetry…
              {/if}
            </p>
          </div>
        </div>
        <div class="hero-actions">
          <div class="unit-toggle" role="group" aria-label="Temperature unit">
            <button type="button" class:active={tempUnit === "C"} onclick={() => setTempUnit("C")}>°C</button>
            <button type="button" class:active={tempUnit === "F"} onclick={() => setTempUnit("F")}>°F</button>
          </div>
          <a class="link-btn" href="#/laptop/performance">Tune →</a>
        </div>
      </div>
    </Card>
  </div>

  <!-- GPU, CPU, RAM circular gauges -->
  <div class="span-8">
    <Card>
      <div class="card-head">
        <h3>System Load & Thermals</h3>
        <a class="more" href="#/laptop/vitals">Vitals →</a>
      </div>
      {#if !vitals}
        <p class="dim">Reading CPU, GPU, and memory…</p>
      {:else}
        <div class="gauges">
          <RingGauge
            value={vitals.cpu.usage_pct}
            label="CPU"
            detail={`${formatTemp(vitals.cpu.temp_c, tempUnit)} · ${cpuDetail(vitals)}`}
          />
          {#if vitals.gpu}
            <RingGauge
              value={vitals.gpu.usage_pct}
              label={vitals.gpu.name}
              detail={`${formatTemp(vitals.gpu.temp_c, tempUnit)} · ${gpuDetail(vitals)}`}
            />
          {:else}
            <RingGauge value={null} label="GPU" detail="No discrete GPU telemetry" />
          {/if}
          <RingGauge
            value={memoryPct(vitals.memory)}
            label="RAM"
            detail={`${formatGb(vitals.memory.used_mb)} / ${formatGb(vitals.memory.total_mb)}`}
          />
        </div>
      {/if}
    </Card>
  </div>

  <!-- Abstract Storage Summary -->
  <div class="span-4">
    <Card href="#/storage">
      <div class="card-head">
        <h3>Storage</h3>
        <span class="more">Manage →</span>
      </div>
      {#if !vitals}
        <p class="dim">Scanning drives…</p>
      {:else if storageSummary.drives.length === 0}
        <p class="dim">No block drives detected.</p>
      {:else}
        <div class="storage-stat">
          <strong>{storageSummary.drives.length} {storageSummary.drives.length === 1 ? "Drive" : "Drives"}</strong>
          <span>
            {storageSummary.totalGb >= 1000
              ? `${(storageSummary.totalGb / 1000).toFixed(1)} TB`
              : `${storageSummary.totalGb} GB`} total ·
            <span class:warn={storageSummary.warnings > 0}>
              {storageSummary.warnings > 0 ? `${storageSummary.warnings} warning` : "Healthy"}
            </span>
          </span>
        </div>
        <ul class="drive-mini">
          {#each storageSummary.drives.slice(0, 4) as d (d.name)}
            <li>
              <span class="d-name">{d.name.toUpperCase()} <small>{d.kind}</small></span>
              <span class="d-meta">
                {d.size_gb} GB · {formatTemp(d.temp_c, tempUnit)}
              </span>
            </li>
          {/each}
        </ul>
      {/if}
    </Card>
  </div>

  <!-- Top Processes -->
  <div class="span-12">
    <Card>
      <div class="card-head">
        <h3>Top Processes</h3>
        <a class="more" href="#/laptop/vitals">Full Vitals →</a>
      </div>
      {#if !vitals}
        <p class="dim">Loading process snapshot…</p>
      {:else if vitals.processes.length === 0}
        <p class="dim">No process data available.</p>
      {:else}
        <div class="table-wrap">
          <table>
            <thead>
              <tr><th>Process</th><th class="num">PID</th><th class="num">CPU</th><th class="num">Memory</th></tr>
            </thead>
            <tbody>
              {#each vitals.processes as proc (proc.pid)}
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

<style>
  .dashboard { display: grid; grid-template-columns: repeat(12, minmax(0, 1fr)); gap: 14px; padding: 0 24px 24px; align-content: start; }
  .span-12 { grid-column: 1 / -1; display: grid; }
  .span-8 { grid-column: span 8; display: grid; }
  .span-4 { grid-column: span 4; display: grid; }
  @media (max-width: 980px) {
    .span-8, .span-4 { grid-column: 1 / -1; }
  }
  .hero { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 14px 18px; }
  .hero-left { display: flex; flex-wrap: wrap; align-items: center; gap: 14px 20px; min-width: 0; }
  .art { width: 148px; height: 92px; flex: none; }
  .identity { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .badges { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  .chip, .mode-pill { font-size: 11px; padding: 2px 8px; border-radius: var(--radius); border: 1px solid var(--line); background: var(--surface-1); color: var(--dim); text-decoration: none; }
  .mode-pill.perf { border-color: var(--accent); color: var(--text); }
  .mode-pill.bal { border-color: #4a6b8a; color: var(--text); }
  .mode-pill.save { border-color: #3f7a58; color: var(--text); }
  h2 { margin: 2px 0 0; font-size: 20px; }
  h3 { margin: 0; font-size: 15px; }
  .sub, .dim { margin: 0; color: var(--dim); font-size: 12px; }
  .hero-actions { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; }
  .unit-toggle { display: inline-flex; border: 1px solid var(--line); border-radius: var(--radius); overflow: hidden; }
  .unit-toggle button { border: none; border-radius: 0; padding: 6px 10px; font-size: 12px; font-weight: 600; background: var(--surface-1); color: var(--dim); box-shadow: none; }
  .unit-toggle button.active { background: var(--accent); color: #1a0800; }
  .link-btn, .more { color: var(--accent); text-decoration: none; font-size: 12px; font-weight: 600; }
  .link-btn { padding: 6px 12px; border: 1px solid var(--line); border-radius: var(--radius); background: var(--surface-1); }
  .link-btn:hover, .more:hover { border-color: var(--accent); text-decoration: underline; }
  .card-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 14px; }
  .gauges { display: flex; flex-wrap: wrap; justify-content: space-around; gap: 18px; padding: 4px 0; }
  .storage-stat { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; margin-bottom: 10px; font-size: 13px; color: var(--dim); }
  .storage-stat strong { font-size: 18px; color: var(--text); font-family: var(--font-display); }
  .drive-mini { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .drive-mini li { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 6px; font-size: 12px; padding-top: 7px; border-top: 1px solid rgba(255, 255, 255, 0.05); }
  .d-name { font-weight: 600; }
  .d-name small { color: var(--dim); font-weight: 400; margin-left: 4px; }
  .d-meta { color: var(--dim); }
  .warn { color: var(--warn); }
  .table-wrap { overflow-x: auto; }
  table { width: 100%; border-collapse: collapse; }
  th { text-align: left; font-size: 12px; color: var(--dim); font-weight: 600; padding: 0 8px 8px 0; border-bottom: 1px solid var(--line); }
  td { padding: 7px 8px 7px 0; border-bottom: 1px solid rgba(255, 255, 255, 0.04); font-size: 13px; }
  .num { text-align: right; }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
</style>
