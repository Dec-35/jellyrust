<script lang="ts">
  // Player controls' episode picker: opens on the playing episode's season,
  // with a level up to the list of seasons. Same popover as the track menus.
  import Check from "@lucide/svelte/icons/check";
  import ChevronLeft from "@lucide/svelte/icons/chevron-left";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import { api, errorText } from "../lib/api";
  import type { BaseItem } from "../lib/types";

  let {
    seriesId,
    seasonId,
    itemId,
    onpick,
  }: { seriesId: string; seasonId: string | null; itemId: string; onpick: (episodeId: string) => void } = $props();

  let seasons = $state<BaseItem[] | null>(null);
  // Season whose episodes are listed; null = the seasons level.
  let season = $state<BaseItem | null>(null);
  let episodes = $state<BaseItem[] | null>(null);
  let error = $state("");
  let list = $state<HTMLDivElement>();

  // Bring the playing episode into view once its season is listed.
  $effect(() => {
    if (!episodes || !list) return;
    // Scroll the list only (scrollIntoView would scroll the page behind too).
    queueMicrotask(() => {
      const row = list?.querySelector<HTMLElement>("[data-current]");
      if (list && row) list.scrollTop = row.offsetTop - (list.clientHeight - row.offsetHeight) / 2;
    });
  });

  $effect(() => {
    api.seasons(seriesId).then(
      (s) => {
        seasons = s;
        // Start on the playing episode's season (or the only one).
        const current = s.find((x) => x.id === seasonId) ?? (s.length === 1 ? s[0] : null);
        if (current) open(current);
      },
      (e) => (error = errorText(e)),
    );
  });

  function open(s: BaseItem) {
    season = s;
    episodes = null;
    api.episodes(seriesId, s.id).then(
      (e) => season?.id === s.id && (episodes = e),
      (e) => (error = errorText(e)),
    );
  }
</script>

<div class="player-menu" role="menu" bind:this={list}>
  {#if error}
    <div class="pm-note">{error}</div>
  {:else if season}
    <button class="pm-head" onclick={() => (season = null)} aria-label="All seasons" title="All seasons">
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
