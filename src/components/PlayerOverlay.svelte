<script lang="ts">
  // The player controls, drawn over the video while mpv plays inside the
  // window: title and Back on top, seek bar and buttons at the bottom,
  // Skip intro / Next episode bottom right. They fade out after a few
  // seconds without movement while playing, with the cursor. Keys go to mpv
  // (all its shortcuts keep working); the mouse is handled here.
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import AudioLines from "@lucide/svelte/icons/audio-lines";
  import Captions from "@lucide/svelte/icons/captions";
  import Check from "@lucide/svelte/icons/check";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import ListVideo from "@lucide/svelte/icons/list-video";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import Maximize from "@lucide/svelte/icons/maximize";
  import Minimize from "@lucide/svelte/icons/minimize";
  import Pause from "@lucide/svelte/icons/pause";
  import Play from "@lucide/svelte/icons/play";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import RotateCw from "@lucide/svelte/icons/rotate-cw";
  import SkipForward from "@lucide/svelte/icons/skip-forward";
  import Volume1 from "@lucide/svelte/icons/volume-1";
  import Volume2 from "@lucide/svelte/icons/volume-2";
  import VolumeX from "@lucide/svelte/icons/volume-x";
  import { onMount } from "svelte";
  import { api, errorText } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import EpisodesMenu from "./EpisodesMenu.svelte";
  import { mpvKey } from "../lib/mpvInput";
  import { clock, mpv, player, startPlayerEvents, trackLabel, type Track } from "../lib/player.svelte";
  import type { Quality } from "../lib/types";
  import { ui } from "../lib/ui.svelte";

  const IDLE_MS = 3000;
  const SEEK_STEP = 10;

  let idle = $state(false);
  let idleTimer = 0;
  let menu = $state<"episodes" | "audio" | "subs" | "settings" | null>(null);
  // Seek bar: where the pointer is (0..1) and whether it's dragging.
  let hover = $state<number | null>(null);
  let dragging = $state(false);
  let bar = $state<HTMLDivElement>();
  // Position redrawn every frame while playing.
  let now = $state(0);
  // Key name sent on keydown, by physical key, so keyup matches.
  const down = new Map<string, string>();

  const shown = $derived(!idle || player.paused || menu !== null || dragging || player.button !== null);
  const duration = $derived(player.duration);
  const shownTime = $derived(dragging && hover !== null ? hover * duration : now);
  const played = $derived(duration ? Math.min(shownTime / duration, 1) : 0);
  const buffered = $derived(duration ? Math.min((player.position + player.cached) / duration, 1) : 0);
  const subOff = $derived(!player.subs.some((t) => t.selected));

  // Time display: position / length, or when it ends (24 h). Clicking
  // switches; the choice is remembered.
  const TIME_KEY = "player.time";
  let showEnd = $state(localStorage.getItem(TIME_KEY) === "end");
  function toggleTime() {
    showEnd = !showEnd;
    localStorage.setItem(TIME_KEY, showEnd ? "end" : "position");
  }
  const endsAt = $derived.by(() => {
    const at = new Date(Date.now() + Math.max(duration - shownTime, 0) * 1000);
    return `${String(at.getHours()).padStart(2, "0")}:${String(at.getMinutes()).padStart(2, "0")}`;
  });

  function wake() {
    idle = false;
    clearTimeout(idleTimer);
    idleTimer = window.setTimeout(() => (idle = true), IDLE_MS);
  }

  // Play/pause at once, shown before mpv confirms (its pause event then
  // settles the state).
  function togglePause() {
    const paused = !player.paused;
    player.paused = paused;
    mpv("set_property", "pause", paused);
  }

  // Press on the picture: play/pause, on the press itself rather than the
  // release. A double click toggles twice (so pause ends as it was) and
  // goes full screen, as on YouTube.
  function onstagedown(e: PointerEvent) {
    if (e.button !== 0) return;
    if (menu) {
      menu = null;
      return;
    }
    togglePause();
  }
  function onstagedblclick() {
    mpv("cycle", "fullscreen");
  }

  function onwheel(e: WheelEvent) {
    wake();
    // Menus scroll; elsewhere the wheel sets the volume.
    if (e.target instanceof Element && e.target.closest(".player-menu")) return;
    e.preventDefault();
    if (e.deltaY) mpv("add", "volume", e.deltaY < 0 ? 5 : -5);
  }

  // Seek bar.
  const fraction = (e: PointerEvent) => {
    const r = bar!.getBoundingClientRect();
    return Math.min(Math.max((e.clientX - r.left) / r.width, 0), 1);
  };
  function onbardown(e: PointerEvent) {
    if (e.button !== 0 || !duration) return;
    bar!.setPointerCapture(e.pointerId);
    dragging = true;
    hover = fraction(e);
  }
  function onbarmove(e: PointerEvent) {
    hover = fraction(e);
  }
  function onbarup(e: PointerEvent) {
    if (!dragging) return;
    dragging = false;
    const t = fraction(e) * duration;
    // Show the new position at once; mpv confirms shortly.
    player.position = now = t;
    player.positionAt = performance.now();
    mpv("seek", t, "absolute");
  }

  function skip(by: number) {
    mpv("seek", by, "relative");
  }

  function pick(kind: "audio" | "subs", t: Track | null) {
    mpv("set_property", kind === "audio" ? "aid" : "sid", t ? t.id : "no");
    menu = null;
  }

  // Quality: saved, then the same item restarts where it is, with the same
  // audio and subtitles (in Jellyfin's stream indexes).
  async function setQuality(quality: Quality) {
    menu = null;
    const item = player.item;
    if (!item || quality === item.quality) return;
    const direct = item.quality === "original";
    const audio = player.audio.find((t) => t.selected);
    const sub = player.subs.find((t) => t.selected);
    const external = sub && item.externalSubs.find((s) => s.url === sub["external-filename"]);
    // In a transcode the audio is the one it was started with; a burned-in
    // image subtitle isn't a track mpv knows.
    const audioIndex = (direct ? audio?.["ff-index"] : undefined) ?? item.audioIndex ?? undefined;
    const burned =
      !direct && item.subtitleIndex != null && item.subtitleIndex >= 0 && !item.externalSubs.some((s) => s.index === item.subtitleIndex);
    const subtitleIndex = external ? external.index : sub ? sub["ff-index"] : burned ? item.subtitleIndex! : -1;
    try {
      await api.setQuality(quality);
      await api.play(item.itemId, { audioIndex, subtitleIndex, startSeconds: player.now(performance.now()) });
    } catch (e) {
      toast.show(errorText(e));
    }
  }

  // Another episode replaces this one in the same player.
  function playEpisode(id: string) {
    menu = null;
    api.play(id).catch((e) => toast.show(errorText(e)));
  }

  // The button reacts to Enter in mpv (bound by the app while it shows).
  function pressButton() {
    mpv("keypress", "ENTER");
  }

  // Keys: Escape closes a menu here; everything else goes to mpv.
  function onkey(e: KeyboardEvent) {
    if (!ui.playing) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    wake();
    if (e.type === "keydown") {
      if (e.key === "Escape" && menu) {
        menu = null;
        return;
      }
      if (e.repeat) return; // mpv repeats held keys itself
      const name = mpvKey(e);
      if (!name) return;
      down.set(e.code, name);
      mpv("keydown", name);
    } else {
      const name = down.get(e.code);
      if (!name) return;
      down.delete(e.code);
      mpv("keyup", name);
    }
  }

  // Focus left the window mid-press: release everything.
  function onblur() {
    if (down.size) mpv("keyup");
    down.clear();
  }

  // Smooth position between mpv's updates.
  $effect(() => {
    if (!ui.playing) return;
    let raf = 0;
    const tick = () => {
      now = player.now(performance.now());
      raf = requestAnimationFrame(tick);
    };
    tick();
    return () => cancelAnimationFrame(raf);
  });

  $effect(() => {
    if (ui.playing) {
      menu = null;
      wake();
    }
  });

  onMount(() => {
    const stop = startPlayerEvents();
    window.addEventListener("keydown", onkey, true);
    window.addEventListener("keyup", onkey, true);
    window.addEventListener("blur", onblur);
    return () => {
      stop();
      window.removeEventListener("keydown", onkey, true);
      window.removeEventListener("keyup", onkey, true);
      window.removeEventListener("blur", onblur);
      clearTimeout(idleTimer);
    };
  });
</script>

{#if ui.playing}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="player" class:idle={!shown} onpointermove={wake} {onwheel} oncontextmenu={(e) => e.preventDefault()}>
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div class="stage" onpointerdown={onstagedown} ondblclick={onstagedblclick}></div>

    {#if player.buffering}
      <div class="center" aria-label="Loading"><LoaderCircle size={56} strokeWidth={1.5} class="spin" /></div>
    {:else if player.paused}
      <div class="center" aria-hidden="true">
        <div class="paused"><Pause size={72} strokeWidth={1.25} fill="currentColor" /></div>
      </div>
    {/if}

    <header class="top">
      <button class="icon-btn" onclick={() => mpv("quit")} aria-label="Back" title="Back">
        <ArrowLeft size={24} />
      </button>
      <span class="title">{player.title}</span>
    </header>

    {#if player.button}
      {@const b = player.button}
      <button class="action" style:--fill={b.fill} onclick={pressButton}>
        {#if b.kind === "next"}<SkipForward size={18} /> Next episode{:else}Skip intro{/if}
      </button>
    {/if}

    <footer class="bottom">
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="seek"
        class:active={dragging}
        bind:this={bar}
        onpointerdown={onbardown}
        onpointermove={onbarmove}
        onpointerup={onbarup}
        onpointerleave={() => !dragging && (hover = null)}
      >
        <div class="track">
          <div class="cached" style:width="{buffered * 100}%"></div>
          <div class="played" style:width="{played * 100}%"></div>
          {#each player.chapters as c, i (i)}
            {#if c.time > 0 && duration}
              <span class="tick" style:left="{(c.time / duration) * 100}%"></span>
            {/if}
          {/each}
        </div>
        <div class="thumb" style:left="{played * 100}%"></div>
        {#if hover !== null && duration}
          {@const chapter = player.chapters.filter((c) => c.time <= hover! * duration).at(-1)}
          <div class="tip" style:left="{hover * 100}%">
            {#if chapter?.title}<span class="dim">{chapter.title}</span>{/if}
            {clock(hover * duration)}
          </div>
        {/if}
      </div>

      <div class="row">
        <button class="icon-btn" onclick={togglePause} aria-label={player.paused ? "Play" : "Pause"}>
          {#if player.paused}<Play size={26} fill="currentColor" />{:else}<Pause size={26} fill="currentColor" />{/if}
        </button>
        <button class="icon-btn" onclick={() => skip(-SEEK_STEP)} aria-label="Back 10 seconds" title="Back 10 seconds">
          <RotateCcw size={22} />
        </button>
        <button class="icon-btn" onclick={() => skip(SEEK_STEP)} aria-label="Forward 10 seconds" title="Forward 10 seconds">
          <RotateCw size={22} />
        </button>
        {#if player.item?.nextId}
          {@const next = player.item.nextId}
          <button class="icon-btn" onclick={() => playEpisode(next)} aria-label="Next episode" title="Next episode">
            <SkipForward size={22} />
          </button>
        {/if}
        <div class="volume">
          <button class="icon-btn" onclick={() => mpv("cycle", "mute")} aria-label={player.muted ? "Unmute" : "Mute"}>
            {#if player.muted || player.volume === 0}<VolumeX size={22} />
            {:else if player.volume < 50}<Volume1 size={22} />
            {:else}<Volume2 size={22} />{/if}
          </button>
          <input
            type="range"
            min="0"
            max="100"
            step="1"
            value={player.muted ? 0 : player.volume}
            oninput={(e) => {
              if (player.muted) mpv("set_property", "mute", false);
              mpv("set_property", "volume", Number(e.currentTarget.value));
            }}
            aria-label="Volume"
          />
        </div>
        <button
          class="time"
          onclick={toggleTime}
          title={showEnd ? "Show position" : "Show when it finishes"}
          aria-label={showEnd ? `Finishes at ${endsAt}. Show position` : `${clock(shownTime)} of ${clock(duration)}. Show when it finishes`}
        >
          {#if showEnd && duration}
            Finishes at {endsAt}
          {:else}
            {clock(shownTime)} <span class="dim">/ {clock(duration)}</span>
          {/if}
        </button>
        <span class="spacer"></span>

        {#if player.item?.seriesId}
          {@const item = player.item}
          <div class="anchor">
            <button
              class="icon-btn"
              class:on={menu === "episodes"}
              onclick={() => (menu = menu === "episodes" ? null : "episodes")}
              aria-label="Episodes"
              title="Episodes"
              aria-haspopup="menu"
              aria-expanded={menu === "episodes"}
            >
              <ListVideo size={22} />
            </button>
            {#if menu === "episodes"}
              <EpisodesMenu seriesId={item.seriesId!} seasonId={item.seasonId ?? null} itemId={item.itemId} onpick={playEpisode} />
            {/if}
          </div>
        {/if}
        {#if player.subs.length}
          <div class="anchor">
            <button
              class="icon-btn"
              class:on={menu === "subs"}
              onclick={() => (menu = menu === "subs" ? null : "subs")}
              aria-label="Subtitles"
              title="Subtitles"
              aria-haspopup="menu"
              aria-expanded={menu === "subs"}
            >
              <Captions size={22} />
            </button>
            {#if menu === "subs"}
              <div class="player-menu" role="menu">
                <div class="pm-head">Subtitles</div>
                <button role="menuitemradio" aria-checked={subOff} class:current={subOff} onclick={() => pick("subs", null)}>
                  <span class="pm-mark">{#if subOff}<Check size={18} />{/if}</span>
                  <span class="pm-label">Off</span>
                </button>
                {#each player.subs as t (t.id)}
                  <button role="menuitemradio" aria-checked={!!t.selected} class:current={t.selected} onclick={() => pick("subs", t)}>
                    <span class="pm-mark">{#if t.selected}<Check size={18} />{/if}</span>
                    <span class="pm-label">{trackLabel(t)}</span>
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
        {#if player.audio.length > 1}
          <div class="anchor">
            <button
              class="icon-btn"
              class:on={menu === "audio"}
              onclick={() => (menu = menu === "audio" ? null : "audio")}
              aria-label="Audio"
              title="Audio"
              aria-haspopup="menu"
              aria-expanded={menu === "audio"}
            >
              <AudioLines size={22} />
            </button>
            {#if menu === "audio"}
              <div class="player-menu" role="menu">
                <div class="pm-head">Audio</div>
                {#each player.audio as t (t.id)}
                  <button role="menuitemradio" aria-checked={!!t.selected} class:current={t.selected} onclick={() => pick("audio", t)}>
                    <span class="pm-mark">{#if t.selected}<Check size={18} />{/if}</span>
                    <span class="pm-label">{trackLabel(t)}</span>
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
        {#if player.item?.qualities?.length}
          {@const item = player.item}
          <div class="anchor">
            <button
              class="icon-btn"
              class:on={menu === "settings"}
              onclick={() => (menu = menu === "settings" ? null : "settings")}
              aria-label="Settings"
              title="Settings"
              aria-haspopup="menu"
              aria-expanded={menu === "settings"}
            >
              <SettingsIcon size={22} />
            </button>
            {#if menu === "settings"}
              <div class="player-menu" role="menu">
                <div class="pm-head">Quality</div>
                {#each item.qualities as q (q.key)}
                  {@const current = q.key === item.quality}
                  <button role="menuitemradio" aria-checked={current} class:current onclick={() => setQuality(q.key)}>
                    <span class="pm-mark">{#if current}<Check size={18} />{/if}</span>
                    <span class="pm-label">{q.label}</span>
                    <span class="pm-meta">{q.detail}</span>
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
        <button
          class="icon-btn"
          onclick={() => mpv("cycle", "fullscreen")}
          aria-label={player.fullscreen ? "Exit full screen" : "Full screen"}
          title={player.fullscreen ? "Exit full screen" : "Full screen"}
        >
          {#if player.fullscreen}<Minimize size={22} />{:else}<Maximize size={22} />{/if}
        </button>
      </div>
    </footer>
  </div>
{/if}

<style>
  .player {
    position: fixed;
    inset: 0;
    z-index: var(--z-dialog);
    color: var(--text);
    user-select: none;
  }
  .player.idle {
    cursor: none;
  }
  .stage {
    position: absolute;
    inset: 0;
  }

  .top,
  .bottom {
    position: absolute;
    left: 0;
    right: 0;
    padding: var(--sp-4) var(--sp-6);
    transition: opacity var(--t-med);
  }
  .top {
    top: 0;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding-bottom: var(--sp-7);
    background: linear-gradient(to bottom, var(--scrim), transparent);
  }
  .bottom {
    bottom: 0;
    padding-top: var(--sp-7);
    background: linear-gradient(to top, var(--scrim), transparent);
  }
  .idle .top,
  .idle .bottom {
    opacity: 0;
    pointer-events: none;
  }
  .title {
    font-size: var(--fs-lg);
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Over video: icons in the text colour, a light hover. */
  .player button.icon-btn {
    color: var(--text);
  }
  .player button.icon-btn:hover,
  .player button.icon-btn.on {
    background: var(--overlay);
  }

  .center {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    pointer-events: none;
    color: var(--text);
  }
  /* Big pause sign over the still picture: a light disc and a nearly
     opaque sign with a soft dark shadow, so it stands out on bright frames
     as well as dark ones. (No backdrop blur: the video is drawn below the
     page, out of its reach.) */
  .paused {
    display: grid;
    place-items: center;
    width: 136px;
    height: 136px;
    border-radius: 50%;
    background: color-mix(in srgb, var(--text) 18%, transparent);
    color: var(--text);
    box-shadow: var(--shadow-2);
    animation: appear var(--t-fast) ease-out;
  }
  .paused :global(svg) {
    filter: drop-shadow(0 1px 2px rgb(0 0 0 / 0.5)) drop-shadow(0 2px 10px rgb(0 0 0 / 0.35));
  }
  @keyframes appear {
    from {
      opacity: 0;
      transform: scale(0.9);
    }
  }

  /* Seek bar: a 4px line that grows on hover; tall hit area. */
  .seek {
    position: relative;
    height: 20px;
    display: flex;
    align-items: center;
    cursor: pointer;
    touch-action: none;
  }
  .track {
    position: relative;
    flex: 1;
    height: 4px;
    border-radius: var(--radius-pill);
    background: var(--hairline);
    overflow: hidden;
    transition: height var(--t-fast);
  }
  .seek:hover .track,
  .seek.active .track {
    height: 6px;
  }
  .cached,
  .played {
    position: absolute;
    inset: 0 auto 0 0;
  }
  .cached {
    background: var(--text-dim);
    opacity: 0.45;
  }
  .played {
    background: var(--accent);
  }
  .tick {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: var(--scrim);
  }
  .thumb {
    position: absolute;
    top: 50%;
    width: 14px;
    height: 14px;
    margin: -7px 0 0 -7px;
    border-radius: 50%;
    background: var(--accent);
    transform: scale(0);
    transition: transform var(--t-fast);
  }
  .seek:hover .thumb,
  .seek.active .thumb {
    transform: scale(1);
  }
  .tip {
    position: absolute;
    bottom: calc(100% + var(--sp-2));
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: var(--sp-1) var(--sp-2);
    border-radius: var(--radius-sm);
    background: var(--bg-raised);
    box-shadow: var(--shadow-1);
    font-size: var(--fs-sm);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    pointer-events: none;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    margin-top: var(--sp-2);
  }
  .spacer {
    flex: 1;
  }
  /* Text button: no surface until hovered. */
  .time {
    margin-left: var(--sp-2);
    padding: 0 var(--sp-3);
    gap: var(--sp-1);
    background: none;
    border-radius: var(--radius-pill);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .time:hover {
    background: var(--overlay);
  }
  .volume {
    display: flex;
    align-items: center;
  }
  .volume input {
    width: 0;
    opacity: 0;
    accent-color: var(--accent);
    transition: width var(--t-med), opacity var(--t-med);
  }
  .volume:hover input,
  .volume:focus-within input {
    width: 96px;
    opacity: 1;
  }

  /* Skip intro / Next episode: fills left to right during the countdown. */
  .action {
    position: absolute;
    right: var(--sp-6);
    bottom: 120px;
    gap: var(--sp-2);
    min-height: var(--control-h-lg);
    padding: 0 var(--sp-5);
    font-weight: 600;
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background:
      linear-gradient(to right, var(--accent) calc(var(--fill) * 100%), transparent 0),
      var(--bg-raised);
    box-shadow: var(--shadow-2);
  }

  /* Track and episode menus: .player-menu in styles.css. */
  .anchor {
    position: relative;
  }
</style>
