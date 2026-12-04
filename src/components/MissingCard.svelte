<script lang="ts">
  // A TMDB title. Not in the library: greyed out, tagged "Missing".
  // In the library (`libraryItemId`): shown like any other card.
  import { tmdbPoster } from "../lib/img";
  import { menu } from "../lib/menu.svelte";
  import { taste } from "../lib/taste.svelte";
  import { toast } from "../lib/toast.svelte";
  import type { TmdbItem } from "../lib/types";
  import { ui } from "../lib/ui.svelte";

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

<button
  class="card"
  class:owned
  data-focus-key="tmdb-{item.mediaType}-{item.tmdbId}"
  onclick={() => onactivate(item)}
  {oncontextmenu}
  title={owned ? item.title : `${item.title} (not in your library)`}
>
  <div class="art">
    {#if src}<img {src} alt="" loading="lazy" decoding="async" />{/if}
    {#if !owned}<span class="tag">Missing</span>{/if}
  </div>
  <div class="meta">
    <div class="title">{item.title}</div>
    <div class="sub dim">{[item.year, kind].filter(Boolean).join(" · ")}</div>
  </div>
</button>

<style>
  .card {
    width: var(--card-poster);
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 0;
    background: none;
    text-align: left;
    align-items: stretch;
    justify-content: flex-start;
    min-height: 0;
    flex: none;
  }
  .card:hover { background: none; }
  .art {
    position: relative;
    aspect-ratio: 2 / 3;
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--bg-raised);
    transition: transform var(--t-fast) ease-out;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    filter: grayscale(0.7) brightness(0.75);
    opacity: 0.6;
    transition: filter var(--t-fast), opacity var(--t-fast);
  }
  .card:hover img, .card:focus-visible img { filter: grayscale(0.3) brightness(0.9); opacity: 0.85; }
  .card:hover .art, .card:focus-visible .art { transform: scale(1.04); }
  .card:focus-visible { outline: none; }
  .card:focus-visible .art { outline: 3px solid var(--focus); outline-offset: 2px; }
  .tag { position: absolute; top: 8px; left: 8px; }
  .meta { min-width: 0; opacity: 0.65; }
  .owned img, .owned:hover img, .owned:focus-visible img { filter: none; opacity: 1; }
  .owned .meta { opacity: 1; }
  .title, .sub { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .title { font-size: var(--fs-sm); font-weight: 600; }
  .sub { font-size: var(--fs-xs); }
</style>
