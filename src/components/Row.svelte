<script lang="ts">
  import { taste } from "../lib/taste.svelte";
  import Card from "./Card.svelte";
  import Carousel from "./Carousel.svelte";
  import MissingCard from "./MissingCard.svelte";
  import type { Shape } from "../lib/img";
  import type { BaseItem, TmdbItem } from "../lib/types";

  let { title, items, shape = "poster", onactivate, onmenu, missing = [], onmissing, arrows = false }: {
    title: string;
    items: BaseItem[];
    shape?: Shape;
    onactivate: (item: BaseItem) => void;
    onmenu?: (item: BaseItem, x: number, y: number) => void;
    /** TMDB titles not in the library, shown after `items` (posters only). */
    missing?: TmdbItem[];
    onmissing?: (item: TmdbItem) => void;
    /** Hover chevrons that scroll the list. */
    arrows?: boolean;
  } = $props();
</script>

{#if items.length || (missing.length && onmissing)}
  <section>
    <h2>{title}</h2>
    <Carousel enabled={arrows}>
      <div class="scroller">
        {#each items as item (item.id)}
          <Card {item} {shape} {onactivate} {onmenu} />
        {/each}
        {#if onmissing}
          {#each missing.filter((m) => !taste.isHidden(m)) as m (`${m.mediaType}-${m.tmdbId}`)}
            <MissingCard item={m} onactivate={onmissing} />
          {/each}
        {/if}
      </div>
    </Carousel>
  </section>
{/if}

<style>
  section { margin-bottom: var(--sp-6); }
  h2 { font-size: var(--fs-lg); margin: 0 0 var(--sp-3); padding: 0 var(--pad-page); }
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
