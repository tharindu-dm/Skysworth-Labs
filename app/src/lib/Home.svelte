<script lang="ts">
  import Card from "../ui/Card.svelte";
  import KeyboardArt from "./KeyboardArt.svelte";
  import MouseArt from "./MouseArt.svelte";
  import type { State } from "./types";

  /** `null` until the devices have been read. */
  let { devices }: { devices: State | null } = $props();
</script>

<div class="cards">
  <div class="laptop">
    <Card href="#/laptop/performance">
      <h2>{devices?.laptop_name || "Laptop"}</h2>
      <p>Fans, power, network and health of this laptop</p>
    </Card>
  </div>
  {#if devices?.mouse}
    {@const mouse = devices.mouse}
    <div class="mouse">
      <Card href="#/mouse">
        <h2>{mouse.name}</h2>
        <p>
          {#if mouse.dpi_max > 0}{mouse.current_dpi} DPI · {/if}
          {mouse.has_onboard ? `onboard memory ${mouse.onboard_mode ? "on" : "off"}` : "connected"}
        </p>
        <span class="art"><MouseArt accent /></span>
      </Card>
    </div>
  {/if}
  {#if devices?.keyboard}
    <div class="keyboard">
      <Card href="#/keyboard">
        <h2>{devices.keyboard.name}</h2>
        <p>Connected</p>
        <span class="art"><KeyboardArt /></span>
      </Card>
    </div>
  {/if}
  {#if devices && !devices.mouse && !devices.keyboard}
    <p class="none">No mouse or keyboard found. Plug one in and refresh.</p>
  {/if}
</div>

<style>
  .cards { display: grid; grid-template-columns: repeat(12, minmax(0, 1fr)); gap: 16px; padding: 24px; align-content: start; }
  .laptop { grid-column: 1 / -1; display: grid; }
  .mouse { grid-column: span 4; display: grid; }
  .keyboard { grid-column: span 8; display: grid; }
  h2 { margin: 0; font-size: 20px; }
  p { margin: 4px 0 0; color: var(--dim); font-size: 13px; }
  .art { display: flex; align-items: center; justify-content: center; height: 300px; padding-top: 12px; }
  .none { grid-column: 1 / -1; }
</style>
