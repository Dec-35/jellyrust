<script lang="ts">
  import { report } from "../lib/report";
  // Background trailer for a detail page. The backend downloads it (yt-dlp)
  // while the banner shows; once it's ready it fades in over the banner at
  // low volume, and fades back out when it ends.
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";

  const DEFAULT_VOLUME = 0.15;
  const saved = Number(localStorage.getItem("trailerVolume") ?? DEFAULT_VOLUME);

  /** `load` resolves to the downloaded trailer's local URL (or null: none). */
  let { load, showing = $bindable(false) }: { load: () => Promise<string | null>; showing?: boolean } = $props();

  let src = $state<string | null>(null);
  let video = $state<HTMLVideoElement | null>(null);
  let paused = $state(false);
  let volume = $state(saved >= 0 && saved <= 1 ? saved : DEFAULT_VOLUME);

  $effect(() => {
    localStorage.setItem("trailerVolume", String(volume));
    if (video) video.volume = volume;
  });

  onMount(() => {
    let alive = true;
    load().then(
      (url) => alive && url && (src = url),
      (e) => console.warn("trailer:", e),
    );
    // Stop when the real playback starts or the window is hidden.
    const un = listen("now-playing", (e) => e.payload && video?.pause());
    const onvis = () => document.hidden && video?.pause();
    document.addEventListener("visibilitychange", onvis);
    return () => {
      alive = false;
      showing = false;
      void un.then((u) => u());
      document.removeEventListener("visibilitychange", onvis);
    };
  });

  function toggle() {
    if (!video) return;
    if (video.paused) void video.play();
    else video.pause();
  }
</script>

{#if src}
  <!-- svelte-ignore a11y_media_has_caption -->
  <video
    bind:this={video}
    class:visible={showing}
    {src}
    autoplay
    playsinline
    onloadedmetadata={() => video && (video.volume = volume)}
    onplaying={() => (showing = true)}
    onplay={() => (paused = false)}
    onpause={() => (paused = true)}
    onended={() => (showing = false)}
    onerror={() => {
      report("warning", "trailer", `video error ${video?.error?.code}: ${video?.error?.message}`);
      showing = false;
    }}
  ></video>
  <div class="shade" class:visible={showing}></div>
  {#if showing}
    <div class="controls">
      <div class="volume">
        <div class="well">
          <!-- Arrows adjust the slider rather than moving focus. -->
          <input type="range" min="0" max="1" step="0.05" bind:value={volume} data-nofocus aria-label="Trailer volume"
            onkeydown={(e) => e.key.startsWith("Arrow") && e.stopPropagation()}
            onpointerup={(e) => e.currentTarget.blur()} />
        </div>
      </div>
      <button class="pp" onclick={toggle} aria-label={paused ? "Play trailer" : "Pause trailer"}>
        {#if paused}
          <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5v14l11-7z" /></svg>
        {:else}
          <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 5h3.5v14H7zM13.5 5H17v14h-3.5z" /></svg>
        {/if}
      </button>
    </div>
  {/if}
{/if}

<style>
  video {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    /* Full width, only fading into the page at the bottom. */
    mask-image: linear-gradient(to bottom, #000 60%, transparent);
    opacity: 0;
    transition: opacity 0.8s ease;
    pointer-events: none;
  }
  video.visible { opacity: 1; }
  /* Keeps the title and buttons on the left readable over the picture. */
  .shade {
    position: absolute;
    inset: 0;
    background: linear-gradient(to right, var(--overlay), transparent 55%);
    opacity: 0;
    transition: opacity 0.8s ease;
    pointer-events: none;
  }
  .shade.visible { opacity: 1; }
  .controls {
    position: absolute;
    right: var(--pad-page);
    bottom: 24px;
    z-index: 1;
  }
  /* Sits on the button; the padding bridges the gap so hover isn't lost. */
  .volume {
    position: absolute;
    bottom: 100%;
    left: 0;
    right: 0;
    display: flex;
    justify-content: center;
    padding-bottom: var(--sp-2);
    opacity: 0;
    visibility: hidden;
    transition: opacity var(--t-med), visibility var(--t-med);
  }
  .controls:hover .volume, .volume:focus-within { opacity: 1; visibility: visible; }
  .well {
    position: relative;
    width: 40px;
    height: 120px;
    border: 1px solid var(--hairline);
    border-radius: var(--radius-pill);
    background: var(--scrim);
  }
  /* A horizontal slider turned upright: WebKit's own vertical one fills the
     track from the opposite end to the handle. */
  .well input {
    position: absolute;
    top: 50%;
    left: 50%;
    width: 96px;
    height: 24px;
    margin: 0; /* WebKit's default range margin would push it off centre */
    transform: translate(-50%, -50%) rotate(-90deg);
    accent-color: var(--accent);
    cursor: pointer;
  }
  .pp {
    width: 40px;
    height: 40px;
    padding: 0;
    display: grid;
    place-items: center;
    border-radius: var(--radius-pill);
    border: 1px solid var(--hairline);
    background: var(--scrim);
    opacity: 0.6;
    transition: opacity var(--t-med);
  }
  .pp:hover, .pp:focus-visible { opacity: 1; background: #000d; }
  .pp svg { width: 18px; height: 18px; fill: #fff; }
</style>
