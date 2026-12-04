<script lang="ts">
  // A TMDB title. Not in the library: greyed out, tagged "Missing".
  // In the library (`libraryItemId`): shown like any other card.
  import { tmdbPoster } from "../lib/img";
  import { menu } from "../lib/menu.svelte";
  import { taste } from "../lib/taste.svelte";
  import { toast } from "../lib/toast.svelte";
  import type { TmdbItem } from "../lib/types";
  import { ui } from "../lib/ui.svelte";
  import MediaCard from "./MediaCard.svelte";

  let { item, onactivate }: { item: TmdbItem; onactivate: (item: TmdbItem) => void } = $props();

  const src = $derived(tmdbPoster(item.poster, 160 * (ui.tv ? 1.3 : 1)));
  const kind = $derived(item.mediaType === "tv" ? "Show" : "Movie");
  const owned = $derived(!!item.libraryItemId);

  function oncontextmenu(e: MouseEvent) {
    e.preventDefault();
    menu.open(e.clientX, e.clientY, item.title, [
      { label: "Open", run: () => onactivate(item) },
      {
        label: "More like this",
        run: async () => {
          if (await taste.set(item.mediaType, item.tmdbId, item.title, "like"))
            toast.show(`You'll see more like “${item.title}”`, 2500);
        },
      },
      {
        label: "Not interested",
        danger: true,
        run: async () => {
          if (await taste.set(item.mediaType, item.tmdbId, item.title, "dislike"))
            toast.show(`“${item.title}” won't be suggested again`, 2500);
        },
      },
    ]);
  }
</script>

<MediaCard
  {src}
  title={item.title}
  subtitle={[item.year, kind].filter(Boolean).join(" · ")}
  tooltip={owned ? item.title : `${item.title} (not in your library)`}
  focusKey="tmdb-{item.mediaType}-{item.tmdbId}"
  muted={!owned}
  onclick={() => onactivate(item)}
  {oncontextmenu}
>
  {#snippet badges()}
    {#if !owned}<span class="tag">Missing</span>{/if}
  {/snippet}
</MediaCard>

<style>
  .tag { position: absolute; top: 8px; left: 8px; }
</style>
