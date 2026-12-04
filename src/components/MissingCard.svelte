<script lang="ts">
  // A TMDB title. Not in the library: greyed out, tagged "Missing".
  // In the library (`libraryItemId`): shown like any other card.
  import { tmdbPoster } from "../lib/img";
  import type { TmdbItem } from "../lib/types";
  import { ui } from "../lib/ui.svelte";

  let { item, onactivate }: { item: TmdbItem; onactivate: (item: TmdbItem) => void } = $props();

  const src = $derived(tmdbPoster(item.poster, 160 * (ui.tv ? 1.3 : 1)));
  const kind = $derived(item.mediaType === "tv" ? "Show" : "Movie");
  const owned = $derived(!!item.libraryItemId);
</script>

<button
  class="card"
  class:owned
  data-focus-key="tmdb-{item.mediaType}-{item.tmdbId}"
  onclick={() => onactivate(item)}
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
    flex: none;
  }
  .card:hover { background: none; }
  .art {
    position: relative;
    aspect-ratio: 2 / 3;
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--bg-raised);
    transition: transform 120ms ease-out;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    filter: grayscale(0.7) brightness(0.75);
    opacity: 0.6;
    transition: filter 150ms, opacity 150ms;
  }
  .card:hover img, .card:focus-visible img { filter: grayscale(0.3) brightness(0.9); opacity: 0.85; }
  .card:hover .art, .card:focus-visible .art { transform: scale(1.04); }
  .card:focus-visible { outline: none; }
  .card:focus-visible .art { outline: 3px solid var(--focus); outline-offset: 2px; }
  .tag {
    position: absolute;
    top: 8px;
    left: 8px;
    padding: 2px 8px;
    border-radius: 999px;
    background: #000b;
    border: 1px solid #ffffff30;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.02em;
    color: var(--text);
  }
  .meta { min-width: 0; opacity: 0.65; }
  .owned img, .owned:hover img, .owned:focus-visible img { filter: none; opacity: 1; }
  .owned .meta { opacity: 1; }
  .title, .sub { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .title { font-size: var(--fs-sm); font-weight: 600; }
  .sub { font-size: 12px; }
</style>
