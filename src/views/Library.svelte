<script lang="ts">
  import { untrack } from "svelte";
  import Card from "../components/Card.svelte";
  import { api, errorText } from "../lib/api";
  import type { BaseItem } from "../lib/types";

  let { library, onactivate }: { library: BaseItem; onactivate: (item: BaseItem) => void } = $props();

  const PAGE = 120;
  let items = $state<BaseItem[]>([]);
  let total = $state<number | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let sentinel = $state<HTMLElement>();
  // Bumped on library change; responses from an older generation are dropped.
  let gen = 0;
  let io: IntersectionObserver | undefined;

  async function loadMore() {
    if (loading || error || (total !== null && items.length >= total)) return;
    const g = gen;
    loading = true;
    try {
      const page = await api.libraryItems(library.id, items.length, PAGE);
      if (g !== gen) return;
      items.push(...page.items);
      total = page.totalRecordCount;
      // Re-observing fires a fresh callback, so loading continues while the
      // sentinel is still within range (IO only fires on intersection changes).
      requestAnimationFrame(() => {
        if (io && sentinel) {
          io.unobserve(sentinel);
          io.observe(sentinel);
        }
      });
    } catch (e) {
      if (g === gen) error = errorText(e);
    } finally {
      if (g === gen) loading = false;
    }
  }

  // Reset and load the first page when the library changes. Only `library.id`
  // is tracked: loadMore reads/writes loading/items/total, and tracking those
  // would re-trigger this effect in a loop.
  $effect(() => {
    library.id;
    untrack(() => {
      gen++;
      items = [];
      total = null;
      error = null;
      loading = false;
      loadMore();
    });
  });

  // Infinite scroll.
  $effect(() => {
    if (!sentinel) return;
    const obs = new IntersectionObserver((e) => e[0].isIntersecting && loadMore(), {
      rootMargin: "800px",
    });
    obs.observe(sentinel);
    io = obs;
    return () => {
      obs.disconnect();
      io = undefined;
    };
  });
</script>

<header>
  <h1>{library.name}</h1>
  {#if total !== null}<span class="dim">{total} items</span>{/if}
</header>
{#if error}<p class="error">{error}</p>{/if}
<div class="grid">
  {#each items as item (item.id)}
    <Card {item} {onactivate} />
  {/each}
</div>
<div bind:this={sentinel} class="sentinel">{#if loading}<span class="dim">Loading…</span>{/if}</div>

<style>
  header { display: flex; margin-top: 8px; align-items: baseline; gap: 12px; padding: 0 var(--pad-page); }
  h1 { font-size: var(--fs-xl); margin: 0 0 var(--sp-4); }
  p { padding: 0 var(--pad-page); }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, var(--card-poster));
    justify-content: space-between;
    gap: var(--sp-5) var(--gap);
    padding: 6px var(--pad-page);
  }
  .sentinel { height: 60px; display: grid; place-items: center; }
</style>
