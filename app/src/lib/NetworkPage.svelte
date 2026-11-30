<script lang="ts">
  import { onMount } from "svelte";
  import Card from "../ui/Card.svelte";
  import Segmented from "../ui/Segmented.svelte";
  import { network as ask } from "./daemon";
  import { bytes, rows } from "./network";
  import type { Link, NetworkCommand, NetworkView } from "./types";
  import { watch } from "./watch";

  let view = $state<NetworkView | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let page: ReturnType<typeof watch<NetworkView>>;

  async function change(command: NetworkCommand) {
    busy = true;
    await page.change(() => ask(command));
    busy = false;
  }

  onMount(() => {
    page = watch(() => ask({ cmd: "network" }), { value: (v) => (view = v), error: (e) => (error = e) }, 2000);
    return () => page.stop();
  });

  const apps = $derived(view ? rows(view) : []);
  /** While on, a change needs the root service; while off, choices are only saved. */
  const locked = $derived(busy || (view !== null && view.config.enabled && view.root !== null));
  const linked = (name: string | null | undefined) => name ?? "Not connected";
</script>

{#if error}<p class="banner" role="alert">{error}</p>{/if}
{#if !view}
  {#if !error}<p class="empty">Reading the network…</p>{/if}
{:else}
  {#each [view.root, view.state?.paused, view.state?.error] as note}
    {#if note}<p class="banner">{note}</p>{/if}
  {/each}
  <div class="stack">
    <Card>
      <div class="top">
        <div>
          <h2>Network Center</h2>
          <Segmented label="Network Center" busy={busy} value={view.config.enabled ? "on" : "off"}
            options={[
              { id: "off", label: "Off", disabled: false },
              { id: "on", label: "On", disabled: view.root !== null },
            ]}
            onpick={(id) => change({ cmd: "set_center", enabled: id === "on" })} />
        </div>
        <dl>
          <div><dt>Ethernet</dt><dd>{linked(view.state?.ethernet)}</dd></div>
          <div><dt>Wi-Fi</dt><dd>{linked(view.state?.wifi)}</dd></div>
        </dl>
        <label>Other apps
          <select value={view.config.other} disabled={locked}
            onchange={(e) => change({ cmd: "set_other_apps", link: e.currentTarget.value as Link })}>
            <option value="auto">Automatic</option>
            <option value="ethernet">Ethernet</option>
            <option value="wifi">Wi-Fi</option>
          </select>
        </label>
      </div>
      <p class="dim">
        Choices apply while Network Center is on. A new link choice affects new connections. If the chosen link is
        not connected, the app uses the system's. Priority levels are not built yet.
      </p>
    </Card>
    <Card>
      <div class="table-wrap">
        <table>
          <thead>
            <tr><th>App</th><th>Connection</th><th>Block</th><th class="number">Sent</th><th class="number">Received</th></tr>
          </thead>
          <tbody>
            {#each apps as app (app.id)}
              <tr class:idle={!app.running}>
                <td title={app.id}>{app.name}{#if !app.running}<span> not running</span>{/if}</td>
                <td>
                  <select aria-label="Connection for {app.name}" value={app.rule.link} disabled={locked}
                    onchange={(e) => change({ cmd: "set_app_rule", id: app.id,
                      rule: { ...app.rule, link: e.currentTarget.value as Link } })}>
                    <option value="auto">Default</option>
                    <option value="ethernet">Ethernet</option>
                    <option value="wifi">Wi-Fi</option>
                  </select>
                </td>
                <td>
                  <input type="checkbox" aria-label="Block {app.name}" checked={app.rule.blocked} disabled={locked}
                    onchange={(e) => change({ cmd: "set_app_rule", id: app.id,
                      rule: { ...app.rule, blocked: e.currentTarget.checked } })} />
                </td>
                <td class="number">{view.state?.enabled ? bytes(app.up) : "–"}</td>
                <td class="number">{view.state?.enabled ? bytes(app.down) : "–"}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
      {#if !apps.length}<p class="dim">No apps to show.</p>{/if}
      <p class="dim">
        Data counts start when Network Center is turned on; received data counts connections opened after that.
        Apps started from a terminal count as the terminal.
      </p>
    </Card>
  </div>
{/if}

<style>
  .stack { display: flex; flex-direction: column; gap: 14px; padding: 0 24px 24px; }
  .top { display: flex; flex-wrap: wrap; gap: 18px 28px; align-items: flex-end; }
  h2 { margin: 0 0 12px; font-size: 15px; }
  dl { display: flex; flex-wrap: wrap; gap: 16px 32px; margin: 0; }
  dt, label, th { font-size: 12px; color: var(--dim); }
  dd { margin: 0; font-size: 18px; }
  label { display: flex; flex-direction: column; gap: 4px; margin-left: auto; }
  select { padding: 5px 8px; font: inherit; color: var(--text); background: var(--raised); border: 1px solid var(--line); border-radius: var(--radius); }
  .table-wrap { overflow-x: auto; }
  table { width: 100%; border-collapse: collapse; }
  th, td { padding: 8px 10px 8px 0; text-align: left; border-bottom: 1px solid var(--line); }
  th { font-weight: 400; }
  .number { text-align: right; }
  .idle td:first-child { color: var(--dim); }
  td span { margin-left: 8px; font-size: 11px; color: var(--dim); }
  input { accent-color: var(--accent); }
  .dim { margin: 12px 0 0; color: var(--dim); }
  .banner { margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
