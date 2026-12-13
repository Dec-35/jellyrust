<script lang="ts">
  // Library search plus, with Seerr, titles the library doesn't have.
  import Underwater from "../components/Underwater.svelte";
  import { taste } from "../lib/taste.svelte";
  import SearchIcon from "@lucide/svelte/icons/search";
  import X from "@lucide/svelte/icons/x";
  import { onMount, untrack } from "svelte";
  import Card from "../components/Card.svelte";
  import Row from "../components/Row.svelte";
  import MissingCard from "../components/MissingCard.svelte";
  import { access } from "../lib/access.svelte";
  import { api, errorText } from "../lib/api";
  import { nav, type Route } from "../lib/router.svelte";
  import type { BaseItem, TmdbItem } from "../lib/types";

  let { route, onopen, onopentmdb }: {
    route: Extract<Route, { name: "search" }>;
    onopen: (item: BaseItem) => void;
    onopentmdb: (item: TmdbItem) => void;
  } = $props();

  // Our own history entry (read once: the prop moves on when we navigate away).
  // It has a memory when we're coming back to it; the nav button starts afresh.
  const entry = untrack(() => route);
  const memory = untrack(() => entry.memory);

  let term = $state(memory?.term ?? "");
  let results = $state<BaseItem[]>(memory?.results ?? []);
  let missing = $state<TmdbItem[]>(memory?.missing ?? []);
  let error = $state<string | null>(null);
  let searched = $state(memory?.searched ?? "");
  let episodes = $state<HTMLDivElement>();
  let episodesScroll = $state(memory?.episodesScroll ?? 0);

  $effect(() => {
    entry.memory = { term, searched, results, missing, episodesScroll };
  });
  let loading = $state(false);
  /** Why titles beyond the library aren't searched, if they aren't. */
  const note = $derived(access.seerr && !access.catalogue ? access.seerr.message : null);
  let input = $state<HTMLInputElement>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;

  onMount(() => {
    const list = episodes?.querySelector(".scroller");
    if (list) list.scrollLeft = memory?.episodesScroll ?? 0;
    // The saved results are on screen; refresh them (watched state, or a
    // search that hadn't finished when we left).
    if (term.trim()) void run();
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
    // Library results show first; Seerr fills in when it answers.
    api.searchMissing(q).then(
      (m) => mine === seq && (missing = m),
      (e) => mine === seq && ((missing = []), console.warn("seerr:", e)),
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
    {#each results.filter((i) => i.type !== "Episode") as item (item.id)}
      <Card {item} onactivate={onopen} />
    {/each}
    {#each missing.filter((m) => !taste.isHidden(m)) as item (`${item.mediaType}-${item.tmdbId}`)}
      <MissingCard {item} onactivate={onopentmdb} />
    {/each}
  </div>

  <div class="episodes" bind:this={episodes}
    onscrollcapture={(e) => (episodesScroll = (e.target as HTMLElement).scrollLeft)}>
    <Row title="Episodes" items={results.filter((i) => i.type === "Episode")} shape="landscape" onactivate={onopen} />
  </div>

  {#if searched && note}
    <p class="dim small center">
      Only your library was searched. {note}.
      <button class="link" onclick={() => nav.root({ name: "settings" })}>Settings</button>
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
    padding: 0 6px 0 20px;
    height: var(--control-h-lg);
    border-radius: var(--radius-pill);
    background: var(--glass-bg);
    -webkit-backdrop-filter: var(--glass-blur);
    backdrop-filter: var(--glass-blur);
    border: 1px solid var(--glass-border);
    box-shadow: var(--shadow-soft);
    color: var(--text-dim);
    transition: box-shadow var(--t-fast), border-color var(--t-fast);
  }
  .bar:hover { border-color: var(--hairline); }
  /* The field is focused on arrival, so its focus state is the quiet one. */
  .bar:focus-within {
    border-color: color-mix(in srgb, var(--accent) 55%, transparent);
    box-shadow: var(--shadow-soft), var(--ring);
    color: var(--text);
  }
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
  /* Rows bring their own page padding: let this one run edge to edge. */
  .episodes { margin: 0 calc(-1 * var(--pad-page)); }
  .center { text-align: center; }
  .small { font-size: var(--fs-sm); }
  .grid { display: flex; flex-wrap: wrap; justify-content: flex-start; align-items: flex-start; gap: var(--sp-5) var(--gap); padding: 6px 0 var(--sp-5); }
  .link { display: inline; min-height: 0; background: none; padding: 0; color: var(--accent); text-decoration: underline; }
</style>
