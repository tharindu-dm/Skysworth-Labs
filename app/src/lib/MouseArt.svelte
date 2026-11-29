<!-- Our own drawing of a right-handed gaming mouse, with optional button callouts. -->
<script lang="ts">
  import { describeButton } from "./buttons";
  import { motion } from "./effect";
  import type { Effect } from "./types";

  let { buttons, accent = false, lights, animation }: {
    /** Effects of the two zones, to show their movement. */
    animation?: Effect[];
    buttons?: number[][];
    accent?: boolean;
    /** CSS colours of the DPI lights and the logo. */
    lights?: string[];
  } = $props();

  /** Where each button sits and where its label goes, in the mouse's button order. */
  const SPOTS = [
    { at: [355, 150], label: [150, 70] }, // primary
    { at: [445, 150], label: [650, 110] }, // secondary
    { at: [400, 150], label: [650, 50] }, // wheel click
    { at: [292, 305], label: [150, 350] }, // back
    { at: [296, 250], label: [150, 290] }, // forward
    { at: [270, 215], label: [150, 230] }, // sniper
    { at: [322, 170], label: [150, 170] }, // top-left rear
    { at: [326, 130], label: [150, 120] }, // top-left front
    { at: [400, 222], label: [650, 290] }, // behind the wheel
    { at: [413, 164], label: [650, 230] }, // wheel right
    { at: [387, 164], label: [650, 170] }, // wheel left
  ];
</script>

<svg viewBox={buttons ? "0 0 800 520" : "220 20 360 480"} role="img" aria-label="Mouse">
  <path class="body" d="M400 40 C470 40 505 75 512 150 C522 245 520 300 508 370 C492 455 455 485 400 485
    C340 485 300 455 288 385 C280 345 246 330 244 275 C242 225 270 190 288 150 C298 75 332 40 400 40 Z" />
  <path class="seam" d="M400 45 V120 M400 195 V252 M292 222 C330 262 470 262 514 222" />
  <rect class="part" x="385" y="120" width="30" height="75" rx="15" />
  <path class="seam" d="M388 135 h24 M388 150 h24 M388 165 h24 M388 180 h24" />
  <rect class="part" x="388" y="208" width="24" height="28" rx="6" />
  <rect class="part" x="315" y="112" width="16" height="34" rx="6" />
  <rect class="part" x="311" y="153" width="16" height="34" rx="6" />
  <rect class="part" x="283" y="230" width="22" height="42" rx="9" transform="rotate(14 294 251)" />
  <rect class="part" x="280" y="284" width="22" height="42" rx="9" transform="rotate(-6 291 305)" />
  <rect class="part" x="260" y="192" width="18" height="44" rx="8" transform="rotate(28 269 214)" />
  <circle class:glow={accent} class="logo" cx="400" cy="370" r="26"
    style:stroke={animation?.[1].effect === "cycle" ? "red" : lights?.[1]}
    style:animation={motion(animation?.[1])} />
  {#if lights}
    {#each [200, 216, 232] as y (y)}
      <path d="M303 {y} l16 -5" stroke-width="6" stroke-linecap="round"
        stroke={animation?.[0].effect === "cycle" ? "red" : lights[0]}
        style:animation={motion(animation?.[0])} />
    {/each}
  {/if}

  {#if buttons}
    {#each SPOTS.slice(0, buttons.length) as spot, i (i)}
      {@const left = spot.label[0] < 400}
      <path class="lead" d="M{spot.label[0] + (left ? 8 : -8)} {spot.label[1]} L{spot.at[0]} {spot.at[1]}" />
      <circle class="dot" cx={spot.at[0]} cy={spot.at[1]} r="5" />
      <text x={spot.label[0]} y={spot.label[1] + 5} text-anchor={left ? "end" : "start"}>
        {describeButton(buttons[i])}
      </text>
    {/each}
  {/if}
</svg>

<style>
  svg { width: 100%; height: 100%; }
  .body { fill: #26282d; stroke: #4a4f58; stroke-width: 2; }
  .part { fill: #16171a; stroke: #565c66; stroke-width: 1.5; }
  .seam { fill: none; stroke: #4a4f58; stroke-width: 2; }
  .logo { fill: none; stroke: #4a4f58; stroke-width: 6; }
  .logo.glow { stroke: var(--accent); }
  .lead { stroke: #9aa0aa; stroke-width: 1; fill: none; }
  .dot { fill: #fff; stroke: var(--accent); stroke-width: 2; }
  text { fill: var(--text); font-size: 17px; font-weight: 600; }
</style>
