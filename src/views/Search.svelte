<script lang="ts">
  // Library search plus, with a TMDB key, titles the library doesn't have.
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
      <button class="clear" onclick={clear} aria-label="Clear search"><X size={18} /></button>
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
    {#each missing as item (`${item.mediaType}-${item.tmdbId}`)}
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
  .page { padding: 4vh var(--pad-page) 0; }
  .bar {
    position: sticky;
    top: calc(var(--header-h) + 8px);
    z-index: 5;
    display: flex;
    align-items: center;
    gap: 12px;
    width: min(640px, 100%);
    margin: 0 auto 36px;
    padding: 0 8px 0 20px;
    height: 56px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--bg-raised) 85%, transparent);
    backdrop-filter: blur(12px);
    border: 1px solid #ffffff14;
    box-shadow: 0 10px 30px #0008, 0 1px 0 #ffffff0a inset;
    color: var(--text-dim);
    transition: box-shadow 150ms, border-color 150ms;
  }
  .bar:focus-within { border-color: #ffffff30; box-shadow: 0 14px 40px #000a, 0 0 0 3px #7c8cff33; color: var(--text); }
  .bar input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    background: none;
    border: 0;
    outline: none;
    font-size: 17px;
    color: var(--text);
  }
  .bar input::-webkit-search-cancel-button { display: none; }
  .clear {
    width: 36px;
    height: 36px;
    padding: 0;
    display: grid;
    place-items: center;
    border-radius: 999px;
    background: none;
    color: var(--text-dim);
  }
  .clear:hover { background: var(--bg-hover); color: var(--text); }
  .center { text-align: center; }
  .small { font-size: var(--fs-sm); }
  .grid { display: flex; flex-wrap: wrap; justify-content: center; gap: 24px var(--gap); padding: 6px 0 24px; }
  .link { background: none; padding: 0; color: var(--accent); text-decoration: underline; }
</style>
