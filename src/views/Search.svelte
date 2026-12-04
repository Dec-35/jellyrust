<script lang="ts">
  // Library search plus, with a TMDB key, titles the library doesn't have.
  import Underwater from "../components/Underwater.svelte";
  import { taste } from "../lib/taste.svelte";
  import SearchIcon from "@lucide/svelte/icons/search";
  import X from "@lucide/svelte/icons/x";
  import { onMount } from "svelte";
  import Card from "../components/Card.svelte";
  import MissingCard from "../components/MissingCard.svelte";
  import { api, errorText } from "../lib/api";
  import { nav } from "../lib/router.svelte";
  import type { BaseItem, TmdbItem } from "../lib/types";

  let { onopen, onopentmdb }: {
    onopen: (item: BaseItem) => void;
    onopentmdb: (item: TmdbItem) => void;
  } = $props();

  let term = $state("");
  let results = $state<BaseItem[]>([]);
  let missing = $state<TmdbItem[]>([]);
  let error = $state<string | null>(null);
  let searched = $state("");
  let loading = $state(false);
  let tmdb = $state(true);
  let input = $state<HTMLInputElement>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;

  onMount(() => {
    api.settings().then((s) => (tmdb = s.tmdbConfigured), () => {});
  });

  function oninput() {
    clearTimeout(timer);
    timer = setTimeout(run, 300);
  }

  function clear() {
    term = "";
    void run();
    input?.focus();
  }

  async function run() {
    const q = term.trim();
    const mine = ++seq;
    if (!q) {
      results = [];
      missing = [];
      searched = "";
      loading = false;
      return;
    }
    loading = true;
    // Library results show first; TMDB fills in when it answers.
    api.searchMissing(q).then(
      (m) => mine === seq && (missing = m),
      (e) => mine === seq && ((missing = []), console.warn("tmdb:", e)),
    );
    try {
      const r = await api.search(q);
      if (mine !== seq) return;
      results = r;
      searched = q;
      error = null;
    } catch (e) {
      if (mine === seq) error = errorText(e);
    } finally {
      if (mine === seq) loading = false;
    }
  }

</script>

<div class="page">
  <Underwater />
  <div class="bar">
    <SearchIcon size={20} strokeWidth={2} />
    <!-- svelte-ignore a11y_autofocus -->
    <input
      bind:this={input}
      type="search"
      placeholder="Search movies and shows"
      bind:value={term}
      {oninput}
      data-autofocus
      autofocus
      spellcheck="false"
      autocomplete="off"
    />
    {#if term}
      <button class="icon-btn" onclick={clear} aria-label="Clear search" title="Clear"><X size={18} /></button>
    {/if}
  </div>

  {#if error}<p class="error center">{error}</p>{/if}
  {#if searched && !results.length && !missing.length && !loading}
    <p class="dim center">No results for “{searched}”.</p>
  {/if}

  <div class="grid">
    {#each results as item (item.id)}
      <Card {item} shape={item.type === "Episode" ? "landscape" : "poster"} onactivate={onopen} />
    {/each}
    {#each missing.filter((m) => !taste.isHidden(m)) as item (`${item.mediaType}-${item.tmdbId}`)}
      <MissingCard {item} onactivate={onopentmdb} />
    {/each}
  </div>

  {#if searched && !tmdb}
    <p class="dim small center">
      Add a TMDB API key in <button class="link" onclick={() => nav.root({ name: "settings" })}>Settings</button>
      to also see movies and shows you don't have.
    </p>
  {/if}
</div>

<style>
  /* Own stacking context: the backdrop (z-index -1) sits behind everything here. */
  .page { position: relative; isolation: isolate; padding: 4vh var(--pad-page) 0; }
  /* The field recipe, large and floating (docs/design-system.html § Inputs). */
  .bar {
    position: sticky;
    top: calc(var(--header-h) + var(--sp-2));
    z-index: 5;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    width: min(640px, 100%);
    margin: 0 auto var(--sp-6);
    padding: 0 var(--sp-1) 0 var(--field-pad-x);
    height: var(--control-h-lg);
    border-radius: var(--radius);
    background: var(--field-bg);
    border: 1px solid var(--field-border);
    box-shadow: var(--shadow-2);
    color: var(--text-dim);
    transition: box-shadow var(--t-fast), border-color var(--t-fast);
  }
  .bar:hover { border-color: var(--field-border-hover); }
  .bar:focus-within { border-color: var(--accent); box-shadow: var(--shadow-2), var(--ring); color: var(--text); }
  .bar input,
  .bar input:hover,
  .bar input:focus {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    background: none;
    border: 0;
    box-shadow: none;
    outline: none;
    font-size: var(--fs-lg);
    color: var(--text);
  }
  .bar input::-webkit-search-cancel-button { display: none; }
  .center { text-align: center; }
  .small { font-size: var(--fs-sm); }
  .grid { display: flex; flex-wrap: wrap; justify-content: center; gap: var(--sp-5) var(--gap); padding: 6px 0 var(--sp-5); }
  .link { display: inline; min-height: 0; background: none; padding: 0; color: var(--accent); text-decoration: underline; }
</style>
