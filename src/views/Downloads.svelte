<script lang="ts">
  // Radarr and Sonarr's queues, plus titles requested from the app that
  // haven't been grabbed yet or arrived recently. Polls while open: quickly
  // while something is downloading.
  import Ban from "@lucide/svelte/icons/ban";
  import Film from "@lucide/svelte/icons/film";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import Play from "@lucide/svelte/icons/play";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import Trash from "@lucide/svelte/icons/trash-2";
  import X from "@lucide/svelte/icons/x";
  import { onMount } from "svelte";
  import { api, errorText } from "../lib/api";
  import { tmdbPoster } from "../lib/img";
  import { nav } from "../lib/router.svelte";
  import { toast } from "../lib/toast.svelte";
  import type { Downloads, QueueItem, RequestView, TmdbItem } from "../lib/types";

  let { onopentmdb, onopenitem }: { onopentmdb: (item: TmdbItem) => void; onopenitem: (id: string) => void } = $props();

  const ACTIVE_MS = 3000;
  const IDLE_MS = 10_000;
  let data = $state<Downloads | null>(null);
  let error = $state<string | null>(null);
  /** Queue entry asking "remove how?" (first id). */
  let confirming = $state<number | null>(null);
  let busy = $state<string | null>(null);

  const active = () => !!data?.queue.some((q) => q.state === "downloading");

  async function load() {
    try {
      data = await api.downloads(active());
      error = null;
    } catch (e) {
      error = errorText(e);
    }
  }

  onMount(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let running = false;
    let alive = true;
    // One request at a time: the next is scheduled when the last has answered.
    async function poll() {
      if (running) return;
      running = true;
      clearTimeout(timer);
      if (document.visibilityState === "visible") await load();
      running = false;
      if (alive) timer = setTimeout(poll, active() ? ACTIVE_MS : IDLE_MS);
    }
    // Catch up at once when the window comes back.
    const onVisibility = () => document.visibilityState === "visible" && void poll();
    document.addEventListener("visibilitychange", onVisibility);
    void poll();
    return () => {
      alive = false;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  });

  const searching = $derived((data?.requests ?? []).filter((r) => r.state === "searching"));
  const arrived = $derived((data?.requests ?? []).filter((r) => r.state === "arrived"));
  const empty = $derived(!!data && !data.queue.length && !searching.length && !arrived.length);

  const STATE_LABEL: Record<QueueItem["state"], string> = {
    downloading: "Downloading",
    queued: "Queued",
    paused: "Paused",
    importing: "Importing",
    warning: "Needs attention",
    failed: "Failed",
  };
  const chipClass = (s: QueueItem["state"]) => (s === "failed" ? "err" : s === "warning" ? "warn" : "");

  /** "1.02:03:04" / "00:12:30" → "1 d 2 h left" / "13 min left". */
  function timeLeft(t?: string | null): string | null {
    const m = t?.match(/^(?:(\d+)\.)?(\d+):(\d+):(\d+)$/);
    if (!m) return null;
    const [d, h, min] = [Number(m[1] ?? 0), Number(m[2]), Number(m[3]) + (Number(m[4]) > 0 ? 1 : 0)];
    if (d) return `${d} d ${h} h left`;
    if (h) return `${h} h ${min} min left`;
    return `${Math.max(1, min)} min left`;
  }
  const size = (b: number) => (b >= 1e9 ? `${(b / 1e9).toFixed(1)} GB` : b > 0 ? `${Math.round(b / 1e6)} MB` : null);
  const rate = (b: number) => `${(b / 1e6).toFixed(1)} MB/s`;
  const ago = (secs: number) => {
    const d = Math.floor((Date.now() / 1000 - secs) / 86400);
    return d <= 0 ? "today" : d === 1 ? "yesterday" : `${d} days ago`;
  };

  function openQueue(q: QueueItem) {
    if (q.tmdbId) onopentmdb({ mediaType: q.mediaType, tmdbId: q.tmdbId, title: q.title, poster: q.poster ?? null } as TmdbItem);
  }
  function openRequest(r: RequestView) {
    if (r.itemId) onopenitem(r.itemId);
    else onopentmdb({ mediaType: r.mediaType, tmdbId: r.tmdbId, title: r.title, poster: r.poster ?? null } as TmdbItem);
  }

  async function run(key: string, f: () => Promise<void>, done: string) {
    busy = key;
    try {
      await f();
      toast.show(done, 2500);
      await load();
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      busy = null;
      confirming = null;
    }
  }
  const remove = (q: QueueItem, blocklist: boolean) =>
    run(
      `q${q.ids[0]}`,
      () => api.removeDownload(q.service, q.ids, blocklist),
      blocklist ? `Removed. ${q.service === "radarr" ? "Radarr" : "Sonarr"} is looking for another release.` : "Removed",
    );
  const searchAgain = (r: RequestView) =>
    run(`r${r.mediaType}${r.tmdbId}`, () => api.searchRequest(r.mediaType, r.arrId), `Searching again for “${r.title}”`);
  const forget = (r: RequestView) =>
    run(`f${r.mediaType}${r.tmdbId}`, () => api.forgetRequest(r.mediaType, r.tmdbId), `“${r.title}” removed from the list`);
</script>

{#snippet poster(file: string | null | undefined)}
  {@const src = tmdbPoster(file, 64)}
  <div class="thumb">
    {#if src}<img {src} alt="" loading="lazy" />{:else}<Film size={20} />{/if}
  </div>
{/snippet}

<div class="page">
  <h1>Downloads</h1>

  {#if error}<p class="error">{error}</p>{/if}
  {#if !data && !error}
    <div class="list">
      {#each [0, 1, 2] as i (i)}<div class="skeleton"></div>{/each}
    </div>
  {:else if data && !data.configured}
    <p class="dim">
      Connect Radarr or Sonarr in <button class="link" onclick={() => nav.root({ name: "settings" })}>Settings</button> to see
      downloads here.
    </p>
  {:else if data}
    {#each data.errors as e (e)}<p class="error small">{e}</p>{/each}

    {#if empty}
      <p class="dim">Nothing downloading. Approved requests and releases you pick show up here.</p>
    {/if}

    {#if data.queue.length}
      <section>
        <h2>In progress</h2>
        <ul class="list">
          {#each data.queue as q (`${q.service}-${q.ids[0]}`)}
            {@const left = timeLeft(q.timeLeft)}
            <li class="row">
              <button class="main" onclick={() => openQueue(q)} disabled={!q.tmdbId} data-focus-key="dl-{q.service}-{q.ids[0]}">
                {@render poster(q.poster)}
                <div class="info">
                  <div class="title">{q.title}</div>
                  {#if q.detail}<div class="dim small">{q.detail}</div>{/if}
                  <div class="status">
                    <span class="chip {chipClass(q.state)}">
                      {STATE_LABEL[q.state]}{q.state === "downloading" ? ` · ${Math.round(q.progress * 100)}%` : ""}
                    </span>
                    {#if q.speed != null && q.state === "downloading"}<span class="small speed">{rate(q.speed)}</span>{/if}
                    {#if left && q.state === "downloading"}<span class="dim small">{left}</span>{/if}
                  </div>
                  {#if q.state === "downloading" || q.state === "paused" || q.state === "queued"}
                    <div class="meter"><div style:width="{q.progress * 100}%"></div></div>
                  {/if}
                  {#if q.message}<div class="small" class:error={q.state === "failed"} class:warn={q.state === "warning"}>{q.message}</div>{/if}
                  <div class="dim tiny ellipsis" title={q.release}>
                    {[q.quality, size(q.size), q.client].filter(Boolean).join(" · ")}
                  </div>
                </div>
              </button>
              <div class="actions">
                {#if confirming === q.ids[0]}
                  <button onclick={() => remove(q, true)} disabled={busy !== null} title="Remove and ban this release, then search for another">
                    <Ban size={16} /> Find another
                  </button>
                  <button class="ghost danger" onclick={() => remove(q, false)} disabled={busy !== null}>
                    {#if busy === `q${q.ids[0]}`}<LoaderCircle class="spin" size={16} />{:else}<Trash size={16} />{/if} Remove
                  </button>
                  <button class="ghost" onclick={() => (confirming = null)}>Cancel</button>
                {:else}
                  <button class="icon-btn" onclick={() => (confirming = q.ids[0])} aria-label="Remove {q.title}" title="Remove">
                    <Trash size={18} />
                  </button>
                {/if}
              </div>
            </li>
          {/each}
        </ul>
      </section>
    {/if}

    {#if searching.length}
      <section>
        <h2>Requested</h2>
        <ul class="list">
          {#each searching as r (`${r.mediaType}-${r.tmdbId}`)}
            <li class="row">
              <button class="main" onclick={() => openRequest(r)} data-focus-key="rq-{r.mediaType}-{r.tmdbId}">
                {@render poster(r.poster)}
                <div class="info">
                  <div class="title">{r.title}</div>
                  <div class="dim small">{[r.year, r.mediaType === "tv" ? "Show" : "Movie", `requested ${ago(r.requestedAt)}`].filter(Boolean).join(" · ")}</div>
                  <div class="status"><span class="chip warn">Searching</span></div>
                </div>
              </button>
              <div class="actions">
                <button class="icon-btn" onclick={() => searchAgain(r)} disabled={busy !== null} aria-label="Search again for {r.title}" title="Search again">
                  {#if busy === `r${r.mediaType}${r.tmdbId}`}<LoaderCircle class="spin" size={18} />{:else}<RefreshCw size={18} />{/if}
                </button>
                <button class="icon-btn" onclick={() => forget(r)} disabled={busy !== null} aria-label="Remove {r.title} from the list" title="Remove from the list">
                  <X size={18} />
                </button>
              </div>
            </li>
          {/each}
        </ul>
      </section>
    {/if}

    {#if arrived.length}
      <section>
        <h2>Arrived</h2>
        <ul class="list">
          {#each arrived as r (`${r.mediaType}-${r.tmdbId}`)}
            <li class="row">
              <button class="main" onclick={() => openRequest(r)} data-focus-key="ar-{r.mediaType}-{r.tmdbId}">
                {@render poster(r.poster)}
                <div class="info">
                  <div class="title">{r.title}</div>
                  <div class="dim small">{[r.year, r.mediaType === "tv" ? "Show" : "Movie", r.arrivedAt ? `arrived ${ago(r.arrivedAt)}` : null].filter(Boolean).join(" · ")}</div>
                  <div class="status"><span class="chip ok">In your library</span></div>
                </div>
              </button>
              <div class="actions">
                {#if r.itemId}
                  <button class="primary" onclick={() => openRequest(r)}><Play size={16} fill="currentColor" /> Open</button>
                {/if}
                <button class="icon-btn" onclick={() => forget(r)} disabled={busy !== null} aria-label="Remove {r.title} from the list" title="Remove from the list">
                  <X size={18} />
                </button>
              </div>
            </li>
          {/each}
        </ul>
      </section>
    {/if}
  {/if}
</div>

<style>
  .page { padding: 0 var(--pad-page) var(--sp-6); max-width: 1000px; }
  h1 { font-size: var(--fs-xl); margin: 0 0 var(--sp-5); }
  h2 { font-size: var(--fs-lg); margin: 0 0 var(--sp-3); }
  section { margin-bottom: var(--sp-6); }
  .small { font-size: var(--fs-sm); }
  .tiny { font-size: var(--fs-xs); }
  .speed { font-variant-numeric: tabular-nums; }
  .warn { color: var(--warning); }
  .ellipsis { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: var(--sp-2); }
  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding-right: var(--sp-3);
    border-radius: var(--radius);
    background: var(--bg-raised);
  }
  .main {
    flex: 1;
    min-width: 0;
    justify-content: flex-start;
    align-items: flex-start;
    gap: var(--sp-4);
    padding: var(--sp-3);
    text-align: left;
    background: none;
  }
  .main:hover:not(:disabled) { background: var(--bg-hover); }
  .main:disabled { opacity: 1; cursor: default; }
  .thumb {
    flex: none;
    width: 56px;
    aspect-ratio: 2 / 3;
    border-radius: var(--radius-sm);
    overflow: hidden;
    background: var(--bg-hover);
    display: grid;
    place-items: center;
    color: var(--text-dim);
  }
  .thumb img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .info { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: var(--sp-1); }
  .title { font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .status { display: flex; align-items: center; gap: var(--sp-2); margin-top: 2px; }
  .meter { max-width: 420px; }
  .actions { display: flex; align-items: center; gap: var(--sp-2); flex: none; }
  .skeleton { height: 108px; }
  .link { display: inline; min-height: 0; background: none; padding: 0; color: var(--accent); text-decoration: underline; }
</style>
