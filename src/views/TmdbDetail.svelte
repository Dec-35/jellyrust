<script lang="ts">
  // Page for a title the library doesn't have (from TMDB): the only place
  // to send something to Radarr/Sonarr. Split button: add (automatic
  // search) or interactive search.
  import TasteButtons from "../components/TasteButtons.svelte";
  import Check from "@lucide/svelte/icons/check";
  import ListFilter from "@lucide/svelte/icons/list-filter";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import Plus from "@lucide/svelte/icons/plus";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import User from "@lucide/svelte/icons/user";
  import { onMount } from "svelte";
  import Carousel from "../components/Carousel.svelte";
  import MissingRow from "../components/MissingRow.svelte";
  import ReleasePicker from "../components/ReleasePicker.svelte";
  import Trailer from "../components/Trailer.svelte";
  import { api, errorText } from "../lib/api";
  import { tmdbPoster } from "../lib/img";
  import { nav } from "../lib/router.svelte";
  import { toast } from "../lib/toast.svelte";
  import type { ArrState, RequestArg, TmdbDetails, TmdbItem } from "../lib/types";

  let { mediaType, tmdbId, onopentmdb }: {
    mediaType: "movie" | "tv";
    tmdbId: number;
    onopentmdb: (item: TmdbItem) => void;
  } = $props();

  let details = $state<TmdbDetails | null>(null);
  let error = $state<string | null>(null);
  let ready = $state<boolean | null>(null); // Radarr/Sonarr set up
  let arr = $state<ArrState | null>(null);
  let busy = $state(false);
  let picker = $state(false);
  let trailerShowing = $state(false);
  let poll: ReturnType<typeof setInterval> | undefined;

  const service = $derived(mediaType === "movie" ? "Radarr" : "Sonarr");
  // Radarr works with TMDB ids, Sonarr with TVDB ids.
  const arrId = $derived(mediaType === "movie" ? tmdbId : (details?.tvdbId ?? null));

  onMount(() => {
    api.tmdbDetails(mediaType, tmdbId).then(
      (d) => {
        // In the library after all: show its real page instead.
        if (d.libraryItemId) return nav.replace({ name: "item", id: d.libraryItemId });
        details = d;
        void refreshState();
      },
      (e) => (error = errorText(e)),
    );
    api.settings().then((s) => (ready = (mediaType === "movie" ? s.radarr : s.sonarr).ready), () => (ready = false));
    return () => clearInterval(poll);
  });

  async function refreshState() {
    if (arrId == null) return;
    try {
      arr = await api.arrState(mediaType, arrId);
    } catch {
      arr = null; // not configured or unreachable: the button says so
    }
    // Keep progress fresh while something downloads.
    clearInterval(poll);
    if (arr?.downloads.length) poll = setInterval(refreshState, 5000);
  }

  /** What the Downloads page needs to list this request. */
  function request(): RequestArg | undefined {
    if (!details || arrId == null) return undefined;
    return { tmdbId: details.tmdbId, arrId, title: details.title, poster: details.poster, year: details.year };
  }

  async function add() {
    if (arrId == null) return;
    busy = true;
    try {
      arr = await api.arrAdd(mediaType, arrId, request());
      toast.show(`Added to ${service}: searching for “${details?.title}”`, 3000);
      setTimeout(refreshState, 4000);
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      busy = false;
    }
  }

  const download = $derived(arr?.downloads[0]);
  const primary = $derived.by(() => {
    if (!arr?.id) return { label: `Add to ${service}`, icon: "plus", disabled: false };
    if (download) return { label: `Downloading ${Math.round(download.progress * 100)}%`, icon: "loader", disabled: true };
    if (arr.complete) return { label: "Downloaded · waiting for Jellyfin", icon: "check", disabled: true };
    if (arr.episodes && arr.episodes[0] > 0)
      return { label: `${arr.episodes[0]}/${arr.episodes[1]} episodes · Search missing`, icon: "refresh", disabled: false };
    return { label: `In ${service} · Search again`, icon: "refresh", disabled: false };
  });

  const meta = $derived(
    details
      ? [
          details.year,
          details.runtimeMinutes
            ? details.runtimeMinutes >= 60
              ? `${Math.floor(details.runtimeMinutes / 60)} h ${details.runtimeMinutes % 60} min`
              : `${details.runtimeMinutes} min`
            : null,
          details.rating ? `★ ${details.rating.toFixed(1)}` : null,
          mediaType === "tv" ? `${details.seasons.filter((s) => s.number > 0).length} seasons` : null,
        ].filter(Boolean)
      : [],
  );
</script>

{#if error}
  <p class="error pad">{error}</p>
{:else if !details}
  <p class="dim pad">Loading…</p>
{:else}
  {@const backdrop = tmdbPoster(details.backdrop, 1280)}
  <section class="hero">
    {#if backdrop}<img class="bg" class:faded={trailerShowing} src={backdrop} alt="" />{/if}
    {#if details.trailers.length}
      <Trailer load={() => api.prepareTmdbTrailer(mediaType, tmdbId)} bind:showing={trailerShowing} />
    {/if}
    <div class="head">
      <span class="tag missing">Not in your library</span>
      <h1>{details.title}</h1>
      <p class="meta">{#each meta as m, i (i)}<span>{m}</span>{/each}</p>
      {#if details.genres.length}<p class="dim">{details.genres.join(" · ")}</p>{/if}
      {#if details.tagline}<p class="tagline">{details.tagline}</p>{/if}
      {#if details.overview}<p class="overview">{details.overview}</p>{/if}
      {#if details.directors.length}<p class="dim small">Directed by {details.directors.join(", ")}</p>{/if}

      <div class="actions">
        {#if ready === false}
          <button class="primary" data-autofocus onclick={() => nav.root({ name: "settings" })}>
            <SettingsIcon size={18} /> Set up {service} to download this
          </button>
        {:else if arrId == null}
          <p class="dim small">TMDB has no TVDB id for this show, so Sonarr can't add it.</p>
        {:else}
          <div class="split" class:disabled={ready === null}>
            <button
              class="main"
              data-autofocus
              disabled={busy || primary.disabled || ready === null}
              onclick={add}
            >
              {#if busy || primary.icon === "loader"}<LoaderCircle class="spin" size={18} />
              {:else if primary.icon === "check"}<Check size={18} />
              {:else if primary.icon === "refresh"}<RefreshCw size={18} />
              {:else}<Plus size={18} />{/if}
              {primary.label}
              {#if download}<span class="bar" style:width="{download.progress * 100}%"></span>{/if}
            </button>
            <button class="side" disabled={ready === null} onclick={() => (picker = true)} title="Pick a release yourself">
              <ListFilter size={18} /> Interactive search
            </button>
          </div>
        {/if}
        <TasteButtons mediaType={details.mediaType} tmdbId={details.tmdbId} title={details.title} />
      </div>
      {#if download}
        <p class="dim small">{download.title}{download.timeLeft ? ` · ${download.timeLeft} left` : ""}</p>
      {/if}
    </div>
  </section>

  {#if details.cast.length}
    <section class="people">
      <h2>Cast</h2>
      <Carousel>
        <div class="scroller">
          {#each details.cast as p, i (i)}
            {@const src = tmdbPoster(p.profile, 120)}
            <div class="person">
              <div class="face">
                {#if src}<img {src} alt="" loading="lazy" />{:else}<User size={32} strokeWidth={1.25} />{/if}
              </div>
              <div class="small name">{p.name}</div>
              {#if p.character}<div class="dim tiny">{p.character}</div>{/if}
            </div>
          {/each}
        </div>
      </Carousel>
    </section>
  {/if}

  <MissingRow title="More like this" items={details.recommendations} onactivate={onopentmdb} />
  <p class="dim tiny pad attribution">Movie and show data from TMDB.</p>

  {#if picker && arrId != null}
    <ReleasePicker
      {details}
      {arrId}
      onclose={() => (picker = false)}
      ongrabbed={() => setTimeout(refreshState, 3000)}
    />
  {/if}
{/if}

<style>
  .pad { padding: 0 var(--pad-page); }
  .small { font-size: var(--fs-sm); }
  .tiny { font-size: var(--fs-xs); }
  .hero {
    position: relative;
    margin: calc(-1 * var(--header-h) - 20px) 0 16px;
    padding: calc(var(--header-h) + 80px) var(--pad-page) 24px;
    min-height: 60vh;
    display: flex;
    align-items: flex-end;
  }
  .bg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center 20%;
    mask-image: linear-gradient(to bottom, #000 40%, transparent), linear-gradient(to right, #000 30%, transparent 85%);
    mask-composite: intersect;
    opacity: 0.55;
    filter: saturate(0.8);
    transition: opacity 0.8s ease;
  }
  .bg.faded { opacity: 0; }
  .head { position: relative; max-width: 760px; display: flex; flex-direction: column; gap: 10px; }
  .head p { margin: 0; }
  h1 { font-size: var(--fs-hero); line-height: 1.05; margin: 0; }
  .missing { align-self: flex-start; }
  .meta { display: flex; flex-wrap: wrap; gap: 6px 14px; }
  .tagline { font-style: italic; }
  .overview { text-shadow: 0 1px 8px #000; max-width: 70ch; }
  .actions { display: flex; align-items: center; gap: var(--sp-3); margin-top: var(--sp-2); }

  /* Split button: main action + interactive search, joined. */
  .split { display: inline-flex; border-radius: var(--radius); box-shadow: var(--shadow-1); }
  .split button { padding: 10px 16px; font-weight: 600; }
  .main {
    position: relative;
    overflow: hidden;
    background: var(--accent-strong);
    border-radius: var(--radius) 0 0 var(--radius);
  }
  .main:hover:not(:disabled) { background: var(--accent); }
  .main:disabled { opacity: 1; cursor: default; background: color-mix(in srgb, var(--accent-strong) 55%, var(--bg-raised)); }
  .main .bar { position: absolute; left: 0; bottom: 0; height: 3px; background: #fff; transition: width 0.5s; }
  .side {
    background: var(--accent-strong);
    border-radius: 0 var(--radius) var(--radius) 0;
    border-left: 1px solid #ffffff22;
  }
  .side:hover:not(:disabled) { background: var(--accent); }

  .people h2 { font-size: var(--fs-lg); margin: 0 0 var(--sp-3); padding: 0 var(--pad-page); }
  .people { margin-bottom: var(--sp-6); }
  .scroller { display: flex; gap: var(--gap); overflow-x: auto; padding: 6px var(--pad-page) 10px; }
  .person { width: 110px; flex: none; text-align: center; }
  .face {
    width: 96px;
    height: 96px;
    margin: 0 auto 6px;
    border-radius: var(--radius-pill);
    overflow: hidden;
    background: var(--bg-raised);
    display: grid;
    place-items: center;
    color: var(--text-dim);
  }
  .face img { width: 100%; height: 100%; object-fit: cover; }
  .name { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .attribution { margin-top: 24px; }
</style>
