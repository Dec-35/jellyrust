<script lang="ts">
  // The one card visual: artwork that grows as a whole on hover/focus, with a
  // title and subtitle under it.
  import type { Snippet } from "svelte";
  import type { Shape } from "../lib/img";

  let { shape = "poster", src, title, subtitle, tooltip, focusKey, muted = false, badges, onclick, oncontextmenu }: {
    shape?: Shape;
    src?: string | null;
    title: string;
    subtitle?: string;
    tooltip: string;
    focusKey: string;
    /** Greyed out (not in the library). */
    muted?: boolean;
    /** Overlays on the artwork. */
    badges?: Snippet;
    onclick: () => void;
    oncontextmenu?: (e: MouseEvent) => void;
  } = $props();
</script>

<button class="card {shape}" class:muted data-focus-key={focusKey} {onclick} {oncontextmenu} title={tooltip}>
  <div class="art">
    <!-- Offscreen skipping lives inside the artwork: on the card itself, its
         paint containment would crop the zoom and the focus ring. -->
    <div class="content">
      {#if src}
        <img {src} alt="" loading="lazy" decoding="async" />
      {:else}
        <span class="placeholder">{title}</span>
      {/if}
      {@render badges?.()}
    </div>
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
  }
  .card:hover { background: none; }
  .poster { width: var(--card-poster); }
  .landscape { width: var(--card-landscape); }

  .art {
    position: relative;
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--bg-raised);
    transition: transform var(--t-fast) ease-out;
  }
  .poster .art { aspect-ratio: 2 / 3; }
  .landscape .art { aspect-ratio: 16 / 9; }
  .card:hover .art, .card:focus-visible .art { transform: scale(1.04); }
  .card:focus-visible { outline: none; }
  .card:focus-visible .art { outline: 3px solid var(--focus); outline-offset: 2px; }
  :global(:root.tv) .card:focus-visible .art { outline-width: 4px; }

  .content { position: absolute; inset: 0; content-visibility: auto; }
  img { width: 100%; height: 100%; object-fit: cover; display: block; transition: filter var(--t-fast), opacity var(--t-fast); }
  .muted img { filter: grayscale(0.7) brightness(0.75); opacity: 0.6; }
  .muted:hover img, .muted:focus-visible img { filter: grayscale(0.3) brightness(0.9); opacity: 0.85; }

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
  .meta { min-width: 0; }
  .muted .meta { opacity: 0.65; }
  .title, .sub { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .title { font-size: var(--fs-sm); font-weight: 600; }
  .sub { font-size: var(--fs-xs); }
</style>
