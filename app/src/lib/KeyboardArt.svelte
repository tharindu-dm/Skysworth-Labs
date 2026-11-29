<!-- Our own drawing of a full-size keyboard. -->
<script lang="ts">
  import { css } from "./color";
  import { motion } from "./effect";
  import { KEYS, type Colors } from "./keys";
  import type { Effect } from "./types";

  let { colors, onkey, animation }: {
    colors?: Colors;
    onkey?: (code: number) => void;
    animation?: Effect;
  } = $props();

  const U = 40;
  /** Painting continues while the pointer is held down. */
  let painting = false;
  const touch = (code: number) => onkey?.(code);
</script>

<svelte:window onpointerup={() => (painting = false)} />

<svg viewBox="-16 -16 932 284" role={onkey ? "group" : "img"} aria-label="Keyboard">
  <rect class="case" x="-14" y="-14" width="928" height="280" rx="16" />
  {#each KEYS as key, i (i)}
    {@const color = colors?.[key.code]}
    <!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_tabindex -->
    <g class:paintable={!!onkey}
      role={onkey ? "button" : undefined}
      tabindex={onkey ? 0 : undefined}
      aria-label={onkey ? `Paint ${key.label || "Space"}` : undefined}
      onpointerdown={(e) => {
        painting = true;
        (e.target as Element).releasePointerCapture?.(e.pointerId);
        touch(key.code);
      }}
      onpointerenter={() => painting && touch(key.code)}
      onkeydown={(e) => (e.key === "Enter" || e.key === " ") && touch(key.code)}>
      <rect class="key" x={key.x * U + 2} y={key.y * U + 2} width={key.width * U - 4} height={U - 4}
        rx="5" style:stroke={color ? css(color) : undefined} />
      <text x={(key.x + key.width / 2) * U} y={key.y * U + U / 2 + 4}
        style:fill={animation?.effect === "cycle" ? "red" : color ? css(color) : undefined}
        style:animation={motion(animation)}>{key.label}</text>
    </g>
  {/each}
</svg>

<style>
  svg { width: 100%; height: auto; touch-action: none; user-select: none; }
  .case { fill: #202226; stroke: #3d424a; stroke-width: 2; }
  .key { fill: #131416; stroke: #444a53; stroke-width: 1.5; }
  .paintable { cursor: crosshair; }
  .paintable:hover .key { fill: #25272c; }
  text { fill: #c8ccd3; font-size: 11px; font-weight: 600; text-anchor: middle; pointer-events: none; }
</style>
