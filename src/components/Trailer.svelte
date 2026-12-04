<script lang="ts">
  // Background trailer for a detail page. The backend downloads it (yt-dlp)
  // while the banner shows; once it's ready it fades in over the banner at
  // low volume, and fades back out when it ends.
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";

  const VOLUME = 0.15;

  /** `load` resolves to the downloaded trailer's path (or null: none). */
  let { load, showing = $bindable(false) }: { load: () => Promise<string | null>; showing?: boolean } = $props();

  let src = $state<string | null>(null);
  let video = $state<HTMLVideoElement | null>(null);
  let paused = $state(false);

  onMount(() => {
    let alive = true;
    load().then(
      (path) => alive && path && (src = convertFileSrc(path)),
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
    onloadedmetadata={() => video && (video.volume = VOLUME)}
    onplaying={() => (showing = true)}
    onplay={() => (paused = false)}
    onpause={() => (paused = true)}
    onended={() => (showing = false)}
    onerror={() => (showing = false)}
  ></video>
  {#if showing}
    <button class="pp" onclick={toggle} aria-label={paused ? "Play trailer" : "Pause trailer"}>
      {#if paused}
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5v14l11-7z" /></svg>
      {:else}
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 5h3.5v14H7zM13.5 5H17v14h-3.5z" /></svg>
      {/if}
    </button>
  {/if}
{/if}

<style>
  video {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    mask-image: linear-gradient(to bottom, #000 40%, transparent), linear-gradient(to right, #000 30%, transparent 85%);
    mask-composite: intersect;
    opacity: 0;
    transition: opacity 0.8s ease;
    pointer-events: none;
  }
  video.visible { opacity: 0.8; }
  .pp {
    position: absolute;
    right: var(--pad-page);
    bottom: 24px;
    z-index: 1;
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
