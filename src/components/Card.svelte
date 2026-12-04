<script lang="ts">
  import Check from "@lucide/svelte/icons/check";
  import { cardImage, type Shape } from "../lib/img";
  import { ui } from "../lib/ui.svelte";
  import { episodeCode, years } from "../lib/format";
  import type { BaseItem } from "../lib/types";

  let { item, shape = "poster", onactivate, onmenu }: {
    item: BaseItem;
    shape?: Shape;
    onactivate: (item: BaseItem) => void;
    onmenu?: (item: BaseItem, x: number, y: number) => void;
  } = $props();

  const width = $derived((shape === "poster" ? 160 : 280) * (ui.tv ? 1.3 : 1));
  const src = $derived(cardImage(item, shape, width));
  const progress = $derived(item.userData?.playedPercentage ?? 0);
  const title = $derived(item.type === "Episode" && item.seriesName ? item.seriesName : item.name);
  const subtitle = $derived(
    item.type === "Episode"
      ? `${episodeCode(item)} ${item.name}`
      : years(item),
  );
</script>

<button class="card {shape}" data-focus-key={item.id} onclick={() => onactivate(item)}
  oncontextmenu={(e) => {
    if (!onmenu) return;
    e.preventDefault();
    e.stopPropagation();
    onmenu(item, e.clientX, e.clientY);
  }}
  title={item.name}>
  <div class="art">
    {#if src}
      <img {src} alt="" loading="lazy" decoding="async" />
    {:else}
      <span class="placeholder">{item.name}</span>
    {/if}
    {#if progress > 0 && progress < 100}
      <div class="progress"><div style:width="{progress}%"></div></div>
    {/if}
    {#if item.userData?.played}<span class="check" aria-label="Watched"><Check size={14} strokeWidth={3} /></span>{/if}
  </div>
  <div class="meta">
    <div class="title">{title}</div>
    {#if subtitle}<div class="sub dim">{subtitle}</div>{/if}
  </div>
</button>

<style>
  .card {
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
    content-visibility: auto;
    contain-intrinsic-size: auto 280px;
  }
  .card:hover { background: none; }
  .poster { width: var(--card-poster); }
  .landscape { width: var(--card-landscape); }

  .art {
    position: relative;
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--bg-raised);
    transition: transform 120ms ease-out;
  }
  .poster .art { aspect-ratio: 2 / 3; }
  .landscape .art { aspect-ratio: 16 / 9; }
  .card:hover .art, .card:focus-visible .art { transform: scale(1.04); }
  .card:focus-visible { outline: none; }
  .card:focus-visible .art { outline: 3px solid var(--focus); outline-offset: 2px; }

  img { width: 100%; height: 100%; object-fit: cover; display: block; }

  .placeholder {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    padding: 8px;
    text-align: center;
    color: var(--text-dim);
    font-size: var(--fs-sm);
  }
  .progress { position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: var(--scrim); }
  .progress div { height: 100%; background: var(--accent); }
  .check {
    position: absolute;
    top: 8px;
    right: 8px;
    background: var(--accent-strong);
    border-radius: var(--radius-pill);
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
    font-size: var(--fs-xs);
  }
  .meta { min-width: 0; }
  .title, .sub { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .title { font-size: var(--fs-sm); font-weight: 600; }
  .sub { font-size: var(--fs-xs); }
</style>
