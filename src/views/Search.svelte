<script lang="ts">
  import Card from "../components/Card.svelte";
  import { api, errorText } from "../lib/api";
  import type { BaseItem } from "../lib/types";

  let { onopen }: { onopen: (item: BaseItem) => void } = $props();

  let term = $state("");
  let results = $state<BaseItem[]>([]);
  let error = $state<string | null>(null);
  let searched = $state("");
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;

  function oninput() {
    clearTimeout(timer);
    timer = setTimeout(run, 300);
  }

  async function run() {
    const q = term.trim();
    const mine = ++seq;
    if (!q) {
      results = [];
      searched = "";
      return;
    }
    try {
      const r = await api.search(q);
      if (mine !== seq) return;
      results = r;
      searched = q;
      error = null;
    } catch (e) {
      if (mine === seq) error = errorText(e);
    }
  }
</script>

<div class="bar">
  <!-- svelte-ignore a11y_autofocus -->
  <input
    type="search"
    placeholder="Search movies, shows, episodes…"
    bind:value={term}
    {oninput}
    data-autofocus
    autofocus
  />
</div>
{#if error}<p class="error pad">{error}</p>{/if}
{#if searched && !results.length}<p class="dim pad">No results for “{searched}”.</p>{/if}
<div class="grid">
  {#each results as item (item.id)}
    <Card {item} shape={item.type === "Episode" ? "landscape" : "poster"} onactivate={onopen} />
  {/each}
</div>

<style>
  .bar { padding: 0 var(--pad-page) 20px; max-width: 720px; }
  .pad { padding: 0 var(--pad-page); }
  .grid { display: flex; flex-wrap: wrap; gap: 24px var(--gap); padding: 6px var(--pad-page); }
</style>
