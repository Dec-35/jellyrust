<script lang="ts">
  import Play from "@lucide/svelte/icons/play";
  import Trailer from "./Trailer.svelte";
  import { api } from "../lib/api";
  import { clock, episodeCode, resumeTicks, runtime, years } from "../lib/format";
  import { backdropImage, logoImage } from "../lib/img";
  import type { BaseItem } from "../lib/types";

  let { item, onplay, onopen }: {
    item: BaseItem;
    onplay: (item: BaseItem) => void;
    onopen: (item: BaseItem) => void;
  } = $props();

  const backdrop = $derived(backdropImage(item, 1920));
  const logo = $derived(logoImage(item, 600));
  const pos = $derived(resumeTicks(item));
  // The trailer (the show's, for an episode) fades in over the banner once
  // it's downloaded, as on the details page.
  let trailerShowing = $state(false);
  const heading = $derived(item.type === "Episode" ? (item.seriesName ?? item.name) : item.name);
</script>

<section class="hero">
  {#if backdrop}<img class="bg" class:faded={trailerShowing} src={backdrop} alt="" />{/if}
  {#if item.type === "Movie" || item.type === "Series" || item.type === "Episode"}
    {#key item.id}<Trailer load={() => api.prepareTrailer(item.id)} bind:showing={trailerShowing} />{/key}
  {/if}
  <div class="content">
    {#if logo}<img class="logo" src={logo} alt={heading} />{:else}<h1>{heading}</h1>{/if}
    <p class="meta dim">
      {#if item.type === "Episode"}{episodeCode(item)} · {item.name} · {/if}
      {years(item)}{#if item.runTimeTicks} · {runtime(item.runTimeTicks)}{/if}
    </p>
    {#if item.overview}<p class="overview">{item.overview}</p>{/if}
    <div class="actions">
      <button class="primary" data-autofocus onclick={() => onplay(item)}>
        <Play size={18} fill="currentColor" /> {pos > 0 ? `Resume ${clock(pos)}` : "Play"}
      </button>
      <button onclick={() => onopen(item)}>More info</button>
    </div>
  </div>
</section>

<style>
  .hero {
    position: relative;
    min-height: min(62vh, 640px);
    margin: calc(-1 * var(--header-h) - 20px) 0 24px;
    padding: calc(var(--header-h) + 40px) var(--pad-page) 40px;
    display: flex;
    align-items: flex-end;
    overflow: hidden;
  }
  .bg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center 20%;
    mask-image: linear-gradient(to bottom, #000 55%, transparent), linear-gradient(to right, #000 40%, transparent);
    mask-composite: intersect;
    opacity: 0.85;
    transition: opacity 0.8s ease;
  }
  .bg.faded { opacity: 0; }
  .content { position: relative; max-width: 640px; display: flex; flex-direction: column; gap: 12px; }
  .logo { max-width: min(460px, 70vw); max-height: 160px; object-fit: contain; object-position: left bottom; }
  h1 { font-size: var(--fs-hero); line-height: 1.05; margin: 0; }
  .meta { margin: 0; }
  .overview {
    margin: 0;
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
    text-shadow: 0 1px 8px #000;
  }
  .actions { display: flex; gap: 10px; margin-top: 6px; }
</style>
