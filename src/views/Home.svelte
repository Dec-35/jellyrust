<script lang="ts">
  import Hero from "../components/Hero.svelte";
  import MissingRow from "../components/MissingRow.svelte";
  import Row from "../components/Row.svelte";
  import { api, errorText } from "../lib/api";
  import { menu, type MenuAction } from "../lib/menu.svelte";
  import { savedThenFresh } from "../lib/snapshot";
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
    savedThenFresh("recommendations", api.recommendations(), (r) => (recs = r)).catch((e) =>
      console.warn("recommendations:", e),
    );
  });

  // TMDB trending, today or this week (choice remembered).
  type Window = "day" | "week";
  let trendWindow = $state<Window>(localStorage.getItem("trendingWindow") === "week" ? "week" : "day");
  let trending = $state<TmdbItem[]>([]);
  let trendingLoaded = $state(false);
  $effect(() => {
    const w = trendWindow;
    localStorage.setItem("trendingWindow", w);
    savedThenFresh(`trending-${w}`, api.trending(w), (t) => {
      if (trendWindow === w) (trending = t), (trendingLoaded = true);
    }).catch((e) => console.warn("trending:", e));
  });

  let home = $state<Home | null>(null);
  let error = $state<string | null>(null);
  /** The server didn't answer but saved rows are on screen. */
  let offline = $state(false);

  // Loads on mount (saved copy first) and again whenever playback stops.
  let first = true;
  $effect(() => {
    data.version;
    const fresh = api.home();
    const apply = (h: Home) => ((home = h), (error = null));
    (first ? savedThenFresh("home", fresh, apply, (s) => (offline = s)) : fresh.then(apply)).then(
      () => (offline = false),
      (e) => {
        if (home) offline = true;
        else error = errorText(e);
      },
    );
    first = false;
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
        label: "Remove from Next up",
        danger: true,
        run: act(async () => {
          // Clears the resume point (in-progress items); episodes are also
          // hidden until you watch further in that show.
          if (i.userData?.playbackPositionTicks) await api.resetProgress(i.id);
          if (i.type === "Episode") await api.hideFromNextUp(i.id);
        }, `Removed “${label(i)}” from Next up`),
      },
    ]);

  const latestMenu = (i: BaseItem, x: number, y: number) => menu.open(x, y, label(i), common(i));

  const hasArt = (i: BaseItem) => i.backdropImageTags.length > 0 || i.parentBackdropImageTags.length > 0;
  const hero = $derived(home ? (home.nextUp.find(hasArt) ?? home.latest.find(hasArt)) : undefined);
</script>

{#if error}
  <p class="error pad">{error}</p>
{:else if !home}
  <div class="pad loading">
    <div class="skeleton hero-sk"></div>
    <div class="cards">{#each [0, 1, 2, 3, 4] as i (i)}<div class="skeleton card-sk"></div>{/each}</div>
  </div>
{:else}
  {#if offline}
    <p class="chip warn offline">Can't reach the server. Showing what was here last time.</p>
  {/if}
  {#if hero}<Hero item={hero} {onplay} {onopen} />{/if}
  <div class="rows">
  <Row arrows title="Next up" items={home.nextUp} shape="landscape" onactivate={onplay} onmenu={nextUpMenu} />
  <Row arrows title="Recently added" items={home.latest} onactivate={onopen} onmenu={latestMenu} />
  {#snippet windowToggle()}
    <div class="toggle sm" role="group" aria-label="Popular period">
      {#each [["day", "Today"], ["week", "This week"]] as [w, label] (w)}
        <button class:active={trendWindow === w} aria-pressed={trendWindow === w} onclick={() => (trendWindow = w as Window)}>
          {label}
        </button>
      {/each}
    </div>
  {/snippet}
  {#each recs.slice(0, 1) as row (row.title)}
    <MissingRow arrows title={row.title} items={row.items} onactivate={onopentmdb} />
  {/each}
  {#if trendingLoaded}
    <MissingRow arrows title="Popular" items={trending} onactivate={onopentmdb} actions={windowToggle} always />
  {/if}
  {#each recs.slice(1) as row (row.title)}
    <MissingRow arrows title={row.title} items={row.items} onactivate={onopentmdb} />
  {/each}
  </div>
{/if}

<style>
  .loading { display: flex; flex-direction: column; gap: var(--sp-6); }
  .hero-sk { height: min(52vh, 520px); }
  .cards { display: flex; gap: var(--gap); overflow: hidden; }
  .card-sk { flex: none; width: var(--card-landscape); aspect-ratio: 16 / 9; }
  .offline { margin: 0 var(--pad-page) var(--sp-3); }
  .pad { padding: 0 var(--pad-page); }
  .rows :global(section) { margin-bottom: var(--sp-7); }
  .rows :global(.scroller) { scrollbar-width: none; }
  .rows :global(.scroller::-webkit-scrollbar) { display: none; }
</style>
