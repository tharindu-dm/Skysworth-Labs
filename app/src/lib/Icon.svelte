<script lang="ts">
  const PATHS = {
    sensitivity: "M12 3v4M12 17v4M3 12h4M17 12h4M12 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6",
    assignments: "M4 4h16v16H4zM12 8v8M8 12h8",
    lighting: "M12 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M19 5l-2 2M7 17l-2 2",
    back: "M20 12H4M10 6l-6 6l6 6",
    refresh: "M20 12a8 8 0 1 1-2.3-5.7M20 3v5h-5",
  };
  let { name }: { name: keyof typeof PATHS } = $props();
</script>

<svg viewBox="0 0 24 24" aria-hidden="true"><path d={PATHS[name]} /></svg>

<style>
  svg { width: 22px; height: 22px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
</style>
