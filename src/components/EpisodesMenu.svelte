<script lang="ts">
  // Player controls' episode picker: opens on the playing episode's season,
  // with a level up to the list of seasons. Same popover as the track menus.
  // Data comes from the background cache (see episodes.svelte.ts), so it's
  // usually there before the menu opens.
  import Check from "@lucide/svelte/icons/check";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import { episodeCache } from "../lib/episodes.svelte";
  import type { BaseItem } from "../lib/types";

  let {
    seriesId,
    seasonId,
    itemId,
    onpick,
  }: { seriesId: string; seasonId: string | null; itemId: string; onpick: (episodeId: string) => void } = $props();

  // Season whose episodes are listed; null = the seasons level.
  let openId = $state<string | null>(null);
  let list = $state<HTMLDivElement>();

  const seasons = $derived(episodeCache.seriesId === seriesId ? episodeCache.seasons : null);
  const season = $derived(seasons?.find((s) => s.id === openId) ?? null);
  const episodes = $derived(openId ? (episodeCache.episodes[openId] ?? null) : null);
  const error = $derived(episodeCache.error);

  // Start on the playing episode's season (or the only one).
  let started = false;
  $effect(() => {
    if (started) return;
    if (seasonId) {
      started = true;
      openId = seasonId;
    } else if (seasons) {
      started = true;
      if (seasons.length === 1) openId = seasons[0].id;
    }
  });
  // Not prefetched (yet): fetch what's shown.
  $effect(() => {
    if (episodeCache.seriesId !== seriesId) episodeCache.prefetch(seriesId, seasonId);
    else if (openId && !episodes) void episodeCache.load(seriesId, openId);
  });

  // Bring the playing episode into view once its season is listed.
  let scrolled = false;
  $effect(() => {
    if (scrolled || !episodes || !list) return;
    scrolled = true;
    // Scroll the list only (scrollIntoView would scroll the page behind too).
    queueMicrotask(() => {
      const row = list?.querySelector<HTMLElement>("[data-current]");
      if (list && row) list.scrollTop = row.offsetTop - (list.clientHeight - row.offsetHeight) / 2;
    });
  });

  function open(s: BaseItem) {
    openId = s.id;
  }
</script>

<div class="player-menu" role="menu" bind:this={list}>
  {#if error && !seasons}
    <div class="pm-note">{error}</div>
  {:else if openId && !season && !seasons}
    <div class="pm-note">Loading…</div>
  {:else if season}
    <button class="pm-head" onclick={() => (openId = null)} aria-label="All seasons" title="All seasons">
      <ChevronLeft size={18} />
      <span class="pm-label">{season.name}</span>
      {#if episodes}<span class="pm-meta">{episodes.length} episodes</span>{/if}
    </button>
    {#if episodes === null}
      <div class="pm-note">Loading…</div>
    {:else}
      {#each episodes as e (e.id)}
        {@const current = e.id === itemId}
        <button
          role="menuitemradio"
          aria-checked={current}
          class:current
          data-current={current || undefined}
          onclick={() => !current && onpick(e.id)}
        >
          <span class="pm-num">{e.indexNumber ?? ""}</span>
          <span class="pm-label">{e.name}</span>
          {#if current}
            <span class="pm-meta playing">Playing</span>
          {:else if e.userData?.played}
            <span class="pm-meta" title="Watched"><Check size={16} /></span>
          {/if}
        </button>
      {/each}
    {/if}
  {:else}
    <div class="pm-head">Seasons</div>
    {#if seasons === null}
      <div class="pm-note">Loading…</div>
    {:else}
      {#each seasons as s (s.id)}
        <button role="menuitem" class:current={s.id === seasonId} onclick={() => open(s)}>
          <span class="pm-label">{s.name}</span>
          {#if s.id === seasonId}<span class="pm-meta playing">Playing</span>{/if}
          <span class="pm-meta"><ChevronRight size={18} /></span>
        </button>
      {/each}
    {/if}
  {/if}
</div>

<style>
  .player-menu {
    width: 400px;
  }
  .pm-meta {
    display: inline-flex;
    align-items: center;
  }
  .playing {
    color: var(--accent);
    font-weight: 600;
  }
</style>
