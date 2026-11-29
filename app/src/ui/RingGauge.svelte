<script lang="ts">
  let {
    value,
    label,
    detail = "",
    unit = "%",
  }: {
    value: number | null;
    label: string;
    detail?: string;
    unit?: string;
  } = $props();

  const r = 34;
  const c = 2 * Math.PI * r;
  const clamped = $derived(value === null ? 0 : Math.max(0, Math.min(100, value)));
  const offset = $derived(c * (1 - clamped / 100));
  const hot = $derived(clamped >= 85);
</script>

<div class="gauge">
  <svg viewBox="0 0 84 84" width="84" height="84" aria-hidden="true">
    <circle cx="42" cy="42" {r} class="track" />
    <circle
      cx="42"
      cy="42"
      {r}
      class="arc"
      class:hot
      stroke-dasharray={c}
      stroke-dashoffset={offset}
    />
  </svg>
  <div class="center">
    <span class="val">{value === null ? "—" : `${Math.round(value)}${unit}`}</span>
  </div>
  <div class="meta">
    <span class="label">{label}</span>
    {#if detail}<span class="detail">{detail}</span>{/if}
  </div>
</div>

<style>
  .gauge { position: relative; display: flex; flex-direction: column; align-items: center; gap: 6px; }
  svg { transform: rotate(-90deg); }
  circle { fill: none; stroke-width: 7; }
  .track { stroke: var(--line); }
  .arc { stroke: var(--accent); stroke-linecap: round; transition: stroke-dashoffset 220ms ease; }
  .arc.hot { stroke: var(--warn); }
  .center { position: absolute; top: 0; left: 50%; transform: translateX(-50%); width: 84px; height: 84px; display: grid; place-items: center; }
  .val { font-size: 16px; font-weight: 700; }
  .meta { text-align: center; display: flex; flex-direction: column; gap: 2px; }
  .label { font-size: 13px; font-weight: 600; }
  .detail { font-size: 12px; color: var(--dim); }
</style>
