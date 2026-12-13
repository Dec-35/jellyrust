<script lang="ts">
  // The user's own requests in Seerr, newest first.
  import Film from "@lucide/svelte/icons/film";
  import Play from "@lucide/svelte/icons/play";
  import X from "@lucide/svelte/icons/x";
  import { onMount } from "svelte";
  import { api, errorText } from "../lib/api";
  import { tmdbPoster } from "../lib/img";
  import { toast } from "../lib/toast.svelte";
  import type { MyRequest, TmdbItem } from "../lib/types";

  let { onopentmdb, onopenitem }: { onopentmdb: (item: TmdbItem) => void; onopenitem: (id: string) => void } = $props();

  let requests = $state<MyRequest[] | null>(null);
  let error = $state<string | null>(null);
  let busy = $state<number | null>(null);

  const LABEL: Record<MyRequest["state"], string> = {
    pending: "Waiting for approval",
    approved: "Approved",
    partial: "Partly in your library",
    available: "In your library",
    declined: "Declined",
    failed: "Failed",
  };

  async function load() {
    try {
      requests = await api.myRequests();
      error = null;
    } catch (e) {
      error = errorText(e);
    }
  }

  onMount(() => {
    void load();
    const timer = setInterval(() => document.visibilityState === "visible" && void load(), 30_000);
    return () => clearInterval(timer);
  });

  function open(r: MyRequest) {
    if (r.itemId) onopenitem(r.itemId);
    else onopentmdb({ mediaType: r.mediaType, tmdbId: r.tmdbId, title: r.title, poster: r.poster ?? null } as TmdbItem);
  }

  async function cancel(r: MyRequest) {
    busy = r.id;
    try {
      await api.cancelRequest(r.id);
      toast.show(`Request for “${r.title}” cancelled`, 2500);
      await load();
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      busy = null;
    }
  }

  const detail = (r: MyRequest) =>
    [
      r.year,
      r.mediaType === "tv" ? "Show" : "Movie",
      r.seasons.length ? `Season ${r.seasons.join(", ")}` : null,
      r.createdAt ? `requested ${new Date(r.createdAt).toLocaleDateString()}` : null,
    ]
      .filter(Boolean)
      .join(" · ");
</script>

<div class="page">
  <h1>My requests</h1>

  {#if error}<p class="error">{error}</p>{/if}
  {#if !requests && !error}
    <ul class="list">
      {#each [0, 1, 2] as i (i)}<li class="skeleton"></li>{/each}
    </ul>
  {:else if requests && !requests.length}
    <p class="dim">Nothing requested yet. Search for a title you're missing and press Request.</p>
  {:else if requests}
    <ul class="list">
      {#each requests as r (r.id)}
        {@const src = tmdbPoster(r.poster, 64)}
        <li class="row">
          <button class="main" onclick={() => open(r)} data-focus-key="mr-{r.id}">
            <div class="thumb">
              {#if src}<img {src} alt="" loading="lazy" />{:else}<Film size={20} />{/if}
            </div>
            <div class="info">
              <div class="title">{r.title}</div>
              <div class="dim small">{detail(r)}</div>
              <div>
                <span
                  class="chip"
                  class:ok={r.state === "available"}
                  class:warn={r.state === "pending"}
                  class:err={r.state === "declined" || r.state === "failed"}
                >
                  {LABEL[r.state]}{r.progress != null ? ` · ${Math.round(r.progress * 100)}%` : ""}
                </span>
              </div>
              {#if r.progress != null}<div class="meter"><div style:width="{r.progress * 100}%"></div></div>{/if}
            </div>
          </button>
          <div class="actions">
            {#if r.state === "pending"}
              <button class="ghost" onclick={() => cancel(r)} disabled={busy !== null}><X size={16} /> Cancel request</button>
            {:else if r.itemId}
              <button class="primary" onclick={() => open(r)}><Play size={16} fill="currentColor" /> Open</button>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .page { padding: 0 var(--pad-page); max-width: 900px; margin: 0 auto; }
  h1 { margin: 0 0 var(--sp-5); }
  .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: var(--sp-2); }
  .skeleton { height: 92px; }
  .row { display: flex; align-items: center; gap: var(--sp-3); }
  .main { flex: 1; min-width: 0; display: flex; align-items: center; gap: var(--sp-4); height: auto; padding: var(--sp-2); text-align: left; background: none; }
  .thumb { width: 52px; height: 78px; flex: none; border-radius: var(--radius); overflow: hidden; background: var(--bg-raised); display: grid; place-items: center; color: var(--text-dim); }
  .thumb img { width: 100%; height: 100%; object-fit: cover; }
  .info { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
  .title { font-weight: 600; }
  .small { font-size: var(--fs-sm); }
  .actions button { display: inline-flex; align-items: center; gap: 6px; }
</style>
