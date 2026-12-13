<script lang="ts">
  // Hover chevrons over a horizontal list, which never shows a scrollbar.
  // Mouse only: keyboard and gamepad already scroll the list by moving focus.
  import type { Snippet } from "svelte";

  let { enabled = true, children }: { enabled?: boolean; children: Snippet } = $props();

  let root = $state<HTMLDivElement>();
  let canLeft = $state(false);
  let canRight = $state(false);

  const list = () => root?.firstElementChild as HTMLElement | null | undefined;

  function update() {
    const el = list();
    if (!el) return;
    canLeft = el.scrollLeft > 1;
    canRight = el.scrollLeft < el.scrollWidth - el.clientWidth - 1;
  }

  function page(direction: -1 | 1) {
    const el = list();
    el?.scrollBy({ left: direction * el.clientWidth * 0.8, behavior: "smooth" });
  }

  $effect(() => {
    const el = list();
    if (!enabled || !el) return;
    const resize = new ResizeObserver(update);
    resize.observe(el);
    const mutation = new MutationObserver(update);
    mutation.observe(el, { childList: true });
    el.addEventListener("scroll", update, { passive: true });
    update();
    return () => {
      resize.disconnect();
      mutation.disconnect();
      el.removeEventListener("scroll", update);
    };
  });
</script>

<div class="carousel" class:enabled bind:this={root}>
  {@render children()}
  {#if enabled}
    {#each [[-1, "left", canLeft, "m15 18-6-6 6-6"], [1, "right", canRight, "m9 18 6-6-6-6"]] as const as [direction, side, shown, path] (side)}
      {#if shown}
        <button class="arrow {side}" tabindex="-1" data-nofocus aria-label="Scroll {side}" onclick={() => page(direction)}>
          <svg viewBox="0 0 24 24" aria-hidden="true"><path d={path} /></svg>
        </button>
      {/if}
    {/each}
  {/if}
</div>

<style>
  .carousel { position: relative; }
  .carousel > :global(:first-child) { scrollbar-width: none; }
  .carousel > :global(:first-child::-webkit-scrollbar) { display: none; }
  button.arrow {
    position: absolute;
    top: 0;
    bottom: 0;
    z-index: 1;
    width: 72px;
    padding: 0;
    border-radius: 0;
    color: var(--text);
    opacity: 0;
    visibility: hidden;
    transition: opacity var(--t-med), visibility var(--t-med);
  }
  button.left { left: 0; background: linear-gradient(to right, #000, transparent); }
  button.right { right: 0; background: linear-gradient(to left, #000, transparent); }
  .carousel:hover button.arrow { opacity: 1; visibility: visible; }
  svg {
    width: 32px;
    height: 32px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2.5;
    stroke-linecap: round;
    stroke-linejoin: round;
    transition: transform var(--t-fast);
  }
  button.arrow:hover svg { transform: scale(1.25); }
</style>
