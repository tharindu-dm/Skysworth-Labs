<script lang="ts">
  import { href, type Section } from "../lib/routes";

  let { section, current }: { section: Section; current: string | null } = $props();
</script>

<nav aria-label={section.label}>
  {#each section.tabs as tab (tab.id)}
    <a href={href({ section: section.id, tab: tab.id })} class:current={current === tab.id}
      aria-current={current === tab.id ? "page" : undefined}>{tab.label}</a>
  {/each}
</nav>

<style>
  nav { display: flex; align-self: stretch; gap: 2px; }
  a { position: relative; display: grid; place-items: center; min-width: 118px; padding: 0 16px; color: var(--dim); text-decoration: none; font-family: var(--font-display); font-size: 13px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.04em; background: #101114; }
  a:hover { color: var(--text); }
  a.current { color: var(--text); background: var(--metal); }
  a.current::before { content: ""; position: absolute; inset: 0 0 auto; height: 2px; background: var(--accent-grad); }
</style>
