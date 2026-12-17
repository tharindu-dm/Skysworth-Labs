<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import { gear as ask, headset as askHeadset } from "./daemon";
  import { flattenUsb, formatSpeed } from "./gear";
  import KeyboardArt from "./KeyboardArt.svelte";
  import MouseArt from "./MouseArt.svelte";
  import PeripheralIcons from "./PeripheralIcons.svelte";
  import type { Gear, HeadsetView, State } from "./types";
  import { watch } from "./watch";

  let { tab = "devices", devices = null }: { tab?: string | null; devices?: State | null } = $props();

  let now = $state<Gear | null>(null);
  let hs = $state<HeadsetView | null>(null);
  let error = $state<string | null>(null);
  let page: ReturnType<typeof watch<Gear>>;

  onMount(() => {
    page = watch(() => ask({ cmd: "gear" }), { value: (v) => (now = v), error: (e) => (error = e) }, 5000);
    void askHeadset({ cmd: "headset" }).then((v) => (hs = v)).catch(() => {});
    return () => page.stop();
  });

  const usbRows = $derived(now ? flattenUsb(now.usb) : []);
  const controllers = $derived(now?.inputs.filter((i) => i.kind === "Controller") ?? []);
  const activeTab = $derived(tab === "inventory" ? "inventory" : "devices");
</script>

{#if error}<p class="banner" role="alert">{error}</p>{/if}

{#if activeTab === "devices"}
  <div class="cards">
    <!-- Mouse & Keyboard visual cards moved from Home -->
    {#if devices?.mouse}
      {@const mouse = devices.mouse}
      <div class="span-4">
        <Card href="#/mouse">
          <h2>{mouse.name}</h2>
          <p class="sub">
            {#if mouse.dpi_max > 0}{mouse.current_dpi} DPI · {/if}
            {mouse.has_onboard ? `onboard memory ${mouse.onboard_mode ? "on" : "off"}` : "connected"}
          </p>
          <span class="art"><MouseArt accent /></span>
        </Card>
      </div>
    {:else}
      <div class="span-4">
        <Card href="#/mouse">
          <h2>Mouse</h2>
          <p class="sub">No supported Logitech HID++ mouse detected</p>
          <span class="art dim-art"><MouseArt /></span>
        </Card>
      </div>
    {/if}

    {#if devices?.keyboard}
      <div class="span-8">
        <Card href="#/keyboard">
          <h2>{devices.keyboard.name}</h2>
          <p class="sub">Connected</p>
          <span class="art"><KeyboardArt /></span>
        </Card>
      </div>
    {:else}
      <div class="span-8">
        <Card href="#/keyboard">
          <h2>Keyboard</h2>
          <p class="sub">No supported Logitech HID++ keyboard detected</p>
          <span class="art dim-art"><KeyboardArt /></span>
        </Card>
      </div>
    {/if}

    <!-- Other Peripherals -->
    <div class="span-3">
      <Card href="#/headset">
        <div class="mini-art"><PeripheralIcons kind="headset" active={!!hs?.connected} /></div>
        <h3>{hs?.name ?? "Bluetooth Audio"}</h3>
        <p class="sub">
          {#if hs?.connected}
            Connected{hs.battery_pct !== null ? ` · ${hs.battery_pct}%` : ""}
          {:else if hs?.mac}
            Paired · Disconnected
          {:else}
            No headset paired
          {/if}
        </p>
      </Card>
    </div>

    <div class="span-3">
      <Card href="#/gear/inventory">
        <div class="mini-art"><PeripheralIcons kind="gamepad" active={controllers.length > 0} /></div>
        <h3>Controllers</h3>
        <p class="sub">
          {#if controllers.length > 0}
            {controllers.map((c) => c.name).join(", ")}
          {:else}
            No gamepads connected
          {/if}
        </p>
      </Card>
    </div>

    <div class="span-3">
      <Card href="#/gear/inventory">
        <div class="mini-art"><PeripheralIcons kind="display" active={(now?.displays.length ?? 0) > 0} /></div>
        <h3>Displays ({now?.displays.length ?? 0})</h3>
        <p class="sub">
          {#if !now}
            Scanning displays…
          {:else if now.displays.length > 0}
            {now.displays.map((d) => d.name ?? d.connector).join(", ")}
          {:else}
            No displays detected
          {/if}
        </p>
      </Card>
    </div>

    <div class="span-3">
      <Card href="#/storage">
        <div class="mini-art"><PeripheralIcons kind="drive" active={(now?.drives.length ?? 0) > 0} /></div>
        <h3>Drives ({now?.drives.length ?? 0})</h3>
        <p class="sub">
          {#if !now}
            Scanning storage…
          {:else if now.drives.length > 0}
            {now.drives.filter((d) => d.removable).length} external · {now.drives.length} total
          {:else}
            No drives detected
          {/if}
        </p>
      </Card>
    </div>
  </div>
{:else if !now}
  {#if !error}<p class="empty">Scanning connected gear…</p>{/if}
{:else}
  <div class="grid">
    <div class="wide">
      <Card>
        <h2>USB Tree</h2>
        {#if usbRows.length === 0}
          <p class="dim">No USB devices found.</p>
        {:else}
          <ul class="tree">
            {#each usbRows as { node, depth } (node.port)}
              <li style="padding-left: {depth * 20}px">
                <div class="row">
                  <span class="name">
                    {#if depth > 0}<span class="branch">└</span>{/if}
                    {#if node.page}
                      <a href={node.page}>{node.name}</a>
                    {:else}
                      {node.name}
                    {/if}
                  </span>
                  <span class="meta">
                    {#if node.is_hub}<span class="tag">Hub</span>{/if}
                    {#if node.speed_mbps}<span class="dim">{formatSpeed(node.speed_mbps)}</span>{/if}
                    <span class="dim">{node.vendor_id}:{node.product_id}</span>
                    {#if node.page}<a class="open" href={node.page}>Configure →</a>{/if}
                  </span>
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      </Card>
    </div>

    <Card>
      <h2>Displays</h2>
      {#if now.displays.length === 0}
        <p class="dim">No connected displays found.</p>
      {:else}
        <ul class="list">
          {#each now.displays as d (d.connector)}
            <li>
              <div>
                <b>{d.name ?? d.connector}</b>
                <span class="dim">{d.connector}</span>
              </div>
              <span class="tag">{d.enabled ? "Active" : "Connected"}</span>
            </li>
          {/each}
        </ul>
      {/if}
    </Card>

    <Card>
      <h2>Storage</h2>
      {#if now.drives.length === 0}
        <p class="dim">No storage drives found.</p>
      {:else}
        <ul class="list">
          {#each now.drives as d (d.name)}
            <li>
              <div>
                <b>{d.model}</b>
                <span class="dim">{d.name} · {d.transport}{d.removable ? " · Removable" : ""}</span>
              </div>
              <span>{d.size_gb} GB</span>
            </li>
          {/each}
        </ul>
      {/if}
    </Card>

    <Card>
      <h2>Bluetooth</h2>
      {#if now.bluetooth.length === 0}
        <p class="dim">No paired Bluetooth devices.</p>
      {:else}
        <ul class="list">
          {#each now.bluetooth as bt (bt.mac)}
            <li>
              <div>
                <b>{bt.name}</b>
                <span class="dim">{bt.mac}</span>
              </div>
              <span class:connected={bt.connected} class="tag">{bt.connected ? "Connected" : "Paired"}</span>
            </li>
          {/each}
        </ul>
      {/if}
    </Card>

    <Card>
      <h2>Controllers & Input</h2>
      {#if now.inputs.length === 0}
        <p class="dim">No input devices found.</p>
      {:else}
        <ul class="list">
          {#each now.inputs as inp, i (`${inp.name}-${inp.kind}-${i}`)}
            <li>
              <span>{inp.name}</span>
              <span class="tag">{inp.kind}</span>
            </li>
          {/each}
        </ul>
      {/if}
    </Card>
  </div>
{/if}

<style>
  .cards { display: grid; grid-template-columns: repeat(12, minmax(0, 1fr)); gap: 14px; padding: 0 24px 24px; align-content: start; }
  .span-4 { grid-column: span 4; display: grid; }
  .span-8 { grid-column: span 8; display: grid; }
  .span-3 { grid-column: span 3; display: grid; }
  @media (max-width: 1020px) {
    .span-4, .span-8 { grid-column: 1 / -1; }
    .span-3 { grid-column: span 6; }
  }
  @media (max-width: 640px) {
    .span-3 { grid-column: 1 / -1; }
  }
  .art { display: flex; align-items: center; justify-content: center; height: 220px; padding-top: 12px; }
  .dim-art { opacity: 0.45; }
  .mini-art { height: 76px; margin-bottom: 10px; }
  .cards h2 { margin: 0; font-size: 18px; }
  .cards h3 { margin: 0; font-size: 15px; }
  .sub { margin: 4px 0 0; color: var(--dim); font-size: 12px; overflow-wrap: anywhere; }

  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr)); gap: 14px; padding: 0 24px 24px; }
  .wide { grid-column: 1 / -1; }
  h2 { margin: 0 0 12px; font-size: 15px; }
  .tree, .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .row, .list li { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 6px 12px; }
  .list li > div { display: flex; flex-direction: column; min-width: 0; }
  .branch { color: var(--dim); margin-right: 6px; }
  .name { min-width: 0; overflow-wrap: anywhere; }
  .name a { color: var(--accent); text-decoration: none; font-weight: 600; }
  .name a:hover { text-decoration: underline; }
  .meta { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 10px; font-size: 12px; }
  .open { color: var(--accent); text-decoration: none; font-weight: 600; }
  .open:hover { text-decoration: underline; }
  .tag { font-size: 11px; padding: 2px 7px; border-radius: var(--radius); background: var(--surface-1); border: 1px solid var(--line); color: var(--dim); }
  .tag.connected { border-color: var(--accent); color: var(--accent); }
  .dim { font-size: 12px; color: var(--dim); }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
