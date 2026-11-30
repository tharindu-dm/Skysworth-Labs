<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import ColorPicker from "./ColorPicker.svelte";
  import { preview as live } from "./daemon";
  import { changeEffect, colorOf } from "./effect";
  import EffectPicker from "./EffectPicker.svelte";
  import Icon from "./Icon.svelte";
  import KeyboardArt from "./KeyboardArt.svelte";
  import { GROUPS, paint, toLighting, type Colors } from "./keys";
  import type { Effect, KeyboardLighting, Rgb } from "./types";

  let { name, lighting, hasEffects, hasPerKey, busy, onapply }: {
    name: string;
    lighting: KeyboardLighting;
    hasEffects: boolean;
    hasPerKey: boolean;
    busy: boolean;
    onapply: (lighting: KeyboardLighting) => void;
  } = $props();

  // The page starts from what is saved; later refreshes keep unsaved edits.
  const saved = untrack(() => lighting);
  let tab = $state<"effect" | "keys">(
    saved.mode === "keys" && untrack(() => hasPerKey) ? "keys" : untrack(() => hasEffects) ? "effect" : "keys",
  );
  let chosen = $state<Effect>(saved.mode === "effect" ? saved.effect : changeEffect({ effect: "off" }, "static"));
  let colors = $state<Colors>(saved.mode === "keys" ? Object.fromEntries(saved.keys) : {});
  let brush = $state<Rgb>([0, 170, 230]);

  /** The drawing previews the colour; animated effects are shown still. */
  const preview = $derived(
    tab === "keys" ? colors : paint({}, GROUPS.All, colorOf(chosen) ?? (chosen.effect === "off" ? [60, 60, 60] : brush)),
  );

  const wanted = (): KeyboardLighting =>
    tab === "keys"
      ? { mode: "keys", keys: toLighting($state.snapshot(colors)) }
      : { mode: "effect", effect: $state.snapshot(chosen) };

  // Edits show on the keyboard as they are made; opening the page changes nothing.
  let opened = JSON.stringify(untrack(wanted));
  $effect(() => {
    const next = wanted();
    if (JSON.stringify(next) === opened) return;
    opened = "";
    live({ cmd: "preview_keyboard_lighting", lighting: next });
  });
  onDestroy(() => live({ cmd: "end_preview" }));
</script>

<div class="page">
  <nav aria-label="Keyboard settings">
    <button class="selected" aria-label="Lighting" title="Lighting"><Icon name="lighting" /></button>
  </nav>
  <aside>
    <h2>Lighting</h2>
    {#if !hasEffects && !hasPerKey}
      <p>This Logitech keyboard does not expose HID++ RGB lighting controls.</p>
    {:else}
      <div class="tabs">
        {#if hasEffects}
          <button class:selected={tab === "effect"} onclick={() => (tab = "effect")}>Effects</button>
        {/if}
        {#if hasPerKey}
          <button class:selected={tab === "keys"} onclick={() => (tab = "keys")}>Paint keys</button>
        {/if}
      </div>
      <div class="scroll">
        {#if tab === "effect" && hasEffects}
          <EffectPicker effect={chosen} onchange={(e) => (chosen = e)} />
        {:else if hasPerKey}
          <p>Pick a colour, then click or drag across keys.</p>
          <ColorPicker color={brush} onchange={(c) => (brush = c)} />
        {/if}
      </div>
      <footer>
        <button onclick={() => onapply({ mode: "default" })} disabled={busy || lighting.mode === "default"}
          title="Stop managing the lights. The keyboard's own effect returns when you replug it.">
          Use keyboard's own
        </button>
        <button class="primary" onclick={() => onapply(wanted())} disabled={busy}>
          Save to keyboard
        </button>
      </footer>
    {/if}
  </aside>
  <section>
    <h1>{name}</h1>
    <KeyboardArt colors={preview} animation={tab === "effect" ? chosen : undefined}
      onkey={tab === "keys" ? (code) => (colors = paint(colors, [code], $state.snapshot(brush))) : undefined} />
    {#if tab === "keys"}
      <h3>Quick colour</h3>
      <div class="groups">
        {#each Object.entries(GROUPS) as [group, codes] (group)}
          <button onclick={() => (colors = paint(colors, codes, $state.snapshot(brush)))}>{group}</button>
        {/each}
        <button onclick={() => (colors = {})}>Clear</button>
      </div>
    {/if}
  </section>
</div>

<style>
  .page { flex: 1; display: grid; grid-template-columns: 56px minmax(260px, 330px) minmax(0, 1fr); min-height: 0; padding: 0 0 12px 4px; }
  nav { display: flex; flex-direction: column; background: var(--panel); border-radius: 8px 0 0 8px; align-self: start; }
  nav button { height: 56px; border: none; border-radius: 0; display: grid; place-items: center; background: var(--accent); color: #1a0800; }
  aside { display: flex; flex-direction: column; min-height: 0; min-width: 0; background: var(--panel); border-left: 1px solid #000; border-radius: 0 8px 8px 0; padding: 16px 18px; }
  h2 { margin: 0 0 10px; font-size: 22px; font-weight: 600; }
  .tabs { display: flex; gap: 6px; }
  .tabs button { flex: 1; }
  .tabs button.selected { border-color: var(--accent); background: #000; }
  .scroll { flex: 1; overflow: hidden auto; min-height: 0; padding: 2px 4px; }
  .scroll p { color: var(--dim); }
  footer { display: flex; flex-wrap: wrap; gap: 8px; padding-top: 12px; border-top: 1px solid var(--line); }
  footer .primary { flex: 1; }
  section { min-width: 0; overflow-y: auto; padding: 0 24px; display: flex; flex-direction: column; align-items: center; }
  section :global(svg) { max-width: 900px; flex: none; }
  h1 { margin: 4px 0 24px; font-size: 20px; text-align: center; }
  h3 { margin: 24px 0 10px; font-size: 12px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--dim); }
  .groups { display: flex; flex-wrap: wrap; justify-content: center; gap: 8px; }
  .groups button { background: none; border-color: transparent; font-weight: 700; text-transform: uppercase; font-size: 12px; }
  @media (max-width: 960px) {
    .page { grid-template-columns: 56px minmax(0, 1fr); grid-template-rows: auto auto; gap: 12px 0; padding: 0 12px 16px; }
    nav { grid-row: 1; grid-column: 1; }
    aside { grid-row: 1; grid-column: 2; }
    section { grid-row: 2; grid-column: 1 / -1; padding: 8px 0 0; }
  }
</style>
