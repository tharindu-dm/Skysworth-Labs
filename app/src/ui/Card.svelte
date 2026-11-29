<script lang="ts">
  import type { Snippet } from "svelte";

  let { href, children }: { href?: string; children: Snippet } = $props();
</script>

<svelte:element this={href ? "a" : "div"} class="card" {href}>
  {@render children()}
</svelte:element>

<style>
  .card { display: flex; flex-direction: column; min-width: 0; padding: 20px 22px; color: inherit; text-decoration: none; background: linear-gradient(180deg, var(--surface-2), var(--surface-1)); border: 1px solid #000; border-radius: var(--radius); box-shadow: inset 0 1px 0 var(--edge); }
  a.card:hover { border-color: var(--accent); }
</style>
