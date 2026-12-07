<script lang="ts">
  // App settings. Subtitle changes are saved for the signed-in user and
  // applied to the player immediately, so they can be tuned while watching.
  // Steppers and buttons (no sliders) keep every control usable with a gamepad.
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { api, errorText } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import ArrSettings from "../components/ArrSettings.svelte";
  import BazarrSettings from "../components/BazarrSettings.svelte";
  import { checkForUpdate, installUpdate, update as appUpdate } from "../lib/update.svelte";
  import type { ArrSummary, NowPlaying, SubtitleStyle } from "../lib/types";

  let style = $state<SubtitleStyle | null>(null);
  let defaults: SubtitleStyle | null = null;
  let autoplay = $state(true);
  let trailers = $state(true);
  let embedded = $state(true);
  let embeddedAvailable = $state(false);
  let tmdbConfigured = $state(false);
  let radarr = $state<ArrSummary | null>(null);
  let version = $state("");
  let sonarr = $state<ArrSummary | null>(null);
  let bazarr = $state<{ url: string; hasKey: boolean } | null>(null);
  let tmdbKey = $state("");
  let tmdbBusy = $state(false);
  let now = $state<NowPlaying | null>(null);

  const COLORS = [
    { name: "White", value: "#FFFFFF" },
    { name: "Yellow", value: "#FFE14D" },
    { name: "Light grey", value: "#D0D0D0" },
    { name: "Cyan", value: "#7FE8FF" },
    { name: "Green", value: "#9CFF8A" },
  ];
  const OUTLINE_COLORS = [
    { name: "Black", value: "#000000" },
    { name: "Dark grey", value: "#333333" },
    { name: "White", value: "#FFFFFF" },
  ];

  onMount(() => {
    api.appInfo().then((i) => (version = i.version), () => {});
    api.settings().then(
      (s) => {
        style = s.subtitleStyle;
        defaults = s.defaultSubtitleStyle;
        autoplay = s.autoplayNext;
        trailers = s.trailers;
        embedded = s.embeddedPlayer;
        embeddedAvailable = s.embeddedAvailable;
        tmdbConfigured = s.tmdbConfigured;
        radarr = s.radarr;
        sonarr = s.sonarr;
        bazarr = s.bazarr;
        now = s.nowPlaying;
      },
      (e) => toast.show(errorText(e)),
    );
    const un = listen<NowPlaying | null>("now-playing", (e) => (now = e.payload));
    return () => void un.then((u) => u());
  });

  // Saves run one after another so the last change always wins.
  let queue = Promise.resolve();
  function update(patch: Partial<SubtitleStyle>) {
    if (!style) return;
    style = { ...style, ...patch };
    const next = $state.snapshot(style);
    queue = queue.then(() =>
      api.setSubtitleStyle(next).then(
        () => {},
        (e) => toast.show(errorText(e)),
      ),
    );
  }

  const round = (v: number, step: number) => Math.round(v / step) * step;
  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

  function step(key: "scale" | "outline" | "position" | "backgroundOpacity", by: number, lo: number, hi: number) {
    if (!style) return;
    update({ [key]: clamp(round(style[key] + by, Math.abs(by)), lo, hi) });
  }

  async function saveTmdb(key: string) {
    tmdbBusy = true;
    try {
      await api.setTmdbKey(key);
      tmdbConfigured = !!key.trim();
      tmdbKey = "";
      toast.show(tmdbConfigured ? "TMDB key saved" : "TMDB key removed", 2500);
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      tmdbBusy = false;
    }
  }

  function setEmbedded(v: boolean) {
    embedded = v;
    api.setEmbeddedPlayer(v).catch((e) => toast.show(errorText(e)));
  }

  function setTrailers(v: boolean) {
    trailers = v;
    api.setTrailers(v).catch((e) => toast.show(errorText(e)));
  }

  function setAutoplay(v: boolean) {
    autoplay = v;
    api.setAutoplay(v).catch((e) => toast.show(errorText(e)));
  }

  function shiftDelay(by: number) {
    if (!now) return;
    const next = by === 0 ? 0 : Math.round((now.delay + by) * 10) / 10;
    api.setSubtitleDelay(next).catch((e) => toast.show(errorText(e)));
  }

  const pct = (v: number) => `${Math.round(v * 100)}%`;
  const delayText = (d: number) => (d === 0 ? "0 s" : `${d > 0 ? "+" : ""}${d.toFixed(1)} s`);

  function rgba(hex: string, alpha: number) {
    const n = parseInt(hex.slice(1), 16);
    return `rgba(${n >> 16}, ${(n >> 8) & 255}, ${n & 255}, ${alpha})`;
  }

  // Preview, laid out like mpv at 1080p (font 44, outline in the same units).
  let previewCss = $derived.by(() => {
    if (!style) return "";
    const u = (px: number) => `calc(${px} / 1080 * 100cqh)`;
    const box = style.background === "box";
    return [
      `font-size: ${u(44 * style.scale)}`,
      `color: ${style.color}`,
      `-webkit-text-stroke: ${u(style.outline * 2 * style.scale)} ${style.outlineColor}`,
      `background: ${box ? rgba("#000000", style.backgroundOpacity) : "transparent"}`,
      `text-shadow: ${box ? "none" : `0 ${u(2)} ${u(4)} #00000080`}`,
    ].join("; ");
  });
</script>

<div class="settings">
  <h1>Settings</h1>

  <section>
    <h2>Playback</h2>
    <div class="row">
      <span>Play the next episode automatically</span>
      <button
        class="switch"
        role="switch"
        aria-checked={autoplay}
        aria-label="Autoplay next episode"
        onclick={() => setAutoplay(!autoplay)}
        data-autofocus
      ></button>
    </div>
    <div class="row">
      <span>Trailers on detail pages</span>
      <button
        class="switch"
        role="switch"
        aria-checked={trailers}
        aria-label="Trailers on detail pages"
        onclick={() => setTrailers(!trailers)}
      ></button>
    </div>
    {#if embeddedAvailable}
      <div class="row">
        <span>Play inside the app window</span>
        <button
          class="switch"
          role="switch"
          aria-checked={embedded}
          aria-label="Play inside the app window"
          onclick={() => setEmbedded(!embedded)}
        ></button>
      </div>
      <p class="dim small note">HDR videos always open in mpv's own window, which keeps HDR intact.</p>
    {/if}
  </section>

  <section>
    <h2>TMDB</h2>
    <p class="dim small note">
      Powers recommendations and lets search show movies and shows that aren't in your library. Use a free API key
      or read access token from themoviedb.org → Settings → API. It's kept in your system keyring. This product uses
      the TMDB API but is not endorsed or certified by TMDB.
    </p>
    <div class="row">
      <span>API key</span>
      {#if tmdbConfigured}
        <span class="status-ok">Configured</span>
        <button onclick={() => saveTmdb("")} disabled={tmdbBusy}>Remove</button>
      {:else}
        <input
          class="key"
          type="password"
          placeholder="API key or read access token"
          bind:value={tmdbKey}
          autocomplete="off"
          onkeydown={(e) => e.key === "Enter" && tmdbKey.trim() && saveTmdb(tmdbKey)}
        />
        <button class="primary" onclick={() => saveTmdb(tmdbKey)} disabled={tmdbBusy || !tmdbKey.trim()}>
          {tmdbBusy ? "Checking…" : "Save"}
        </button>
      {/if}
    </div>
  </section>

  {#if radarr}<ArrSettings service="radarr" summary={radarr} />{/if}
  {#if sonarr}<ArrSettings service="sonarr" summary={sonarr} />{/if}
  {#if bazarr}<BazarrSettings summary={bazarr} />{/if}

  {#if style}
    <section>
      <h2>Subtitles</h2>
      <p class="dim small">
        Saved for your account and applied to the player right away, so you can adjust them while watching.
      </p>

      <div class="preview" aria-hidden="true">
        <div class="line" style="--t: {style.position / 100}">
          <span style={previewCss}>This is how subtitles will look.<br />Second line of dialogue.</span>
        </div>
      </div>

      <div class="row">
        <span>Size</span>
        <div class="stepper">
          <button onclick={() => step("scale", -0.1, 0.5, 3)} aria-label="Smaller">−</button>
          <output>{pct(style.scale)}</output>
          <button onclick={() => step("scale", 0.1, 0.5, 3)} aria-label="Bigger">+</button>
        </div>
      </div>

      <div class="row">
        <span>Text color</span>
        <div class="choices">
          {#each COLORS as c (c.value)}
            <button
              class="swatch"
              class:active={style.color === c.value}
              style="--c: {c.value}"
              onclick={() => update({ color: c.value })}
              aria-label={c.name}
              title={c.name}
            ></button>
          {/each}
        </div>
      </div>

      <div class="row">
        <span>Outline</span>
        <div class="stepper">
          <button onclick={() => step("outline", -0.5, 0, 8)} aria-label="Thinner">−</button>
          <output>{style.outline === 0 ? "None" : style.outline.toFixed(1)}</output>
          <button onclick={() => step("outline", 0.5, 0, 8)} aria-label="Thicker">+</button>
        </div>
        <div class="choices">
          {#each OUTLINE_COLORS as c (c.value)}
            <button
              class="swatch"
              class:active={style.outlineColor === c.value}
              style="--c: {c.value}"
              onclick={() => update({ outlineColor: c.value })}
              aria-label="{c.name} outline"
              title="{c.name} outline"
            ></button>
          {/each}
        </div>
      </div>

      <div class="row">
        <span>Background</span>
        <div class="toggle" role="group" aria-label="Background">
          <button class:active={style.background === "none"} onclick={() => update({ background: "none" })}>None</button>
          <button class:active={style.background === "box"} onclick={() => update({ background: "box" })}>Box</button>
        </div>
        {#if style.background === "box"}
          <div class="stepper">
            <button onclick={() => step("backgroundOpacity", -0.1, 0, 1)} aria-label="More transparent">−</button>
            <output>{pct(style.backgroundOpacity)}</output>
            <button onclick={() => step("backgroundOpacity", 0.1, 0, 1)} aria-label="More opaque">+</button>
          </div>
        {/if}
      </div>

      <div class="row">
        <span>Vertical position</span>
        <div class="stepper">
          <button onclick={() => step("position", -5, 0, 100)} aria-label="Higher">↑</button>
          <output>{style.position === 100 ? "Bottom" : `${Math.round(style.position)}%`}</output>
          <button onclick={() => step("position", 5, 0, 100)} aria-label="Lower">↓</button>
        </div>
      </div>

      <div class="row">
        <span>Styled subtitles (ASS)</span>
        <div class="toggle" role="group" aria-label="ASS subtitles">
          <button class:active={!style.overrideAss} onclick={() => update({ overrideAss: false })}>Keep their style</button>
          <button class:active={style.overrideAss} onclick={() => update({ overrideAss: true })}>Use mine</button>
        </div>
      </div>
      <p class="dim small note">
        Anime and fansubs often come as ASS with their own fonts, signs and karaoke. “Keep their style” only resizes
        them; “Use mine” applies everything above but flattens signs. Image subtitles (PGS, VobSub) can only be resized
        and moved.
      </p>

      <div class="row">
        <span></span>
        <button onclick={() => defaults && update(structuredClone(defaults))}>Reset subtitle style</button>
      </div>
    </section>
  {/if}

  <section>
    <h2>Subtitle delay</h2>
    {#if now}
      <p class="small">
        Now playing: <strong>{now.title}</strong>
        {#if !now.subtitlesOn}<span class="dim">· subtitles are off</span>
        {:else if now.imageSubtitles}<span class="dim">· image subtitles: only size and position apply</span>{/if}
      </p>
      <div class="row">
        <span>Delay</span>
        <div class="stepper">
          <button onclick={() => shiftDelay(-0.1)} aria-label="Earlier">−</button>
          <output>{delayText(now.delay)}</output>
          <button onclick={() => shiftDelay(0.1)} aria-label="Later">+</button>
        </div>
        <button onclick={() => shiftDelay(0)} disabled={now.delay === 0}>Reset</button>
      </div>
      <p class="dim small note">
        Saved for “{now.delayTitle}”{now.delayTitle !== now.title ? " (all its episodes)" : ""}. In the player,
        <kbd>z</kbd> / <kbd>x</kbd> do the same. “+” shows subtitles later.
      </p>
    {:else}
      <p class="dim small">
        Start something to adjust its subtitle timing. The delay is remembered per movie or show. In the player,
        <kbd>z</kbd> / <kbd>x</kbd> shift it by 0.1 s.
      </p>
    {/if}
  </section>
  <section>
    <h2>About</h2>
    <div class="row">
      <span>Version</span>
      <span>JellyRust {version}</span>
      {#if appUpdate.phase === "available" && appUpdate.info}
        <button class="primary" onclick={installUpdate}>Update to {appUpdate.info.version}</button>
      {:else if appUpdate.phase === "downloading"}
        <span class="dim small">Downloading… {Math.round(appUpdate.progress * 100)}%</span>
      {:else if appUpdate.phase === "opened"}
        <span class="dim small">Opened the installer: confirm it, then restart JellyRust.</span>
      {:else}
        <button onclick={() => checkForUpdate(true)} disabled={appUpdate.phase === "checking"}>
          {appUpdate.phase === "checking" ? "Checking…" : "Check for updates"}
        </button>
        {#if appUpdate.checkedUpToDate}<span class="status-ok">Up to date</span>{/if}
        {#if appUpdate.phase === "error"}<span class="error small">{appUpdate.error}</span>{/if}
      {/if}
    </div>
  </section>
</div>

<style>
  .settings { padding: 0 var(--pad-page); max-width: 900px; }
  h1 { font-size: var(--fs-xl); margin: 0 0 var(--sp-5); }
  h2 { font-size: var(--fs-lg); margin: 0 0 8px; }
  section { margin-bottom: 36px; }
  .small { font-size: var(--fs-sm); }
  .note { max-width: 70ch; margin: var(--sp-1) 0 var(--sp-3); }

  .row { display: flex; align-items: center; flex-wrap: wrap; gap: 10px 16px; min-height: 48px; }
  .row > span:first-child { width: 200px; color: var(--text-dim); }
  .choices { display: flex; gap: var(--sp-2); flex-wrap: wrap; }
  .key { width: 360px; max-width: 100%; }

  /* Stepper: the field recipe with − / + inside. */
  .stepper {
    display: inline-flex;
    align-items: center;
    height: var(--control-h);
    padding: 3px;
    background: var(--field-bg);
    border: 1px solid var(--field-border);
    border-radius: var(--radius);
  }
  .stepper button { width: 34px; height: 100%; min-height: 0; padding: 0; background: none; border-radius: var(--radius-sm); }
  .stepper button:hover { background: var(--bg-hover); }
  .stepper output { min-width: 72px; text-align: center; font-variant-numeric: tabular-nums; font-size: var(--fs-sm); }

  .swatch {
    width: var(--control-h);
    height: var(--control-h);
    padding: 0;
    border-radius: var(--radius-pill);
    background: var(--c);
    border: 2px solid var(--border);
  }
  .swatch:hover { background: var(--c); }
  .choices .swatch.active { background: var(--c); border-color: var(--accent); box-shadow: 0 0 0 2px var(--accent); }

  .preview {
    container-type: size;
    position: relative;
    aspect-ratio: 16 / 9;
    max-width: 640px;
    margin: 12px 0 20px;
    border-radius: var(--radius);
    overflow: hidden;
    background:
      radial-gradient(circle at 30% 35%, #6a8fb8 0, transparent 45%),
      radial-gradient(circle at 75% 60%, #c8a46a 0, transparent 40%),
      linear-gradient(160deg, #2b3a4f, #50483c);
  }
  .line {
    position: absolute;
    left: 50%;
    /* sub-pos: 0 = top edge, 100 = bottom with a small margin */
    top: calc(var(--t) * 94% + 3%);
    transform: translate(-50%, calc(var(--t) * -100%));
    width: max-content;
    max-width: 90%;
    text-align: center;
    line-height: 1.25;
    font-family: sans-serif;
    font-weight: 600;
  }
  .line span {
    paint-order: stroke fill;
    padding: 0 0.25em;
    box-decoration-break: clone;
    -webkit-box-decoration-break: clone;
  }
  kbd {
    border: 1px solid var(--text-dim);
    border-radius: var(--radius-sm);
    padding: 0 5px;
    font-size: var(--fs-xs);
  }
</style>
