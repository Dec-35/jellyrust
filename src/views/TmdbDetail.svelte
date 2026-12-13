<script lang="ts">
  // Page for a title the library doesn't have: request it (Seerr). Admins
  // can also pick a release themselves (Radarr/Sonarr).
  import TasteButtons from "../components/TasteButtons.svelte";
  import ListFilter from "@lucide/svelte/icons/list-filter";
  import User from "@lucide/svelte/icons/user";
  import { onMount } from "svelte";
  import Carousel from "../components/Carousel.svelte";
  import MissingRow from "../components/MissingRow.svelte";
  import ReleasePicker from "../components/ReleasePicker.svelte";
  import RequestButton from "../components/RequestButton.svelte";
  import Trailer from "../components/Trailer.svelte";
  import { access } from "../lib/access.svelte";
  import { api, errorText } from "../lib/api";
  import { tmdbPoster } from "../lib/img";
  import { nav } from "../lib/router.svelte";
  import type { TmdbDetails, TmdbItem } from "../lib/types";

  let { mediaType, tmdbId, onopentmdb }: {
    mediaType: "movie" | "tv";
    tmdbId: number;
    onopentmdb: (item: TmdbItem) => void;
  } = $props();

  let details = $state<TmdbDetails | null>(null);
  let error = $state<string | null>(null);
  let ready = $state(false); // Radarr/Sonarr set up (admins)
  let picker = $state(false);
  let trailerShowing = $state(false);

  const service = $derived(mediaType === "movie" ? "Radarr" : "Sonarr");
  // Radarr works with TMDB ids, Sonarr with TVDB ids.
  const arrId = $derived(mediaType === "movie" ? tmdbId : (details?.tvdbId ?? null));

  onMount(() => {
    api.tmdbDetails(mediaType, tmdbId).then(
      (d) => {
        // In the library after all: show its real page instead.
        if (d.libraryItemId) return nav.replace({ name: "item", id: d.libraryItemId });
        details = d;
      },
      (e) => (error = errorText(e)),
    );
    api.settings().then((s) => (ready = (mediaType === "movie" ? s.radarr : s.sonarr).ready), () => {});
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
        <RequestButton
          {mediaType}
          {tmdbId}
          title={details.title}
          value={{ request: details.request, seasons: details.seasons }}
          autofocus
          onchange={(v) => details && (details = { ...details, ...v })}
        />
        {#if access.admin && ready && arrId != null}
          <button onclick={() => (picker = true)} title="Pick a release yourself in {service}">
            <ListFilter size={18} /> Interactive search
          </button>
        {/if}
        <TasteButtons mediaType={details.mediaType} tmdbId={details.tmdbId} title={details.title} />
      </div>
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
  .actions { display: flex; align-items: center; flex-wrap: wrap; gap: var(--sp-3); margin-top: var(--sp-2); }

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
