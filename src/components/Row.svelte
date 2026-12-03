<script lang="ts">
  import Card from "./Card.svelte";
  import type { Shape } from "../lib/img";
  import type { BaseItem } from "../lib/types";

  let { title, items, shape = "poster", onactivate, onmenu }: {
    title: string;
    items: BaseItem[];
    shape?: Shape;
    onactivate: (item: BaseItem) => void;
    onmenu?: (item: BaseItem, x: number, y: number) => void;
  } = $props();
</script>

{#if items.length}
  <section>
    <h2>{title}</h2>
    <div class="scroller">
      {#each items as item (item.id)}
        <Card {item} {shape} {onactivate} {onmenu} />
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
