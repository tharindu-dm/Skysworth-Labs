<script lang="ts">
  import Card from "../ui/Card.svelte";

  let { title, milestone, about }: { title: string; milestone: string; about: string } = $props();
</script>

<div class="wrap">
  <Card>
    <h1>{title}</h1>
    <p>{about}</p>
    <p class="dim">Not built yet. It arrives in stage {milestone}.</p>
  </Card>
</div>

<style>
  .wrap { padding: 28px; max-width: 560px; }
  h1 { margin: 0 0 10px; font-size: 20px; }
  p { margin: 0 0 6px; }
  .dim { color: var(--dim); }
</style>
