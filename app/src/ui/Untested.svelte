<script lang="ts">
  import type { Snippet } from "svelte";

  let { children }: { children: Snippet } = $props();
</script>

<p class="untested" role="note"><strong>Untested</strong> <span>{@render children()}</span></p>

<style>
  .untested { display: flex; gap: 10px; align-items: baseline; margin: 0 24px 12px; padding: 10px 14px; border: 1px solid var(--warn); border-radius: var(--radius); font-size: 13px; }
  strong { color: var(--warn); font-size: 11px; text-transform: uppercase; letter-spacing: 0.08em; }
</style>
