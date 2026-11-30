<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import { settings as ask } from "./daemon";
  import { formatWh } from "./settings";
  import type { SettingsView } from "./types";

  let now = $state<SettingsView | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);

  async function load() {
    try {
      now = await ask({ cmd: "settings" });
      error = null;
    } catch (e) {
      error = String(e);
    }
  }

  async function toggleNotifications() {
    if (!now || busy) return;
    busy = true;
    try {
      now = await ask({ cmd: "set_notifications", enabled: !now.notifications });
      error = null;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    void load();
  });
</script>

{#if error}<p class="banner" role="alert">{error}</p>{/if}
{#if !now}
  {#if !error}<p class="empty">Reading system settings…</p>{/if}
{:else}
  <div class="grid">
    <Card>
      <h2>Battery Health</h2>
      {#if now.battery}
        <dl>
          <div><dt>Charge</dt><dd>{now.battery.capacity_pct}% <span class="unit">{now.battery.status}</span></dd></div>
          <div><dt>Health</dt><dd>{now.battery.health_pct === null ? "—" : `${now.battery.health_pct.toFixed(1)}%`}</dd></div>
          <div><dt>Cycles</dt><dd>{now.battery.cycle_count ?? "—"}</dd></div>
          <div><dt>Full / Design</dt><dd>{formatWh(now.battery.energy_full_wh)} <span class="unit">/ {formatWh(now.battery.energy_design_wh)}</span></dd></div>
        </dl>
      {:else}
        <p class="dim">No battery detected.</p>
      {/if}
    </Card>

    <Card>
      <h2>System & Preferences</h2>
      <ul class="list">
        <li>
          <div>
            <b>CPU Scheduler (sched-ext)</b>
            <span class="dim">{now.scheduler ?? "Default kernel EEVDF (scx inactive)"}</span>
          </div>
        </li>
        <li>
          <div>
            <b>Root Service</b>
            <span class="dim">{now.root_version ?? now.root_error ?? "Unavailable"}</span>
          </div>
        </li>
        <li>
          <label class="toggle">
            <div>
              <b>Desktop Notifications</b>
              <span class="dim">Notify on thermal or profile changes</span>
            </div>
            <input type="checkbox" checked={now.notifications} disabled={busy} onchange={toggleNotifications} />
          </label>
        </li>
      </ul>
    </Card>

    <div class="wide">
      <Card>
        <h2>Firmware Updates (fwupdmgr)</h2>
        {#if now.firmware_error}
          <p class="dim">{now.firmware_error}</p>
        {:else if now.firmware_updates.length === 0}
          <p class="dim">All firmware is up to date.</p>
        {:else}
          <ul class="list">
            {#each now.firmware_updates as fw (fw.device + fw.latest_version)}
              <li>
                <div>
                  <b>{fw.device}</b>
                  <span class="dim">{fw.name}</span>
                </div>
                <span class="tag">{fw.current_version} → {fw.latest_version}</span>
              </li>
            {/each}
          </ul>
        {/if}
      </Card>
    </div>
  </div>
{/if}

<style>
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr)); gap: 14px; padding: 0 24px 24px; }
  .wide { grid-column: 1 / -1; }
  h2 { margin: 0 0 12px; font-size: 15px; }
  dl { display: flex; flex-wrap: wrap; gap: 16px 24px; margin: 0; }
  dt { font-size: 12px; color: var(--dim); }
  dd { margin: 0; font-size: 20px; }
  .unit { font-size: 13px; color: var(--dim); }
  .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 12px; }
  .list li, .toggle { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px 12px; width: 100%; }
  .list li > div, .toggle > div { display: flex; flex-direction: column; min-width: 0; }
  .toggle { cursor: pointer; }
  .tag { font-size: 12px; padding: 3px 8px; border-radius: var(--radius); background: var(--surface-1); border: 1px solid var(--line); }
  .dim { font-size: 12px; color: var(--dim); }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
