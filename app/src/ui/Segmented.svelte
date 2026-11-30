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
  .segmented {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(104px, 1fr));
    gap: 1px;
    background: var(--line);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  button {
    min-width: 0;
    padding: 9px 10px;
    border: none;
    border-radius: 0;
    box-shadow: none;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  button[aria-pressed="true"] {
    box-shadow: inset 0 -2px 0 var(--accent);
    color: var(--accent);
  }
</style>
