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

  const number = (e: BaseItem) => (e.indexNumber != null ? `${e.indexNumber}. ` : "");
</script>

<div class="popup" role="menu">
  {#if error}
    <div class="note">{error}</div>
  {:else if season}
    <button class="head back" onclick={() => (season = null)} aria-label="All seasons">
      <ChevronLeft size={16} />
      {season.name}
    </button>
    {#if episodes === null}
      <div class="note">Loading…</div>
    {:else}
      {#each episodes as e (e.id)}
        <button role="menuitemradio" aria-checked={e.id === itemId} onclick={() => onpick(e.id)}>
          <span class="mark">{#if e.id === itemId}<Check size={16} />{/if}</span>
          <span class="name">{number(e)}{e.name}</span>
          {#if e.userData?.played}<span class="dim small">Watched</span>{/if}
        </button>
      {/each}
    {/if}
  {:else}
    <div class="head">Seasons</div>
    {#if seasons === null}
      <div class="note">Loading…</div>
    {:else}
      {#each seasons as s (s.id)}
        <button role="menuitem" onclick={() => open(s)}>
          <span class="mark">{#if s.id === seasonId}<Check size={16} />{/if}</span>
          <span class="name">{s.name}</span>
          <ChevronRight size={16} />
        </button>
      {/each}
    {/if}
  {/if}
</div>

<style>
  /* The design system's popover, opening upwards (as the track menus). */
  .popup {
    position: absolute;
    right: 0;
    bottom: calc(100% + 8px);
    z-index: var(--z-menu);
    width: 340px;
    max-height: 60vh;
    overflow-y: auto;
    padding: 6px;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
  }
  .head {
    padding: 6px 10px 8px;
    font-size: var(--fs-sm);
    font-weight: 600;
    color: var(--text-dim);
  }
  .note {
    padding: 9px 10px;
    font-size: var(--fs-sm);
    color: var(--text-dim);
  }
  .popup button {
    justify-content: flex-start;
    gap: 10px;
    min-height: 0;
    padding: 9px 10px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    text-align: left;
  }
  .popup button:hover {
    background: var(--bg-hover);
  }
  .popup button.back {
    gap: 6px;
    color: var(--text-dim);
  }
  .popup button.back:hover {
    color: var(--text);
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mark {
    display: inline-flex;
    flex: none;
    width: 16px;
    color: var(--accent);
  }
</style>
