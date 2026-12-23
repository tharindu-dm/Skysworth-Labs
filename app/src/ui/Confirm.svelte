<script lang="ts">
  import type { Snippet } from "svelte";

  /** A question in place of the button that asked it. Focus starts on the safe answer. */
  let { action, busy, onyes, onno, children }: {
    /** What will happen, as the button's words. */
    action: string;
    busy: boolean;
    onyes: () => void;
    onno: () => void;
    children: Snippet;
  } = $props();

  const focus = (node: HTMLButtonElement) => node.focus();
</script>

<div class="confirm" role="group" aria-label={action}>
  <div class="text">{@render children()}</div>
  <div class="answers">
    <button use:focus onclick={onno}>Cancel</button>
    <button class="danger" disabled={busy} onclick={onyes}>{action}</button>
  </div>
</div>

<style>
  .confirm { display: flex; flex-direction: column; gap: 8px; width: 100%; padding: 10px 12px; border: 1px solid var(--warn); border-radius: var(--radius); }
  .text { font-size: 13px; overflow-wrap: anywhere; }
  .answers { display: flex; flex-wrap: wrap; gap: 8px; }
  .danger { border-color: var(--warn); color: var(--warn); }
</style>
