<script lang="ts">
  import { describeButton } from "./buttons";
  import DpiTrack from "./DpiTrack.svelte";
  import Icon from "./Icon.svelte";
  import { css } from "./color";
  import { preview } from "./daemon";
  import { changeEffect, colorOf } from "./effect";
  import MouseArt from "./MouseArt.svelte";
  import MouseLighting from "./MouseLighting.svelte";
  import { problem, same } from "./profile";
  import SensitivityPanel from "./SensitivityPanel.svelte";
  import type { Effect, Mouse, Profile, ProfileSettings } from "./types";

  type Tab = "sensitivity" | "assignments" | "lighting";
  const TITLES: Record<Tab, string> = {
    sensitivity: "Sensitivity (DPI)",
    assignments: "Assignments",
    lighting: "Lighting",
  };

  let { mouse, profile, draft, busy, tab = $bindable(), onchange, onsave, onrevert, onactivate,
    lightDraft, onlightchange, onlightsave, onlightrevert }: {
    mouse: Mouse;
    profile: Profile | null;
    draft: ProfileSettings | null;
    busy: boolean;
    tab: Tab;
    onchange: (settings: ProfileSettings) => void;
    onsave: () => void;
    onrevert: () => void;
    onactivate: () => void;
    /** Unsaved lighting for this profile, if any. */
    lightDraft: Effect[] | undefined;
    onlightchange: (zones: Effect[]) => void;
    onlightsave: (zones: Effect[]) => void;
    onlightrevert: () => void;
  } = $props();

  const tabs = $derived<Tab[]>([
    "sensitivity",
    ...(profile && profile.buttons.length > 0 ? (["assignments"] as const) : []),
    ...(profile && mouse.has_lighting ? (["lighting"] as const) : []),
  ]);
  $effect(() => {
    if (!tabs.includes(tab)) tab = "sensitivity";
  });

  const dirty = $derived(!!(draft && profile && !same(draft, profile.settings)));
  const warning = $derived(draft ? problem(mouse, draft) : null);
  const stored = $derived((profile?.lighting ?? []).map((e) => e ?? changeEffect({ effect: "off" }, "off")));
  const zones = $derived(lightDraft ?? stored);
  const lights = $derived(zones.map((e) => (e.effect === "off" ? "#4a4f58" : css(colorOf(e) ?? [140, 60, 255]))));
  const lighting = $derived(tab === "lighting");
  const changed = $derived(lighting ? !!lightDraft : dirty);

  // Unsaved lighting is shown on the mouse while its tab is open.
  const trying = $derived(lighting && !!lightDraft);
  $effect(() => {
    if (trying) preview({ cmd: "preview_mouse_lighting", zones: $state.snapshot(zones) });
  });
  $effect(() => {
    if (trying) return () => preview({ cmd: "end_preview" });
  });
  const active = $derived(!!profile && profile.sector === mouse.active_sector && mouse.onboard_mode);
</script>

<div class="page">
  <nav aria-label="Mouse settings">
    {#each tabs as name (name)}
      <button class:selected={tab === name} aria-label={TITLES[name]} title={TITLES[name]}
        aria-current={tab === name} onclick={() => (tab = name)}><Icon {name} /></button>
    {/each}
  </nav>

  <aside>
    <h2>{TITLES[tab]}</h2>
    {#if profile && !profile.valid}
      <p class="warn">This profile fails its checksum, so it cannot be edited.</p>
    {/if}
    <div class="scroll">
      {#if tab === "sensitivity"}
        {#if draft}
          <SensitivityPanel {mouse} settings={draft} {onchange} />
        {:else}
          <p>Current DPI: <b>{mouse.current_dpi || "—"}</b></p>
          {#if mouse.dpi_max > 0}
            <p>Supported range: {mouse.dpi_min} – {mouse.dpi_max} DPI</p>
          {/if}
          <p>This Logitech mouse does not expose HID++ onboard profiles.</p>
        {/if}
      {:else if tab === "assignments" && profile}
        <p>What each button does in this profile, read from the mouse. Changing them is not built yet.</p>
        <ul>
          {#each profile.buttons as button, i (i)}
            <li><span>{describeButton(button)}</span><span class="dim">G{i + 1}</span></li>
          {/each}
        </ul>
      {:else if profile}
        {#key profile.sector}
          <MouseLighting {zones} unknown={profile.lighting.includes(null)} onchange={onlightchange} />
        {/key}
      {/if}
    </div>
    {#if warning && !lighting}<p class="warn" role="alert">{warning}</p>{/if}
    {#if profile}
      <footer>
        <button onclick={onactivate} disabled={busy || active}>{active ? "In use" : "Use this profile"}</button>
        {#if changed}
          <button onclick={lighting ? onlightrevert : onrevert} disabled={busy}>Revert</button>
          <button class="primary" disabled={busy || !profile.valid || (!lighting && !!warning)}
            onclick={() => (lighting ? onlightsave($state.snapshot(zones)) : onsave())}>
            Save to mouse
          </button>
        {/if}
      </footer>
    {/if}
  </aside>

  <section>
    <h1>{mouse.name}</h1>
    <div class="art">
      <MouseArt buttons={tab === "assignments" && profile ? profile.buttons : undefined} accent
        lights={lighting ? lights : undefined} animation={lighting ? zones : undefined} />
    </div>
    {#if tab === "sensitivity" && draft}
      <div class="dpi"><DpiTrack {mouse} settings={draft} {onchange} /></div>
    {/if}
  </section>
</div>

<style>
  .page { flex: 1; display: grid; grid-template-columns: 56px minmax(260px, 330px) minmax(0, 1fr); min-height: 0; padding: 0 0 12px 4px; }
  nav { display: flex; flex-direction: column; background: var(--panel); border-radius: 8px 0 0 8px; align-self: start; }
  nav button { height: 56px; background: none; border: none; border-radius: 0; color: var(--dim); display: grid; place-items: center; }
  nav button.selected { background: var(--accent); color: #1a0800; }
  aside { display: flex; flex-direction: column; min-height: 0; min-width: 0; background: var(--panel); border-left: 1px solid #000; border-radius: 0 8px 8px 0; padding: 16px 18px; }
  h2 { margin: 0; font-size: 22px; font-weight: 600; }
  .scroll { flex: 1; overflow: hidden auto; min-height: 0; padding: 2px 4px; }
  aside p { color: var(--dim); }
  aside p.warn { color: var(--warn); }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; justify-content: space-between; gap: 8px; padding: 9px 4px; border-bottom: 1px solid var(--line); }
  .dim { color: var(--dim); }
  footer { display: flex; flex-wrap: wrap; gap: 8px; padding-top: 12px; border-top: 1px solid var(--line); }
  footer .primary { flex: 1; }
  section { display: flex; flex-direction: column; align-items: center; min-width: 0; min-height: 0; padding: 0 24px; }
  h1 { margin: 4px 0 0; font-size: 20px; text-align: center; }
  .art { flex: 1; align-self: stretch; min-height: 240px; padding: 12px 0; }
  .dpi { width: min(560px, 100%); }
  @media (max-width: 960px) {
    .page { grid-template-columns: 56px minmax(0, 1fr); grid-template-rows: auto auto; gap: 12px 0; padding: 0 12px 16px; }
    nav { grid-row: 1; grid-column: 1; }
    aside { grid-row: 1; grid-column: 2; }
    section { grid-row: 2; grid-column: 1 / -1; padding: 8px 0 0; }
  }
</style>
