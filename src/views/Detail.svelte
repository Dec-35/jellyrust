<script lang="ts">
  import { untrack } from "svelte";
  import Captions from "@lucide/svelte/icons/captions";
  import Check from "@lucide/svelte/icons/check";
  import Carousel from "../components/Carousel.svelte";
  import Play from "@lucide/svelte/icons/play";
  import RequestButton from "../components/RequestButton.svelte";
  import Row from "../components/Row.svelte";
  import TasteButtons from "../components/TasteButtons.svelte";
  import SubtitleFinder from "../components/SubtitleFinder.svelte";
  import Trailer from "../components/Trailer.svelte";
  import { access } from "../lib/access.svelte";
  import { api, errorText } from "../lib/api";
  import { clock, episodeCode, resumeTicks, runtime, years } from "../lib/format";
  import { backdropImage, cardImage, logoImage, personImage } from "../lib/img";
  import type { BaseItem, MediaStream, PlayOptions, TitleRequest, TmdbItem } from "../lib/types";
  import { nav } from "../lib/router.svelte";
  import { data } from "../lib/ui.svelte";

  let { id, onplay, onopen, onopentmdb }: {
    id: string;
    onplay: (item: BaseItem, options?: PlayOptions) => void;
    onopen: (item: BaseItem) => void;
    onopentmdb: (item: TmdbItem) => void;
  } = $props();

  // Track choice (Jellyfin stream indices); initialised from the language last
  // chosen for this show, else the server's defaults (the user's language
  // preferences there).
  let audioIndex = $state<number | undefined>();
  let subtitleIndex = $state<number | undefined>();

  let item = $state<BaseItem | null>(null);
  let error = $state<string | null>(null);
  let seasons = $state<BaseItem[]>([]);
  let seasonId = $state<string | null>(null);
  let episodes = $state<BaseItem[]>([]);
  let episodeList = $state<HTMLOListElement>();

  // Open the row on the next-up episode (scrolls the row only, not the page).
  $effect(() => {
    if (!episodes.length || !episodeList) return;
    const list = episodeList;
    queueMicrotask(() => {
      const next = list.querySelector<HTMLElement>("[data-next]");
      list.scrollLeft = next ? next.offsetLeft - list.offsetLeft - 32 : 0;
    });
  });
  let nextUp = $state<BaseItem | null>(null);
  let similar = $state<BaseItem[]>([]);
  // Recommendations not in the library, after Jellyfin's similar items.
  let similarMissing = $state<TmdbItem[]>([]);
  let current = ""; // id being loaded; drops stale responses
  // A show here may lack seasons that can be requested.
  let showRequest = $state<TitleRequest | null>(null);
  let trailerShowing = $state(false);
  let bazarr = $state(false);
  /** Item the Subtitles dialog is open for. */
  let finding = $state<{ id: string; title: string } | null>(null);
  api.settings().then((s) => (bazarr = !!s.bazarr.url && s.bazarr.hasKey), () => {});

  async function load(itemId: string, soft: boolean) {
    current = itemId;
    if (!soft) {
      item = null;
      seasons = [];
      seasonId = null;
      episodes = [];
      nextUp = null;
      similar = [];
      similarMissing = [];
      showRequest = null;
    }
    error = null;
    try {
      const it = await api.item(itemId);
      if (current !== itemId) return;
      // Episodes have no page of their own (links from elsewhere): show the series.
      if (it.type === "Episode" && it.seriesId) return nav.replace({ name: "item", id: it.seriesId });
      item = it;
      if (!soft) {
        const src = it.mediaSources[0];
        audioIndex = src?.defaultAudioStreamIndex ?? undefined;
        subtitleIndex = src?.defaultSubtitleStreamIndex ?? -1;
        // The language last picked for this show wins over the server's default.
        api.savedAudioStream(itemId).then(
          (i) => current === itemId && i != null && (audioIndex = i),
          () => {},
        );
      }
      if (!soft) {
        api.similar(itemId).then((s) => current === itemId && (similar = s), () => {});
        api.libraryRecommendations(itemId).then((m) => current === itemId && (similarMissing = m), () => {});
      }
      const tmdbId = Number(it.providerIds?.Tmdb);
      if (it.type === "Series" && tmdbId) {
        void access.ready().then(async () => {
          if (!access.catalogue) return;
          const r = await api.requestState("tv", tmdbId).catch(() => null);
          if (current === itemId) showRequest = r;
        });
      }
      if (it.type === "Series") {
        const [ss, nu] = await Promise.all([api.seasons(itemId), api.seriesNextUp(itemId)]);
        if (current !== itemId) return;
        seasons = ss;
        nextUp = nu;
        selectSeason(soft && seasonId ? seasonId : (nu?.seasonId ?? ss[0]?.id ?? null));
      }
    } catch (e) {
      if (current === itemId) error = errorText(e);
    }
  }

  async function selectSeason(sid: string | null) {
    seasonId = sid;
    if (!sid || !item) return;
    const seriesId = item.id;
    try {
      const eps = await api.episodes(seriesId, sid);
      if (seasonId === sid && current === seriesId) episodes = eps;
    } catch (e) {
      error = errorText(e);
    }
  }

  // Reload on navigation; refresh in place when playback stops (resume points).
  $effect(() => {
    const itemId = id;
    untrack(() => load(itemId, false));
  });
  let seenVersion = untrack(() => data.version);
  $effect(() => {
    const v = data.version;
    if (v === seenVersion) return;
    seenVersion = v;
    untrack(() => load(id, true));
  });

  const target = $derived(item?.type === "Series" ? (nextUp ?? episodes[0] ?? null) : item);
  const pos = $derived(resumeTicks(target));
  const playLabel = $derived.by(() => {
    if (!target) return "Play";
    const verb = pos > 0 ? `Resume ${clock(pos)}` : "Play";
    return item?.type === "Series" ? `${verb} · ${episodeCode(target)}` : verb;
  });

  const source = $derived(item?.mediaSources[0]);
  const streams = $derived(source?.mediaStreams ?? []);
  const video = $derived(streams.find((s) => s.type === "Video"));
  const audio = $derived(streams.filter((s) => s.type === "Audio"));
  const subs = $derived(streams.filter((s) => s.type === "Subtitle"));
  const cast = $derived((item?.people ?? []).filter((p) => p.type === "Actor").slice(0, 24));
  const directors = $derived((item?.people ?? []).filter((p) => p.type === "Director").map((p) => p.name));

  function resolution(v?: MediaStream): string | null {
    const h = v?.height ?? 0;
    const w = v?.width ?? 0;
    if (w >= 3200 || h >= 2000) return "4K";
    if (w >= 1800 || h >= 1000) return "1080p";
    if (w >= 1200 || h >= 700) return "720p";
    return h ? `${h}p` : null;
  }
  const hdr = $derived(video?.videoRange === "HDR" ? (video.videoRangeType ?? "HDR") : null);
  const IMAGE_SUBS = ["pgssub", "pgs", "hdmv_pgs_subtitle", "dvdsub", "dvd_subtitle", "dvbsub"];
  const onlyImageSubs = $derived(subs.length > 0 && subs.every((s) => IMAGE_SUBS.includes((s.codec ?? "").toLowerCase())));
  // Thumbs for movies and shows with a TMDB id.
  const tasteTarget = $derived.by(() => {
    const tmdbId = Number(item?.providerIds?.Tmdb);
    if (!item || !tmdbId || (item.type !== "Movie" && item.type !== "Series")) return null;
    return { mediaType: (item.type === "Movie" ? "movie" : "tv") as "movie" | "tv", tmdbId, title: item.name };
  });
  const canFindSubs = $derived(bazarr && item?.type === "Movie");
  const trackName = (s: MediaStream) => s.displayTitle ?? s.title ?? s.language ?? `Track ${s.index}`;
</script>

{#if error}
  <p class="error pad">{error}</p>
{:else if !item}
  <p class="dim pad">Loading…</p>
{:else}
  {@const backdrop = backdropImage(item, 1920)}
  {@const logo = logoImage(item, 600)}
  <section class="hero">
    {#if backdrop}<img class="bg" class:faded={trailerShowing} src={backdrop} alt="" />{/if}
    {#if (item.remoteTrailers?.length || item.providerIds?.Tmdb) && (item.type === "Movie" || item.type === "Series")}
      {#key item.id}<Trailer load={() => api.prepareTrailer(item!.id)} bind:showing={trailerShowing} />{/key}
    {/if}
    <div class="head">
      {#if logo}
        <img class="logo" src={logo} alt={item.name} />
      {:else}
        <h1>{item.name}</h1>
      {/if}
      <p class="meta">
        {#each [years(item), runtime(item.runTimeTicks), item.officialRating, item.communityRating ? `★ ${item.communityRating.toFixed(1)}` : null].filter(Boolean) as m, i (i)}
          <span>{m}</span>
        {/each}
        {#if resolution(video)}<span class="badge">{resolution(video)}</span>{/if}
        {#if hdr}<span class="badge hdr">{hdr}</span>{/if}
      </p>
      {#if item.genres.length}<p class="dim">{item.genres.join(" · ")}</p>{/if}
      {#if item.taglines[0]}<p class="tagline">{item.taglines[0]}</p>{/if}
      {#if item.overview}<p class="overview">{item.overview}</p>{/if}
      {#if directors.length}<p class="dim small">Directed by {directors.join(", ")}</p>{/if}
      <div class="actions">
        <button
          class="primary"
          data-autofocus
          disabled={!target}
          onclick={() => target && onplay(target, item?.type === "Series" ? undefined : { audioIndex, subtitleIndex })}
        >
          <Play size={18} fill="currentColor" /> {playLabel}
        </button>
        {#if canFindSubs}
          <button onclick={() => (finding = { id: item!.id, title: item!.name })}><Captions size={18} /> Subtitles</button>
        {/if}
        {#if showRequest && tasteTarget && (showRequest.request.requestable || ["pending", "approved"].includes(showRequest.request.state))}
          <RequestButton
            mediaType="tv"
            tmdbId={tasteTarget.tmdbId}
            title={item.name}
            value={showRequest}
            onchange={(v) => (showRequest = v)}
          />
        {/if}
        {#if tasteTarget}<TasteButtons {...tasteTarget} />{/if}
      </div>
      {#if item.type !== "Series" && (audio.length > 1 || subs.length)}
        <div class="tracks small">
          {#if audio.length > 1}
            <label>
              <span class="dim">Audio</span>
              <select bind:value={audioIndex}>
                {#each audio as s (s.index)}<option value={s.index}>{trackName(s)}</option>{/each}
              </select>
            </label>
          {/if}
          {#if subs.length}
            <label>
              <span class="dim">Subtitles</span>
              <select bind:value={subtitleIndex}>
                <option value={-1}>Off</option>
                {#each subs as s (s.index)}
                  <option value={s.index}>{trackName(s)}{s.isExternal ? " (external)" : ""}</option>
                {/each}
              </select>
            </label>
          {/if}
        </div>
      {:else if audio.length === 1}
        <p class="dim small">Audio: {trackName(audio[0])}</p>
      {/if}
      {#if canFindSubs && onlyImageSubs}
        <p class="dim small">Only image subtitles here: they can't be restyled. Text ones are a click away in Subtitles.</p>
      {/if}
    </div>
  </section>

  {#if item.type === "Series" && seasons.length}
    <section class="seasons">
      <div class="season-head">
        <h2>Episodes</h2>
        {#if seasons.length > 1}
          <select
            value={seasonId}
            onchange={(e) => selectSeason(e.currentTarget.value)}
            aria-label="Season"
          >
            {#each seasons as s (s.id)}
              <option value={s.id}>{s.name}</option>
            {/each}
          </select>
        {:else}
          <span class="dim">{seasons[0].name}</span>
        {/if}
      </div>
      <Carousel>
        <ol class="episodes" bind:this={episodeList}>
          {#each episodes as ep (ep.id)}
            {@const thumb = cardImage(ep, "landscape", 400)}
            {@const pct = ep.userData?.playedPercentage ?? 0}
            {@const isNext = ep.id === nextUp?.id}
            <li class:next={isNext} data-next={isNext || undefined}>
              <button class="episode" data-focus-key={ep.id} onclick={() => onplay(ep)}>
                <div class="thumb">
                  {#if thumb}<img src={thumb} alt="" loading="lazy" />{/if}
                  {#if pct > 0 && pct < 100}<div class="progress"><div style:width="{pct}%"></div></div>{/if}
                  {#if ep.userData?.played}<span class="check" aria-label="Watched"><Check size={14} strokeWidth={3} /></span>{/if}
                  {#if isNext}<span class="chip next-chip">Up next</span>{/if}
                </div>
                <div class="title">{ep.indexNumber ?? "?"}. {ep.name}</div>
                <div class="dim small">{runtime(ep.runTimeTicks)}</div>
              </button>
              {#if bazarr}
                <button
                  class="icon-btn filled ep-subs"
                  onclick={() => (finding = { id: ep.id, title: `${item!.name} ${episodeCode(ep)}` })}
                  aria-label="Subtitles for episode {ep.indexNumber ?? ''}"
                  title="Subtitles"
                >
                  <Captions size={18} />
                </button>
              {/if}
            </li>
          {/each}
        </ol>
      </Carousel>
    </section>
  {/if}

  {#if cast.length}
    <section>
      <h2>Cast</h2>
      <Carousel>
        <div class="cast">
          {#each cast as p (p.id + (p.role ?? ""))}
            {@const img = personImage(p.id, p.primaryImageTag, 120)}
            <div class="person">
              <div class="face">{#if img}<img src={img} alt="" loading="lazy" />{/if}</div>
              <div class="small name">{p.name}</div>
              {#if p.role}<div class="small dim name">{p.role}</div>{/if}
            </div>
          {/each}
        </div>
      </Carousel>
    </section>
  {/if}

  <Row title="More like this" items={similar} onactivate={onopen} missing={similarMissing} onmissing={onopentmdb} />
{/if}

{#if finding}
  <SubtitleFinder itemId={finding.id} title={finding.title} onclose={() => (finding = null)} />
{/if}

<style>
  .pad { padding: 0 var(--pad-page); }
  .small { font-size: var(--fs-sm); }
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
    opacity: 0.7;
    transition: opacity 0.8s ease;
  }
  .bg.faded { opacity: 0; }
  .head { position: relative; max-width: 760px; display: flex; flex-direction: column; gap: 10px; }
  .head p { margin: 0; }
  .logo { max-width: min(460px, 70vw); max-height: 150px; object-fit: contain; object-position: left bottom; }
  h1 { font-size: var(--fs-hero); line-height: 1.05; margin: 0; }
  .meta { display: flex; flex-wrap: wrap; gap: 6px 14px; align-items: center; }
  .badge { font-weight: 600; }
  .badge.hdr { color: var(--warning); }
  .tagline { font-style: italic; }
  .overview { text-shadow: 0 1px 8px #000; max-width: 70ch; }
  .actions { display: flex; align-items: center; gap: var(--sp-3); margin-top: var(--sp-2); }
  .tracks { display: flex; flex-wrap: wrap; gap: 8px 20px; margin-top: 6px; }
  .tracks label { display: flex; align-items: center; gap: 10px; }
  select { max-width: 320px; }

  section { margin-bottom: 28px; }
  h2 { font-size: var(--fs-lg); margin: 0 0 12px; padding: 0 var(--pad-page); }

  .season-head {
    display: flex;
    align-items: center;
    gap: var(--sp-4);
    padding: 0 var(--pad-page);
    margin-bottom: var(--sp-1);
  }
  .season-head h2 { margin: 0; padding: 0; }
  .season-head select { width: auto; min-width: 180px; }
  /* Horizontal row of episode cards (same scroller as the home rows). */
  .episodes {
    list-style: none;
    margin: calc(6px - var(--focus-room)) 0 calc(10px - var(--focus-room));
    padding: var(--focus-room) var(--pad-page);
    display: flex;
    gap: var(--gap);
    overflow-x: auto;
    scroll-padding: 0 var(--pad-page);
  }
  .episodes li { position: relative; flex: none; width: 300px; }
  .episode {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    justify-content: flex-start;
    gap: var(--sp-1);
    width: 100%;
    min-height: 0;
    padding: 0;
    text-align: left;
    background: none;
    border-radius: var(--radius);
  }
  .episode:hover { background: none; }
  .episode:hover .thumb { box-shadow: 0 0 0 2px var(--text-dim); }
  .next .thumb { box-shadow: 0 0 0 2px var(--accent); }
  .episode .title {
    margin-top: var(--sp-1);
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ep-subs { position: absolute; top: var(--sp-2); left: var(--sp-2); }
  .next-chip { position: absolute; left: var(--sp-2); bottom: var(--sp-3); }
  .thumb {
    position: relative;
    width: 100%;
    aspect-ratio: 16 / 9;
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--bg-raised);
    transition: box-shadow var(--t-fast);
  }
  .thumb img { width: 100%; height: 100%; object-fit: cover; }
  .progress { position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: var(--scrim); }
  .progress div { height: 100%; background: var(--accent); }
  .check {
    position: absolute; top: 8px; right: 8px; width: 24px; height: 24px; border-radius: var(--radius-pill);
    background: var(--accent-strong); display: grid; place-items: center;
  }

  .cast { display: flex; gap: var(--gap); overflow-x: auto; padding: 4px var(--pad-page) 8px; }
  .person { flex: none; width: 110px; text-align: center; }
  .face { width: 96px; height: 96px; margin: 0 auto 6px; border-radius: var(--radius-pill); overflow: hidden; background: var(--bg-raised); }
  .face img { width: 100%; height: 100%; object-fit: cover; }
  .name { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
</style>
