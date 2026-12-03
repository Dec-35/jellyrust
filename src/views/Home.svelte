<script lang="ts">
  import Hero from "../components/Hero.svelte";
  import Row from "../components/Row.svelte";
  import { api, errorText } from "../lib/api";
  import { menu, type MenuAction } from "../lib/menu.svelte";
  import { toast } from "../lib/toast.svelte";
  import type { BaseItem, Home } from "../lib/types";
  import { data } from "../lib/ui.svelte";

  let { onplay, onopen }: {
    onplay: (item: BaseItem) => void;
    onopen: (item: BaseItem) => void;
  } = $props();

  let home = $state<Home | null>(null);
  let error = $state<string | null>(null);

  // Loads on mount and again whenever playback stops.
  $effect(() => {
    data.version;
    api.home().then((h) => ((home = h), (error = null)), (e) => (error = errorText(e)));
  });

  const label = (i: BaseItem) => (i.type === "Episode" && i.seriesName ? `${i.seriesName} – ${i.name}` : i.name);

  /** Run a library-changing action, then refresh the rows. */
  function act(fn: () => Promise<void>, done: string): () => Promise<void> {
    return async () => {
      try {
        await fn();
        toast.show(done, 2500);
        data.invalidate();
      } catch (e) {
        toast.show(errorText(e));
      }
    };
  }

  function common(i: BaseItem): MenuAction[] {
    const played = !!i.userData?.played;
    return [
      { label: "Play", run: () => onplay(i) },
      { label: "Open details", run: () => onopen(i) },
      played
        ? { label: "Mark as unwatched", run: act(() => api.markPlayed(i.id, false), `“${label(i)}” marked unwatched`) }
        : { label: "Mark as watched", run: act(() => api.markPlayed(i.id, true), `“${label(i)}” marked watched`) },
    ];
  }

  const resumeMenu = (i: BaseItem, x: number, y: number) =>
    menu.open(x, y, label(i), [
      ...common(i),
      {
        label: "Remove from Continue Watching",
        danger: true,
        run: act(() => api.resetProgress(i.id), `Removed “${label(i)}” (progress reset)`),
      },
    ]);

  const nextUpMenu = (i: BaseItem, x: number, y: number) =>
    menu.open(x, y, label(i), [
      ...common(i),
      ...(i.userData?.playbackPositionTicks
        ? [{ label: "Reset progress", danger: true, run: act(() => api.resetProgress(i.id), `Progress reset for “${label(i)}”`) }]
        : []),
      {
        label: "Hide from Next Up",
        danger: true,
        run: act(() => api.hideFromNextUp(i.id), `“${i.seriesName ?? i.name}” hidden until you watch further`),
      },
    ]);

  const latestMenu = (i: BaseItem, x: number, y: number) => menu.open(x, y, label(i), common(i));

  const hasArt = (i: BaseItem) => i.backdropImageTags.length > 0 || i.parentBackdropImageTags.length > 0;
  const hero = $derived(home ? (home.resume.find(hasArt) ?? home.nextUp.find(hasArt) ?? home.latest.find(hasArt)) : undefined);
</script>

{#if error}
  <p class="error pad">{error}</p>
{:else if !home}
  <p class="dim pad">Loading…</p>
{:else}
  {#if hero}<Hero item={hero} {onplay} {onopen} />{/if}
  <Row title="Continue Watching" items={home.resume} shape="landscape" onactivate={onplay} onmenu={resumeMenu} />
  <Row title="Next Up" items={home.nextUp} shape="landscape" onactivate={onplay} onmenu={nextUpMenu} />
  <Row title="Recently Added" items={home.latest} onactivate={onopen} onmenu={latestMenu} />
{/if}

<style>
  .pad { padding: 0 var(--pad-page); }
</style>
