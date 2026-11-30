<script lang="ts">
  import mark from "../lib/mark.svg?raw";
  import { href, parse, sectionLabel, SECTIONS, type SectionId } from "../lib/routes";
  import type { ChassisKind } from "../lib/types";

  let { current, absent, chassis }: { current: SectionId; absent: SectionId[]; chassis?: ChassisKind } = $props();
</script>

<nav aria-label="Sections">
  <a class="brand" href="#/home">
    <span class="mark">{@html mark}</span>
    <strong>Skysworth Labs</strong>
  </a>
  <ul>
    {#each SECTIONS as section (section.id)}
      <li class:apart={section.id === "laptop" || section.id === "gear"}>
        <a href={href(parse(`#/${section.id}`))} class:current={current === section.id}
          class:absent={absent.includes(section.id)}
          aria-current={current === section.id ? "page" : undefined}>
          {sectionLabel(section, chassis)}
          {#if absent.includes(section.id)}<small>not connected</small>{/if}
        </a>
      </li>
    {/each}
  </ul>
</nav>

<style>
  nav { display: flex; flex-direction: column; min-height: 0; overflow-y: auto; background: #101114; border-right: 1px solid #000; box-shadow: inset -1px 0 0 var(--edge); }
  a { color: inherit; text-decoration: none; }
  .brand { display: flex; align-items: center; gap: 10px; padding: 18px 18px 20px; }
  .brand strong { font-family: var(--font-display); font-size: 17px; text-transform: uppercase; letter-spacing: 0.06em; }
  .mark { display: flex; }
  .mark :global(svg) { width: 34px; height: auto; }
  ul { list-style: none; margin: 0; padding: 0; }
  li.apart { border-top: 1px solid var(--line); margin-top: 8px; padding-top: 8px; }
  li a { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; padding: 11px 18px; font-family: var(--font-display); font-size: 13px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.04em; border-left: 3px solid transparent; }
  li a:hover { background: var(--surface-2); }
  /* The one bright thing in the frame: where you are. */
  li a.current { background: var(--metal); border-image: linear-gradient(180deg, #ff2d00, #ff8a00) 1; }
  li a.absent { color: var(--dim); }
  small { font-size: 11px; font-weight: 400; text-transform: none; letter-spacing: 0; color: var(--dim); }
  @media (max-width: 720px) {
    nav { flex-direction: row; align-items: center; overflow-x: auto; overflow-y: hidden; border-right: none; border-bottom: 1px solid #000; box-shadow: inset 0 -1px 0 var(--edge); }
    .brand { padding: 10px 14px; flex: none; }
    .brand strong { display: none; }
    ul { display: flex; flex: none; }
    li.apart { border-top: none; margin-top: 0; padding-top: 0; border-left: 1px solid var(--line); }
    li a { padding: 12px 12px; white-space: nowrap; border-left: none; border-bottom: 3px solid transparent; }
    li a.current { border-image: linear-gradient(90deg, #ff2d00, #ff8a00) 1; }
    li a small { display: none; }
  }
</style>
