<script lang="ts">
  import Check from "@lucide/svelte/icons/check";
  import { cardImage, type Shape } from "../lib/img";
  import { ui } from "../lib/ui.svelte";
  import MediaCard from "./MediaCard.svelte";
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

  function oncontextmenu(e: MouseEvent) {
    if (!onmenu) return;
    e.preventDefault();
    e.stopPropagation();
    onmenu(item, e.clientX, e.clientY);
  }
</script>

<MediaCard {shape} {src} {title} {subtitle} tooltip={item.name} focusKey={item.id}
  onclick={() => onactivate(item)} {oncontextmenu}>
  {#snippet badges()}
    {#if progress > 0 && progress < 100}
      <div class="progress"><div style:width="{progress}%"></div></div>
    {/if}
    {#if item.userData?.played}<span class="check" aria-label="Watched"><Check size={14} strokeWidth={3} /></span>{/if}
  {/snippet}
</MediaCard>

<style>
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
</style>
