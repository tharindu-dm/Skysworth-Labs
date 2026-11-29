<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import { gear as ask } from "./daemon";
  import { flattenUsb, formatSpeed } from "./gear";
  import type { Gear } from "./types";
  import { watch } from "./watch";

  let now = $state<Gear | null>(null);
  let error = $state<string | null>(null);
  let page: ReturnType<typeof watch<Gear>>;

  onMount(() => {
    page = watch(() => ask({ cmd: "gear" }), { value: (v) => (now = v), error: (e) => (error = e) }, 5000);
    return () => page.stop();
  });

  const usbRows = $derived(now ? flattenUsb(now.usb) : []);
</script>

{#if error}<p class="banner" role="alert">{error}</p>{/if}
{#if !now}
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
          {#each now.inputs as inp (inp.name + inp.kind)}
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
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(300px, 1fr)); gap: 14px; padding: 0 24px 24px; }
  .wide { grid-column: 1 / -1; }
  h2 { margin: 0 0 12px; font-size: 15px; }
  .tree, .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .row, .list li { display: flex; justify-content: space-between; align-items: center; gap: 12px; }
  .list li > div { display: flex; flex-direction: column; }
  .branch { color: var(--dim); margin-right: 6px; }
  .name a { color: var(--accent); text-decoration: none; font-weight: 600; }
  .name a:hover { text-decoration: underline; }
  .meta { display: flex; align-items: center; gap: 10px; font-size: 12px; }
  .open { color: var(--accent); text-decoration: none; font-weight: 600; }
  .open:hover { text-decoration: underline; }
  .tag { font-size: 11px; padding: 2px 7px; border-radius: var(--radius); background: var(--surface-1); border: 1px solid var(--line); color: var(--dim); }
  .tag.connected { border-color: var(--accent); color: var(--accent); }
  .dim { font-size: 12px; color: var(--dim); }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
