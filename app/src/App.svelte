<script lang="ts">
  import { onMount } from "svelte";
  import { send } from "./lib/daemon";
  import GearPage from "./lib/GearPage.svelte";
  import HeadsetPage from "./lib/HeadsetPage.svelte";
  import Home from "./lib/Home.svelte";
  import Icon from "./lib/Icon.svelte";
  import KeyboardPage from "./lib/KeyboardPage.svelte";
  import MousePage from "./lib/MousePage.svelte";
  import NetworkPage from "./lib/NetworkPage.svelte";
  import OverclockPage from "./lib/OverclockPage.svelte";
  import PerformancePage from "./lib/PerformancePage.svelte";
  import SettingsPage from "./lib/SettingsPage.svelte";
  import StoragePage from "./lib/StoragePage.svelte";
  import VitalsPage from "./lib/VitalsPage.svelte";
  import { same } from "./lib/profile";
  import { parse, sectionLabel, SECTIONS, type SectionId } from "./lib/routes";
  import type { Command, Effect, Preview, ProfileSettings, State } from "./lib/types";
  import Placeholder from "./shell/Placeholder.svelte";
  import Sidebar from "./shell/Sidebar.svelte";
  import TopTabs from "./shell/TopTabs.svelte";

  let latest = $state<State | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let route = $state(parse(location.hash));
  const section = $derived(SECTIONS.find((s) => s.id === route.section)!);
  /** The page's entry in the registry, if it is one that is not built yet. */
  const pending = $derived(section.tabs.find((t) => t.id === route.tab) ?? section);
  let tab = $state<"sensitivity" | "assignments" | "lighting">("sensitivity");
  let selected = $state<number | null>(null);
  /** Unsaved edits, kept per profile so switching profiles loses nothing. */
  let drafts = $state<Record<number, ProfileSettings>>({});

  let lightDrafts = $state<Record<number, Effect[]>>({});

  const mouse = $derived(latest?.mouse ?? null);
  const profile = $derived(
    mouse?.profiles.find((p) => p.sector === (selected ?? mouse.active_sector)) ?? mouse?.profiles[0] ?? null,
  );
  const draft = $derived(profile ? (drafts[profile.sector] ?? profile.settings) : null);
  const absent = $derived<SectionId[]>(
    latest ? [...(latest.mouse ? [] : ["mouse" as const]), ...(latest.keyboard ? [] : ["keyboard" as const])] : [],
  );

  async function run(command: Exclude<Command, Preview>): Promise<boolean> {
    if (busy) return false;
    busy = true;
    try {
      latest = await send(command);
      error = null;
      return true;
    } catch (e) {
      error = String(e);
      return false;
    } finally {
      busy = false;
    }
  }

  async function save() {
    if (!profile || !draft) return;
    const sector = profile.sector;
    if (await run({ cmd: "save_profile", sector, settings: $state.snapshot(draft) })) delete drafts[sector];
  }

  async function saveLights(sector: number, zones: Effect[]) {
    if (await run({ cmd: "save_mouse_lighting", sector, zones })) delete lightDrafts[sector];
  }

  const unsaved = (sector: number, saved: ProfileSettings) => !!drafts[sector] && !same(drafts[sector], saved);

  onMount(() => {
    const refresh = () => void run({ cmd: "state" });
    const moved = () => (route = parse(location.hash));
    refresh();
    window.addEventListener("hashchange", moved);
    return () => {
      window.removeEventListener("hashchange", moved);
    };
  });
</script>

<Sidebar current={route.section} {absent} chassis={latest?.chassis} />

<main>
  <header>
    {#if section.tabs.length}
      <TopTabs {section} current={route.tab} />
    {:else if route.section === "mouse" && mouse}
      <h1>{mouse.name}</h1>
    {:else if route.section === "keyboard" && latest?.keyboard}
      <h1>{latest.keyboard.name}</h1>
    {:else}
      <h1>{sectionLabel(section, latest?.chassis)}</h1>
    {/if}
    {#if route.section === "mouse" && mouse?.has_onboard && profile}
      <label>
        <span>Onboard profile</span>
        <select value={profile.sector} onchange={(e) => (selected = Number(e.currentTarget.value))}>
          {#each mouse.profiles as p, i (p.sector)}
            <option value={p.sector}>
              Profile {i + 1}{p.sector === mouse.active_sector ? " (in use)" : ""}{unsaved(p.sector, p.settings) || lightDrafts[p.sector] ? " • unsaved" : ""}
            </option>
          {/each}
        </select>
      </label>
    {/if}
    <button class="icon end" aria-label="Refresh" title="Refresh" disabled={busy}
      onclick={() => run({ cmd: "state" })}><Icon name="refresh" /></button>
  </header>

  {#if error}
    <p class="banner" role="alert">{error}</p>
  {/if}

  <div class="body">
    {#if route.section === "home"}
      <Home devices={latest} />
    {:else if route.section === "laptop" && route.tab === "performance"}
      <PerformancePage chassis={latest?.chassis} />
    {:else if route.section === "laptop" && route.tab === "network"}
      <NetworkPage />
    {:else if route.section === "laptop" && route.tab === "vitals"}
      <VitalsPage />
    {:else if route.section === "laptop" && route.tab === "overclock"}
      <OverclockPage />
    {:else if route.section === "gear"}
      <GearPage tab={route.tab} devices={latest} />
    {:else if route.section === "headset"}
      <HeadsetPage />
    {:else if route.section === "storage"}
      <StoragePage />
    {:else if route.section === "settings"}
      <SettingsPage />
    {:else if pending.milestone}
      <Placeholder title={pending.label} milestone={pending.milestone} about={pending.about ?? ""} />
    {:else if !latest}
      {#if !error}<p class="empty">Reading your devices…</p>{/if}
    {:else if route.section === "mouse" && mouse}
      <MousePage {mouse} {profile} {draft} {busy} bind:tab
        onchange={(s) => { if (profile) drafts[profile.sector] = s; }}
        onsave={save}
        lightDraft={profile ? lightDrafts[profile.sector] : undefined}
        onlightchange={(zones) => { if (profile) lightDrafts[profile.sector] = zones; }}
        onlightsave={(zones) => { if (profile) void saveLights(profile.sector, zones); }}
        onlightrevert={() => { if (profile) delete lightDrafts[profile.sector]; }}
        onrevert={() => { if (profile) delete drafts[profile.sector]; }}
        onactivate={() => { if (profile) void run({ cmd: "activate_profile", sector: profile.sector }); }} />
    {:else if route.section === "keyboard" && latest.keyboard}
      <KeyboardPage name={latest.keyboard.name} lighting={latest.keyboard.lighting}
        hasEffects={latest.keyboard.has_effects} hasPerKey={latest.keyboard.has_per_key} {busy}
        onapply={(lighting) => run({ cmd: "set_keyboard_lighting", lighting })} />
    {:else}
      <p class="empty">This device is not connected. Plug it in and refresh.</p>
    {/if}
  </div>
</main>

<style>
  main { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  header { display: flex; flex: none; flex-wrap: wrap; gap: 8px 16px; align-items: center; min-height: 52px; padding-right: 16px; margin-bottom: 12px; background: #101114; border-bottom: 1px solid #000; }
  h1 { margin: 0; padding-left: 24px; font-size: 18px; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  label { display: flex; flex-direction: column; margin-left: auto; padding-left: 16px; font-size: 11px; color: var(--dim); }
  select { background: transparent; color: var(--accent); border: none; padding: 1px 0; font: 600 14px system-ui, sans-serif; cursor: pointer; }
  .icon { background: none; border: none; box-shadow: none; padding: 8px; display: grid; place-items: center; }
  .end { margin-left: auto; }
  label + .end { margin-left: 0; }
  .banner { flex: none; margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); }
  .body { flex: 1; display: flex; flex-direction: column; min-height: 0; overflow: auto; }
  .empty { padding: 32px; text-align: center; color: var(--dim); }
</style>
