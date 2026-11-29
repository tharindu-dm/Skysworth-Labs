<script lang="ts">
  import { css, hsvToRgb, rgbToHsv, wheelHue } from "./color";
  import type { Rgb } from "./types";

  let { color, onchange }: { color: Rgb; onchange: (color: Rgb) => void } = $props();

  const SWATCHES: Rgb[] = [
    [0, 170, 230], [255, 0, 60], [140, 60, 255], [255, 110, 0],
    [0, 255, 80], [255, 210, 0], [255, 255, 255], [0, 0, 0],
  ];
  const hsv = $derived(rgbToHsv(color));

  // Choosing a hue on a grey or black colour gives that hue at full strength.
  const setHue = (h: number) => onchange(hsvToRgb(h, hsv[1] || 1, hsv[2] || 1));

  function pick(event: PointerEvent) {
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    setHue(wheelHue(event.clientX - box.x - box.width / 2, event.clientY - box.y - box.height / 2));
  }
</script>

<div class="top">
  <div class="wheel" role="slider" tabindex="0" aria-label="Hue" aria-valuenow={hsv[0]}
    aria-valuemin="0" aria-valuemax="359"
    onpointerdown={(e) => {
      e.currentTarget.setPointerCapture(e.pointerId);
      pick(e);
    }}
    onpointermove={(e) => e.buttons === 1 && pick(e)}
    onkeydown={(e) => {
      const step = { ArrowRight: 5, ArrowUp: 5, ArrowLeft: -5, ArrowDown: -5 }[e.key];
      if (step) {
        e.preventDefault();
        setHue((hsv[0] + step + 360) % 360);
      }
    }}>
    <span class="centre" style:background={css(color)}></span>
    <span class="marker" style:transform="rotate({hsv[0]}deg) translateY(-52px)"></span>
  </div>
  <div class="channels">
    {#each ["R", "G", "B"] as name, i (name)}
      <label>{name}
        <input type="number" min="0" max="255" value={color[i]}
          onchange={(e) => {
            const v = Math.min(255, Math.max(0, Math.round(e.currentTarget.valueAsNumber || 0)));
            e.currentTarget.value = String(v);
            onchange(color.with(i, v));
          }} />
      </label>
    {/each}
  </div>
</div>

<label class="strength">Strength
  <input type="range" min="0" max="100" value={Math.round(hsv[2] * 100)}
    style:--end={css(hsvToRgb(hsv[0], hsv[1], 1))}
    oninput={(e) => onchange(hsvToRgb(hsv[0], hsv[1], e.currentTarget.valueAsNumber / 100))} />
</label>

<div class="swatches">
  {#each SWATCHES as swatch (swatch.join())}
    <button aria-label="Colour {swatch.join(', ')}" style:background={css(swatch)}
      class:selected={swatch.join() === color.join()} onclick={() => onchange(swatch)}></button>
  {/each}
</div>

<style>
  .top { display: flex; gap: 20px; align-items: center; }
  .wheel { position: relative; width: 124px; height: 124px; border-radius: 50%; flex: none; cursor: pointer; touch-action: none;
    background: conic-gradient(red, yellow, lime, cyan, blue, magenta, red); }
  .wheel::after { content: ""; position: absolute; inset: 20px; border-radius: 50%; background: var(--panel); }
  .centre { position: absolute; inset: 34px; border-radius: 50%; z-index: 1; }
  .marker { position: absolute; left: 53px; top: 53px; width: 18px; height: 18px; border-radius: 50%; border: 3px solid #fff; z-index: 1; pointer-events: none; }
  .channels { display: grid; gap: 8px; flex: 1; }
  .channels label { display: flex; gap: 10px; align-items: center; color: var(--dim); }
  input[type="number"] { width: 100%; min-width: 0; background: #000; border: 1px solid var(--line); border-radius: 6px; padding: 4px 8px; }
  .strength { display: block; margin-top: 14px; font-size: 12px; color: var(--dim); }
  .strength input { display: block; width: 100%; appearance: none; height: 14px; border-radius: 7px; background: linear-gradient(90deg, #000, var(--end)); }
  .strength input::-webkit-slider-thumb { appearance: none; width: 18px; height: 18px; border-radius: 50%; border: 3px solid #fff; }
  .swatches { display: grid; grid-template-columns: repeat(8, 1fr); gap: 6px; margin-top: 14px; }
  .swatches button { aspect-ratio: 1; padding: 0; border-radius: 50%; }
  .swatches button.selected { outline: 2px solid #fff; outline-offset: 2px; }
</style>
