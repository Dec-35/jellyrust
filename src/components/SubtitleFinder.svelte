<script lang="ts">
  // Subtitles through Bazarr: which languages the item has and lacks (per
  // Bazarr's language profile), a one-click automatic search per missing
  // language, and a manual provider search to pick a specific file.
  import Check from "@lucide/svelte/icons/check";
  import Download from "@lucide/svelte/icons/download";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import Search from "@lucide/svelte/icons/search";
  import Wand from "@lucide/svelte/icons/wand-sparkles";
  import X from "@lucide/svelte/icons/x";
  import { onMount, tick } from "svelte";
  import { api, errorText } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import type { FoundSubtitle, SubLang, SubtitleOverview } from "../lib/types";
  import { data } from "../lib/ui.svelte";

  let { itemId, title, onclose }: { itemId: string; title: string; onclose: () => void } = $props();

  let overview = $state<SubtitleOverview | null>(null);
  let overviewError = $state<string | null>(null);
  let autoBusy = $state<string | null>(null);
  let results = $state<FoundSubtitle[] | null>(null);
  let searching = $state(false);
  let searchError = $state<string | null>(null);
  let language = $state("all");
  let downloading = $state<string | null>(null);
  let downloaded = $state(new Set<string>());
  let dialog = $state<HTMLElement>();

  onMount(() => {
    void loadOverview();
    tick().then(() => dialog?.querySelector<HTMLElement>("button")?.focus());
  });

  async function loadOverview() {
    try {
      overview = await api.subtitlesOverview(itemId);
      overviewError = null;
    } catch (e) {
      overviewError = errorText(e);
    }
  }

  const langKey = (l: SubLang) => `${l.code}:${l.hi}:${l.forced}`;
  const label = (name: string, hi: boolean, forced: boolean) =>
    [name, hi ? "SDH" : "", forced ? "forced" : ""].filter(Boolean).join(" · ");

  function done(refreshed: boolean, what: string) {
    data.invalidate();
    // Jellyfin's rescan runs in the background; look again once it's likely done.
    if (refreshed) setTimeout(() => data.invalidate(), 6000);
    toast.show(refreshed ? `${what} added` : `${what} added. It shows up after the next library scan.`, 4000);
    void loadOverview();
  }

  async function auto(l: SubLang) {
    autoBusy = langKey(l);
    try {
      const r = await api.subtitlesAuto(itemId, l.code, l.hi, l.forced);
      done(r.refreshed, `${l.name} subtitles`);
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      autoBusy = null;
    }
  }

  async function search() {
    searching = true;
    searchError = null;
    results = null;
    try {
      results = await api.subtitlesSearch(itemId);
    } catch (e) {
      searchError = errorText(e);
    } finally {
      searching = false;
    }
  }

  async function download(f: FoundSubtitle) {
    downloading = f.subtitle;
    try {
      const r = await api.subtitlesDownload(itemId, f);
      downloaded = new Set(downloaded).add(f.subtitle);
      done(r.refreshed, `${f.language} subtitles`);
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      downloading = null;
    }
  }

  const languages = $derived([...new Set((results ?? []).map((r) => r.language))].sort());
  const shown = $derived((results ?? []).filter((r) => language === "all" || r.language === language));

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
<div class="dialog" role="dialog" aria-modal="true" aria-label="Subtitles" tabindex="-1" bind:this={dialog} {onkeydown}>
  <header>
    <div>
      <h2>Subtitles</h2>
      <p class="dim small">{title} · via Bazarr</p>
    </div>
    <button class="icon-btn" onclick={onclose} aria-label="Close" title="Close"><X size={20} /></button>
  </header>

  <div class="body">
    <section>
      {#if overviewError}
        <p class="error small">{overviewError}</p>
      {:else if !overview}
        <p class="dim small"><LoaderCircle class="spin" size={14} /> Checking languages…</p>
      {:else}
        <div class="langs">
          {#each overview.current as l (langKey(l))}
            <span class="chip ok"><Check size={14} /> {label(l.name, l.hi, l.forced)}</span>
          {/each}
          {#each overview.missing as l (langKey(l))}
            <button class="chip" onclick={() => auto(l)} disabled={autoBusy !== null} title="Let Bazarr pick the best match">
              {#if autoBusy === langKey(l)}<LoaderCircle class="spin" size={14} />{:else}<Wand size={14} />{/if}
              Find {label(l.name, l.hi, l.forced)}
            </button>
          {/each}
          {#if !overview.current.length && !overview.missing.length}
            <span class="dim small">No external subtitles, and no language profile on this title in Bazarr.</span>
          {/if}
        </div>
      {/if}
    </section>

    <div class="tools">
      <button onclick={search} disabled={searching}><Search size={16} /> {results ? "Search again" : "Search providers"}</button>
      {#if results?.length}
        <select bind:value={language} aria-label="Language">
          <option value="all">All languages</option>
          {#each languages as l (l)}<option value={l}>{l}</option>{/each}
        </select>
        <span class="dim small">{shown.length} result{shown.length === 1 ? "" : "s"}</span>
      {/if}
    </div>

    {#if searching}
      <div class="state"><LoaderCircle class="spin" size={28} /><p class="dim">Asking subtitle providers… this can take a minute.</p></div>
    {:else if searchError}
      <div class="state"><p class="error">{searchError}</p></div>
    {:else if results && !shown.length}
      <div class="state"><p class="dim">No subtitles found.</p></div>
    {:else if results}
      <table>
        <thead>
          <tr><th>Release</th><th>Language</th><th>Provider</th><th class="num">Score</th><th></th></tr>
        </thead>
        <tbody>
          {#each shown as f (f.subtitle)}
            <tr title={f.mismatches.length ? `Doesn't match: ${f.mismatches.join(", ")}` : ""}>
              <td class="title">
                <div class="name">{f.release[0] ?? "(no release name)"}</div>
                {#if f.release.length > 1 || f.uploader}
                  <div class="dim tiny">
                    {f.release.length > 1 ? `+${f.release.length - 1} more` : ""}{f.uploader ? `${f.release.length > 1 ? " · " : ""}by ${f.uploader}` : ""}
                  </div>
                {/if}
              </td>
              <td>
                {f.language}
                {#if f.hi}<span class="badge">SDH</span>{/if}
                {#if f.forced}<span class="badge">forced</span>{/if}
              </td>
              <td class="dim">{f.provider}</td>
              <td class="num" class:good={f.score >= 90} class:poor={f.score < 50}>{Math.round(f.score)}%</td>
              <td>
                {#if downloaded.has(f.subtitle)}
                  <span class="sent"><Check size={18} /></span>
                {:else}
                  <button class="icon-btn filled" onclick={() => download(f)} disabled={downloading !== null} aria-label="Download">
                    {#if downloading === f.subtitle}<LoaderCircle class="spin" size={18} />{:else}<Download size={18} />{/if}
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
  .backdrop { position: fixed; inset: 0; z-index: var(--z-dialog); background: var(--overlay); backdrop-filter: blur(3px); }
  .dialog {
    position: fixed;
    z-index: calc(var(--z-dialog) + 1);
    inset: 8vh 8vw;
    max-width: 1000px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-3);
    overflow: hidden;
  }
  header { display: flex; align-items: flex-start; justify-content: space-between; padding: var(--sp-5) var(--sp-5) var(--sp-2); }
  h2 { margin: 0; font-size: var(--fs-lg); }
  .small { font-size: var(--fs-sm); margin: 2px 0 0; }
  .tiny { font-size: var(--fs-xs); }
  .body { flex: 1; overflow: auto; display: flex; flex-direction: column; }
  section { padding: var(--sp-2) var(--sp-5) var(--sp-3); }
  .langs { display: flex; flex-wrap: wrap; gap: 8px; }
  .tools { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; padding: var(--sp-3) var(--sp-5); border-top: 1px solid var(--border); border-bottom: 1px solid var(--border); }
  .tools button { display: inline-flex; align-items: center; gap: 6px; background: var(--bg-hover); }
  .state { flex: 1; display: grid; place-content: center; justify-items: center; gap: 8px; padding: 40px; text-align: center; }
  table { width: 100%; border-collapse: collapse; font-size: var(--fs-sm); }
  th { position: sticky; top: 0; background: var(--bg-raised); text-align: left; font-weight: 600; color: var(--text-dim); padding: 10px 12px; border-bottom: 1px solid var(--border); }
  td { padding: 8px 12px; border-bottom: 1px solid var(--divider); vertical-align: middle; }
  tr:hover td { background: var(--row-hover); }
  .num { text-align: right; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .title { max-width: 0; width: 55%; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .badge { margin-left: var(--sp-1); }
  .good { color: var(--success); }
  .poor { color: var(--text-dim); }
  .sent { display: grid; place-items: center; width: var(--control-h); color: var(--success); }
</style>
