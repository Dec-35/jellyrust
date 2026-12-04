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
    <button class="icon" onclick={onclose} aria-label="Close"><X size={20} /></button>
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
            <span class="chip have"><Check size={14} /> {label(l.name, l.hi, l.forced)}</span>
          {/each}
          {#each overview.missing as l (langKey(l))}
            <button class="chip missing" onclick={() => auto(l)} disabled={autoBusy !== null} title="Let Bazarr pick the best match">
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
                  <button class="grab" onclick={() => download(f)} disabled={downloading !== null} aria-label="Download">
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
  .backdrop { position: fixed; inset: 0; z-index: 40; background: #0009; backdrop-filter: blur(3px); }
  .dialog {
    position: fixed;
    z-index: 41;
    inset: 8vh 8vw;
    max-width: 1000px;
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
  .body { flex: 1; overflow: auto; display: flex; flex-direction: column; }
  section { padding: 8px 20px 12px; }
  .langs { display: flex; flex-wrap: wrap; gap: 8px; }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    border-radius: 999px;
    font-size: var(--fs-sm);
  }
  .have { background: #7fd99a22; color: #7fd99a; }
  .missing { background: var(--bg-hover); }
  .missing:hover { background: var(--accent-strong); }
  .tools { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; padding: 10px 20px; border-top: 1px solid var(--bg-hover); border-bottom: 1px solid var(--bg-hover); }
  .tools button { display: inline-flex; align-items: center; gap: 6px; background: var(--bg-hover); }
  select { background: var(--bg); border: 1px solid var(--bg-hover); border-radius: var(--radius); padding: 6px 10px; }
  .state { flex: 1; display: grid; place-content: center; justify-items: center; gap: 8px; padding: 40px; text-align: center; }
  table { width: 100%; border-collapse: collapse; font-size: var(--fs-sm); }
  th { position: sticky; top: 0; background: var(--bg-raised); text-align: left; font-weight: 600; color: var(--text-dim); padding: 10px 12px; border-bottom: 1px solid var(--bg-hover); }
  td { padding: 8px 12px; border-bottom: 1px solid #ffffff0a; vertical-align: middle; }
  tr:hover td { background: #ffffff06; }
  .num { text-align: right; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .title { max-width: 0; width: 55%; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .badge { margin-left: 4px; padding: 1px 6px; border-radius: 999px; background: var(--bg-hover); font-size: 11px; }
  .good { color: #7fd99a; }
  .poor { color: var(--text-dim); }
  .grab { width: 36px; height: 36px; padding: 0; display: grid; place-items: center; border-radius: 999px; background: var(--bg-hover); }
  .grab:hover { background: var(--accent-strong); }
  .sent { display: grid; place-items: center; width: 36px; color: #7fd99a; }
  :global(.spin) { animation: spin 1s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
</style>
