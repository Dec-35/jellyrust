<script lang="ts">
  import Hero from "../components/Hero.svelte";
  import MissingRow from "../components/MissingRow.svelte";
  import Row from "../components/Row.svelte";
  import { api, errorText } from "../lib/api";
  import { menu, type MenuAction } from "../lib/menu.svelte";
  import { toast } from "../lib/toast.svelte";
  import type { BaseItem, Home, RecRow, TmdbItem } from "../lib/types";
  import { data } from "../lib/ui.svelte";

  let { onplay, onopen, onopentmdb }: {
    onplay: (item: BaseItem) => void;
    onopen: (item: BaseItem) => void;
    onopentmdb: (item: TmdbItem) => void;
  } = $props();

  // TMDB recommendations (cached server-side for hours; empty without a key).
  let recs = $state<RecRow[]>([]);
  $effect(() => {
    api.recommendations().then((r) => (recs = r), (e) => console.warn("recommendations:", e));
  });

  // TMDB trending, today or this week (choice remembered).
  type Window = "day" | "week";
  let trendWindow = $state<Window>(localStorage.getItem("trendingWindow") === "week" ? "week" : "day");
  let trending = $state<TmdbItem[]>([]);
  let trendingLoaded = $state(false);
  $effect(() => {
    const w = trendWindow;
    localStorage.setItem("trendingWindow", w);
    api.trending(w).then(
      (t) => trendWindow === w && ((trending = t), (trendingLoaded = true)),
      (e) => console.warn("trending:", e),
    );
  });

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

  const nextUpMenu = (i: BaseItem, x: number, y: number) =>
    menu.open(x, y, label(i), [
      ...common(i),
      {
        label: "Remove from Next Up",
        danger: true,
        run: act(async () => {
          // Clears the resume point (in-progress items); episodes are also
          // hidden until you watch further in that show.
          if (i.userData?.playbackPositionTicks) await api.resetProgress(i.id);
          if (i.type === "Episode") await api.hideFromNextUp(i.id);
        }, `Removed “${label(i)}” from Next Up`),
      },
    ]);

  const latestMenu = (i: BaseItem, x: number, y: number) => menu.open(x, y, label(i), common(i));

  const hasArt = (i: BaseItem) => i.backdropImageTags.length > 0 || i.parentBackdropImageTags.length > 0;
  const hero = $derived(home ? (home.nextUp.find(hasArt) ?? home.latest.find(hasArt)) : undefined);
</script>

{#if error}
  <p class="error pad">{error}</p>
{:else if !home}
  <p class="dim pad">Loading…</p>
{:else}
  {#if hero}<Hero item={hero} {onplay} {onopen} />{/if}
  <Row title="Next Up" items={home.nextUp} shape="landscape" onactivate={onplay} onmenu={nextUpMenu} />
  <Row title="Recently Added" items={home.latest} onactivate={onopen} onmenu={latestMenu} />
  {#snippet windowToggle()}
    <div class="toggle" role="group" aria-label="Popular period">
      {#each [["day", "Today"], ["week", "This week"]] as [w, label] (w)}
        <button class:active={trendWindow === w} aria-pressed={trendWindow === w} onclick={() => (trendWindow = w as Window)}>
          {label}
        </button>
      {/each}
    </div>
  {/snippet}
  {#each recs.slice(0, 1) as row (row.title)}
    <MissingRow title={row.title} items={row.items} onactivate={onopentmdb} />
  {/each}
  {#if trendingLoaded}
    <MissingRow title="Popular" items={trending} onactivate={onopentmdb} actions={windowToggle} always />
  {/if}
  {#each recs.slice(1) as row (row.title)}
    <MissingRow title={row.title} items={row.items} onactivate={onopentmdb} />
  {/each}
{/if}

<style>
  .pad { padding: 0 var(--pad-page); }
  .toggle { display: inline-flex; padding: 3px; gap: 2px; border-radius: 999px; background: var(--bg-raised); border: 1px solid var(--bg-hover); }
  .toggle button { padding: 5px 14px; border-radius: 999px; background: none; font-size: var(--fs-sm); color: var(--text-dim); font-weight: 600; }
  .toggle button:hover { color: var(--text); }
  .toggle button.active { background: var(--bg-hover); color: var(--text); }
</style>
