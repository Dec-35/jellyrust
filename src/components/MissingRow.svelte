<script lang="ts">
  // Horizontal row of TMDB titles the library doesn't have.
  import type { Snippet } from "svelte";
  import Carousel from "./Carousel.svelte";
  import MissingCard from "./MissingCard.svelte";
  import { taste } from "../lib/taste.svelte";
  import type { TmdbItem } from "../lib/types";

  let { title, items, onactivate, actions, always = false, arrows = false }: {
    title: string;
    items: TmdbItem[];
    onactivate: (item: TmdbItem) => void;
    /** Controls on the right of the title. */
    actions?: Snippet;
    /** Render even while empty (e.g. while switching a toggle). */
    always?: boolean;
    /** Hover chevrons that scroll the list. */
    arrows?: boolean;
  } = $props();

  const shown = $derived(items.filter((i) => !taste.isHidden(i)));
</script>

{#if shown.length || always}
  <section>
    <div class="head">
      <h2>{title}</h2>
      {#if actions}{@render actions()}{/if}
    </div>
    <Carousel enabled={arrows}>
      <div class="scroller">
        {#each shown as item (`${item.mediaType}-${item.tmdbId}`)}
          <MissingCard {item} {onactivate} />
        {/each}
      </div>
    </Carousel>
  </section>
{/if}

<style>
  section { margin-bottom: var(--sp-6); }
  .head { display: flex; align-items: center; justify-content: space-between; gap: var(--sp-4); padding: 0 var(--pad-page); margin: 0 0 var(--sp-3); }
  h2 { font-size: var(--fs-lg); margin: 0; }
  .scroller:empty { min-height: calc(var(--card-poster) * 1.5 + 50px); }
  .scroller {
    display: flex;
    gap: var(--gap);
    overflow-x: auto;
    padding: var(--focus-room) var(--pad-page);
    margin: calc(6px - var(--focus-room)) 0 calc(10px - var(--focus-room));
    scroll-padding: 0 var(--pad-page);
    scrollbar-width: thin;
  }
</style>
