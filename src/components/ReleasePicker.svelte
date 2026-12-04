<script lang="ts">
  // Interactive search: what Radarr/Sonarr's indexers offer for a title
  // (one season at a time for shows), with their verdicts. Picking a
  // release sends it to the download client.
  import ArrowDownUp from "@lucide/svelte/icons/arrow-down-up";
  import Check from "@lucide/svelte/icons/check";
  import Download from "@lucide/svelte/icons/download";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import X from "@lucide/svelte/icons/x";
  import { onMount, tick } from "svelte";
  import { api, errorText } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import type { Release, TmdbDetails } from "../lib/types";

  let { details, arrId, onclose, ongrabbed }: {
    details: TmdbDetails;
    /** TMDB id (movies) or TVDB id (shows). */
    arrId: number;
    onclose: () => void;
    ongrabbed: () => void;
  } = $props();

  const service = $derived(details.mediaType === "movie" ? "Radarr" : "Sonarr");
  const seasons = $derived(details.seasons.filter((s) => s.number > 0).concat(details.seasons.filter((s) => s.number === 0)));
  let season = $state<number | undefined>(undefined);
  let releases = $state<Release[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let showRejected = $state(false);
  let sortKey = $state<"default" | "size" | "age" | "seeders" | "score">("default");
  let grabbing = $state<string | null>(null);
  let grabbed = $state(new Set<string>());
  let dialog = $state<HTMLElement>();
  let seq = 0;

  onMount(() => {
    if (details.mediaType === "tv") season = seasons[0]?.number;
    void search();
    tick().then(() => dialog?.querySelector<HTMLElement>("button")?.focus());
  });

  async function search() {
    const mine = ++seq;
    loading = true;
    error = null;
    releases = [];
    try {
      const r = await api.arrReleases(details.mediaType, arrId, details.mediaType === "tv" ? season : undefined);
      if (mine === seq) releases = r;
    } catch (e) {
      if (mine === seq) error = errorText(e);
    } finally {
      if (mine === seq) loading = false;
    }
  }

  async function grab(r: Release) {
    grabbing = r.guid;
    try {
      await api.arrGrab(details.mediaType, r.guid, r.indexerId);
      grabbed = new Set(grabbed).add(r.guid);
      toast.show(`Sent to the download client: ${r.title}`, 3500);
      ongrabbed();
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      grabbing = null;
    }
  }

  const shown = $derived.by(() => {
    const list = releases.filter((r) => showRejected || !r.rejected);
    const by: Record<string, (r: Release) => number> = {
      size: (r) => -r.size,
      age: (r) => r.ageHours,
      seeders: (r) => -(r.seeders ?? -1),
      score: (r) => -r.customFormatScore,
    };
    const f = by[sortKey];
    return f ? [...list].sort((a, b) => f(a) - f(b)) : list;
  });
  const rejectedCount = $derived(releases.filter((r) => r.rejected).length);

  function size(bytes: number): string {
    if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(1)} GB`;
    return `${Math.round(bytes / 1e6)} MB`;
  }
  function age(hours: number): string {
    if (hours < 24) return `${Math.max(1, Math.round(hours))} h`;
    const days = hours / 24;
    return days < 60 ? `${Math.round(days)} d` : `${Math.round(days / 30)} mo`;
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape" || (e.key === "Backspace" && !(e.target instanceof HTMLInputElement))) {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
<div class="backdrop" onpointerdown={onclose}></div>
<div class="dialog" role="dialog" aria-modal="true" aria-label="Interactive search" tabindex="-1" bind:this={dialog} {onkeydown}>
  <header>
    <div>
      <h2>Interactive search</h2>
      <p class="dim small">{details.title} · via {service}</p>
    </div>
    <button class="icon" onclick={onclose} aria-label="Close"><X size={20} /></button>
  </header>

  <div class="tools">
    {#if details.mediaType === "tv"}
      <select bind:value={season} onchange={search} aria-label="Season">
        {#each seasons as s (s.number)}
          <option value={s.number}>{s.name}{s.episodes ? ` (${s.episodes} eps)` : ""}</option>
        {/each}
      </select>
    {/if}
    <label class="sort">
      <ArrowDownUp size={16} />
      <select bind:value={sortKey} aria-label="Sort by">
        <option value="default">{service}'s order</option>
        <option value="score">Custom format score</option>
        <option value="seeders">Seeders</option>
        <option value="size">Size</option>
        <option value="age">Newest</option>
      </select>
    </label>
    {#if rejectedCount}
      <button class:active={showRejected} onclick={() => (showRejected = !showRejected)}>
        {showRejected ? "Hide" : "Show"} {rejectedCount} rejected
      </button>
    {/if}
    <span class="spacer"></span>
    <button onclick={search} disabled={loading} aria-label="Search again"><RefreshCw size={16} /> Search again</button>
  </div>

  <div class="body">
    {#if loading}
      <div class="state"><LoaderCircle class="spin" size={28} /><p class="dim">Searching indexers… this can take a minute.</p></div>
    {:else if error}
      <div class="state"><p class="error">{error}</p></div>
    {:else if !shown.length}
      <div class="state"><p class="dim">No releases found{rejectedCount ? " that pass your profile" : ""}.</p></div>
    {:else}
      <table>
        <thead>
          <tr>
            <th>Release</th><th>Quality</th><th class="num">Size</th><th class="num">Age</th>
            <th class="num">Peers</th><th class="num">Score</th><th></th>
          </tr>
        </thead>
        <tbody>
          {#each shown as r (r.guid)}
            <tr class:rejected={r.rejected} title={r.rejections.join("\n")}>
              <td class="title">
                <div class="name">{r.title}</div>
                <div class="dim tiny">
                  {r.indexer} · {r.protocol}{r.languages.length ? ` · ${r.languages.join(", ")}` : ""}{r.fullSeason ? " · season pack" : ""}
                  {#if r.rejected}<span class="why"> · {r.rejections[0] ?? "Rejected"}</span>{/if}
                </div>
              </td>
              <td><span class="quality">{r.quality}</span></td>
              <td class="num">{size(r.size)}</td>
              <td class="num">{age(r.ageHours)}</td>
              <td class="num">{r.protocol === "torrent" ? `${r.seeders ?? "?"} / ${r.leechers ?? "?"}` : "–"}</td>
              <td class="num" class:pos={r.customFormatScore > 0} class:neg={r.customFormatScore < 0}>
                {r.customFormatScore > 0 ? "+" : ""}{r.customFormatScore}
              </td>
              <td>
                {#if grabbed.has(r.guid)}
                  <span class="sent"><Check size={18} /></span>
                {:else}
                  <button class="grab" onclick={() => grab(r)} disabled={grabbing !== null} aria-label="Download {r.title}">
                    {#if grabbing === r.guid}<LoaderCircle class="spin" size={18} />{:else}<Download size={18} />{/if}
                  </button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; z-index: 40; background: #0009; backdrop-filter: blur(3px); }
  .dialog {
    position: fixed;
    z-index: 41;
    inset: 6vh 5vw;
    max-width: 1200px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border: 1px solid var(--bg-hover);
    border-radius: 14px;
    box-shadow: 0 24px 64px #000c;
    overflow: hidden;
  }
  header { display: flex; align-items: flex-start; justify-content: space-between; padding: 18px 20px 8px; }
  h2 { margin: 0; font-size: var(--fs-lg); }
  .small { font-size: var(--fs-sm); margin: 2px 0 0; }
  .tiny { font-size: 12px; }
  .icon { width: 36px; height: 36px; padding: 0; display: grid; place-items: center; border-radius: 999px; background: none; }
  .icon:hover { background: var(--bg-hover); }
  .tools { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; padding: 8px 20px 12px; border-bottom: 1px solid var(--bg-hover); }
  .tools button { display: inline-flex; align-items: center; gap: 6px; background: var(--bg-hover); }
  .tools button.active { background: var(--accent-strong); }
  .sort { display: inline-flex; align-items: center; gap: 6px; color: var(--text-dim); }
  select {
    background: var(--bg);
    border: 1px solid var(--bg-hover);
    border-radius: var(--radius);
    padding: 6px 10px;
  }
  .spacer { flex: 1; }
  .body { flex: 1; overflow: auto; }
  .state { height: 100%; display: grid; place-content: center; justify-items: center; gap: 8px; padding: 40px; text-align: center; }
  table { width: 100%; border-collapse: collapse; font-size: var(--fs-sm); }
  th { position: sticky; top: 0; background: var(--bg-raised); text-align: left; font-weight: 600; color: var(--text-dim); padding: 10px 12px; border-bottom: 1px solid var(--bg-hover); }
  td { padding: 8px 12px; border-bottom: 1px solid #ffffff0a; vertical-align: middle; }
  tr:hover td { background: #ffffff06; }
  .num { text-align: right; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .title { max-width: 0; width: 55%; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .quality { white-space: nowrap; padding: 2px 8px; border-radius: 999px; background: var(--bg-hover); font-size: 12px; }
  .pos { color: #7fd99a; }
  .neg { color: var(--danger); }
  tr.rejected td { opacity: 0.45; }
  .why { color: var(--danger); }
  .grab { width: 36px; height: 36px; padding: 0; display: grid; place-items: center; border-radius: 999px; background: var(--bg-hover); }
  .grab:hover { background: var(--accent-strong); }
  .sent { display: grid; place-items: center; width: 36px; color: #7fd99a; }
  :global(.spin) { animation: spin 1s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
</style>
