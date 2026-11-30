<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import { headset as ask } from "./daemon";
  import type { AmbientMode, HeadsetView } from "./types";

  let now = $state<HeadsetView | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);

  const MODES: { id: AmbientMode; label: string }[] = [
    { id: "noise_cancelling", label: "Noise Cancelling" },
    { id: "transparency", label: "Transparency" },
    { id: "normal", label: "Normal" },
  ];

  async function refresh() {
    busy = true;
    try {
      now = await ask({ cmd: "headset" });
      error = null;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function runHeadset(cmd: Parameters<typeof ask>[0]) {
    if (busy) return;
    busy = true;
    try {
      now = await ask(cmd);
      error = null;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    void refresh();
  });
</script>

{#if error}<p class="banner" role="alert">{error}</p>{/if}
{#if !now}
  {#if !error}<p class="empty">Reading Bluetooth headset…</p>{/if}
{:else if !now.mac}
  <p class="empty">No Bluetooth headset is paired with this system.</p>
{:else}
  <div class="grid">
    {#if now.busy_reason}
      <div class="wide">
        <p class="banner" role="status">{now.busy_reason}</p>
      </div>
    {/if}

    <Card>
      <h2>{now.name ?? "Bluetooth Headset"}</h2>
      <dl>
        <dt>Status</dt>
        <dd>{now.connected ? "Connected" : "Disconnected"}</dd>
        <dt>Address</dt>
        <dd>{now.mac}</dd>
        {#if now.battery_pct !== null}
          <dt>Battery</dt>
          <dd>{now.battery_pct}%</dd>
        {/if}
        {#if now.codec}
          <dt>Codec</dt>
          <dd>{now.codec}</dd>
        {/if}
        {#if now.profile}
          <dt>Profile</dt>
          <dd>{now.profile}</dd>
        {/if}
        {#if now.state}
          <dt>Firmware</dt>
          <dd>{now.state.firmware}</dd>
          <dt>Serial</dt>
          <dd>{now.state.serial}</dd>
        {/if}
      </dl>
    </Card>

    {#if now.connected && now.volume_pct !== null}
      <Card>
        <h2>Audio Output</h2>
        <div class="vol-row">
          <input
            type="range"
            min="0"
            max="100"
            value={now.volume_pct}
            disabled={busy}
            aria-label="Headset volume"
            onchange={(e) => runHeadset({ cmd: "set_headset_volume", pct: Number(e.currentTarget.value) })}
          />
          <span>{now.volume_pct}%</span>
          <button disabled={busy} onclick={() => runHeadset({ cmd: "set_headset_mute", muted: !now?.muted })}>
            {now.muted ? "Unmute" : "Mute"}
          </button>
        </div>
      </Card>
    {/if}

    {#if now.state}
      {@const st = now.state}
      <Card>
        <h2>Ambient Sound</h2>
        <div class="modes">
          {#each MODES as m (m.id)}
            <button
              class:active={st.ambient.mode === m.id}
              disabled={busy}
              onclick={() => runHeadset({ cmd: "set_headset_ambient", mode: m.id })}
            >
              {m.label}
            </button>
          {/each}
        </div>
        <p class="dim">Wind noise reduction: {st.ambient.wind_noise ? "On" : "Off"}</p>
      </Card>

      <Card>
        <h2>Safe Volume & Controls</h2>
        <dl>
          <dt>Safe Volume Ceiling</dt>
          <dd>{st.safe_volume_db} dB</dd>
          <dt>EQ Preset</dt>
          <dd>#{st.eq_preset}</dd>
          <dt>Controls Raw</dt>
          <dd>{st.controls_raw.map((b) => b.toString(16).padStart(2, "0")).join(" ")}</dd>
        </dl>
      </Card>

      <Card>
        <h2>Paired Devices ({now.paired_devices.length})</h2>
        {#if now.paired_devices.length === 0}
          <p class="dim">No paired device list returned.</p>
        {:else}
          <ul class="list">
            {#each now.paired_devices as d (d.mac)}
              <li>
                <div>
                  <b>{d.name || d.mac}</b>
                  <span class="dim">{d.mac}</span>
                </div>
                <span class="tag">{d.connected ? "Connected" : "Paired"}</span>
              </li>
            {/each}
          </ul>
        {/if}
      </Card>
    {/if}
  </div>
{/if}

<style>
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr)); gap: 16px; padding: 0 24px 24px; }
  .wide { grid-column: 1 / -1; }
  h2 { margin: 0 0 12px; font-size: 16px; }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 6px 16px; margin: 0; font-size: 13px; }
  dt { color: var(--dim); }
  dd { margin: 0; font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
  .modes { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 12px; }
  .vol-row { display: flex; flex-wrap: wrap; align-items: center; gap: 10px 12px; }
  .vol-row input[type="range"] { flex: 1 1 140px; min-width: 0; }
  button.active { border-color: var(--accent); color: var(--accent); }
  .list { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  .list li { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px 12px; font-size: 13px; }
  .list li div { display: flex; flex-direction: column; min-width: 0; }
  .dim { color: var(--dim); font-size: 12px; }
  .tag { font-size: 11px; padding: 2px 8px; border: 1px solid var(--edge); border-radius: 999px; }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
