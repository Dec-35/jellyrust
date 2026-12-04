<script lang="ts">
  // Horizontal row of TMDB titles the library doesn't have.
  import MissingCard from "./MissingCard.svelte";
  import type { TmdbItem } from "../lib/types";

  let { title, items, onactivate }: {
    title: string;
    items: TmdbItem[];
    onactivate: (item: TmdbItem) => void;
  } = $props();
</script>

{#if items.length}
  <section>
    <h2>{title}</h2>
    <div class="scroller">
      {#each items as item (`${item.mediaType}-${item.tmdbId}`)}
        <MissingCard {item} {onactivate} />
      {/each}
    </div>
  </section>
{/if}

<style>
  section { margin-bottom: 28px; }
  h2 { font-size: var(--fs-lg); margin: 0 0 12px; padding: 0 var(--pad-page); }
  .scroller {
    display: flex;
    gap: var(--gap);
    overflow-x: auto;
    padding: 6px var(--pad-page) 10px;
    scroll-padding: 0 var(--pad-page);
    scrollbar-width: thin;
  }
</style>
