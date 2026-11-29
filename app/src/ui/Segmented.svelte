<script lang="ts" generics="Id extends string">
  let { label, options, value, busy, onpick }: {
    label: string;
    options: { id: Id; label: string; disabled: boolean }[];
    value: Id | null;
    busy: boolean;
    onpick: (id: Id) => void;
  } = $props();
</script>

<div class="segmented" role="group" aria-label={label}>
  {#each options as option (option.id)}
    <button aria-pressed={value === option.id} disabled={busy || option.disabled}
      onclick={() => onpick(option.id)}>{option.label}</button>
  {/each}
</div>

<style>
  .segmented { display: flex; }
  button { flex: 1 1 0; min-width: max-content; padding: 9px 12px; border-radius: 0; }
  button + button { border-left: none; }
  button:first-child { border-radius: var(--radius) 0 0 var(--radius); }
  button:last-child { border-radius: 0 var(--radius) var(--radius) 0; }
  button[aria-pressed="true"] { border-bottom: 2px solid var(--accent); color: var(--accent); }
</style>
