<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { access } from "./lib/access.svelte";
  import { api, errorText } from "./lib/api";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import DownloadIcon from "@lucide/svelte/icons/download";
  import ListChecks from "@lucide/svelte/icons/list-checks";
  import House from "@lucide/svelte/icons/house";
  import SearchIcon from "@lucide/svelte/icons/search";
  import ContextMenu from "./components/ContextMenu.svelte";
  import PlayerOverlay from "./components/PlayerOverlay.svelte";
  import UpdateBanner from "./components/UpdateBanner.svelte";
  import UserMenu from "./components/UserMenu.svelte";
  import { checkForUpdate } from "./lib/update.svelte";
  import { moveFocus, type Direction } from "./lib/focus";
  import { menu, openMenuForFocused } from "./lib/menu.svelte";
  import { startGamepad } from "./lib/gamepad";
  import { nav } from "./lib/router.svelte";
  import { savedThenFresh } from "./lib/snapshot";
  import { taste } from "./lib/taste.svelte";
  import { toast } from "./lib/toast.svelte";
  import type { BaseItem, PlayOptions, SessionInfo, TmdbItem } from "./lib/types";
  import { data, ui } from "./lib/ui.svelte";
  import Detail from "./views/Detail.svelte";
  import Downloads from "./views/Downloads.svelte";
  import Home from "./views/Home.svelte";
  import Library from "./views/Library.svelte";
  import Login from "./views/Login.svelte";
  import Requests from "./views/Requests.svelte";
  import Search from "./views/Search.svelte";
  import Settings from "./views/Settings.svelte";
  import TmdbDetail from "./views/TmdbDetail.svelte";

  let booted = $state(false);
  let session = $state<SessionInfo | null>(null);
  let views = $state<BaseItem[]>([]);
  // Only video libraries get a header button (music/books aren't supported).
  const movies = $derived(views.find((v) => v.collectionType === "movies"));
  const shows = $derived(views.find((v) => v.collectionType === "tvshows"));
  let fullscreen = false;

  onMount(() => {
    api.appInfo().then((i) => {
      ui.tv = i.tv;
      fullscreen = i.tv;
    });
    api
      .restoreSession()
      .then((s) => (session = s), (e) => toast.show(errorText(e)))
      .finally(() => (booted = true));
    // Quietly look for a new release once things have settled.
    const updateTimer = setTimeout(() => checkForUpdate(), 5000);
    startGamepad({
      back: () => (menu.current ? menu.close() : nav.back()),
      fullscreen: toggleFullscreen,
      menu: openMenuForFocused,
      player: { active: () => ui.playing, key: (k) => void api.playerCommand(["keypress", k]).catch(() => {}) },
    });
    const unlisten = [
      listen("playback-stopped", () => data.invalidate()),
      listen("seerr-ready", () => void access.load()),
      listen<string>("playback-error", (e) => toast.show(e.payload, 8000)),
      listen<{ title: string; itemId?: string | null }>("request-arrived", (e) => {
        toast.show(`“${e.payload.title}” is in your library`, 5000);
        data.invalidate();
        void refreshDownloads();
      }),
    ];
    return () => {
      clearTimeout(updateTimer);
      unlisten.forEach((p) => void p.then((u) => u()));
    };
  });

  $effect(() => {
    if (!session) return;
    void access.load();
    void taste.load();
    savedThenFresh("views", api.views(), (v) => (views = v)).catch((e) => {
      if (!views.length) toast.show(errorText(e));
    });
  });

  // The header is clear (no fade, no blur) until the page scrolls under it.
  let atTop = $state(true);
  const onScroll = () => (atTop = window.scrollY < 8);
  onMount(() => {
    window.addEventListener("scroll", onScroll, { passive: true });
    return () => window.removeEventListener("scroll", onScroll);
  });
  // A new page may open scrolled (restored position).
  $effect(() => {
    void nav.route;
    requestAnimationFrame(onScroll);
  });

  // Header Downloads button: shown to admins once Radarr/Sonarr is set up, with the
  // number of downloads in progress.
  let downloadsOn = $state(false);
  let activeDownloads = $state(0);
  async function refreshDownloads() {
    try {
      const d = await api.downloads();
      downloadsOn = d.configured;
      activeDownloads = d.queue.length;
    } catch {
      // keep the last value; the page itself shows errors
    }
  }
  $effect(() => {
    if (!session) return;
    void refreshDownloads();
    const t = setInterval(() => document.visibilityState === "visible" && refreshDownloads(), 30_000);
    return () => clearInterval(t);
  });
  // Settings may have just connected Radarr/Sonarr: look again on the way out.
  let lastRoute = "";
  $effect(() => {
    const name = nav.route.name;
    if (lastRoute === "settings" && name !== "settings") void refreshDownloads();
    lastRoute = name;
  });

  async function logout() {
    await api.logout().catch((e) => toast.show(errorText(e)));
    access.clear();
    downloadsOn = false;
    session = null;
    views = [];
    nav.root({ name: "home" });
  }

  function toggleFullscreen() {
    fullscreen = !fullscreen;
    api.setFullscreen(fullscreen).catch((e) => toast.show(errorText(e)));
  }

  function open(item: BaseItem) {
    // Seasons and episodes have no page of their own: show the series.
    const id = (item.type === "Season" || item.type === "Episode") && item.seriesId ? item.seriesId : item.id;
    nav.push({ name: "item", id });
  }

  function openTmdb(item: TmdbItem) {
    if (item.libraryItemId) return nav.push({ name: "item", id: item.libraryItemId });
    nav.push({ name: "tmdb", mediaType: item.mediaType, tmdbId: item.tmdbId });
  }

  async function play(item: BaseItem, options?: PlayOptions) {
    try {
      await api.play(item.id, options);
    } catch (e) {
      toast.show(errorText(e));
    }
  }

  const ARROWS: Record<string, Direction> = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" };

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      e.preventDefault();
      openMenuForFocused();
      return;
    }
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    const inInput = e.target instanceof HTMLInputElement;
    const dir = ARROWS[e.key];
    if (dir) {
      // Left/right edit text inside inputs; up/down always navigate.
      if (inInput && (dir === "left" || dir === "right")) return;
      if (moveFocus(dir)) e.preventDefault();
      return;
    }
    if (e.key === "F11") {
      e.preventDefault();
      toggleFullscreen();
    } else if (e.key === "Escape" || e.key === "BrowserBack" || (e.key === "Backspace" && !inInput)) {
      if (nav.canBack) {
        e.preventDefault();
        nav.back();
      } else if (inInput) (e.target as HTMLElement).blur();
    } else if (e.key === "/" && !inInput && session) {
      e.preventDefault();
      nav.root({ name: "search" });
    }
  }

  // No WebKit default menu (Reload/Back...) outside text fields.
  function oncontextmenu(e: MouseEvent) {
    if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
  }

  // Mouse "back" side button.
  function onmouseup(e: MouseEvent) {
    if (e.button === 3 && !ui.playing) nav.back();
  }
</script>

<svelte:window {onkeydown} {onmouseup} {oncontextmenu} />

{#if !booted}
  <!-- restoring session -->
{:else if !session}
  <Login onlogin={(s) => (session = s)} />
{:else}
  {@const route = nav.route}
  <nav class:clear={atTop}>
    {#if nav.canBack}
      <button class="icon-btn" onclick={nav.back} aria-label="Back"><ArrowLeft size={20} /></button>
    {/if}
    <button class="icon-btn" class:active={route.name === "home"} onclick={() => nav.root({ name: "home" })} aria-label="Home">
      <House size={20} />
    </button>
    {#each [{ label: "Movies", view: movies }, { label: "Shows", view: shows }] as tab (tab.label)}
      {#if tab.view}
        {@const v = tab.view}
        <button
          class="tab"
          class:active={route.name === "library" && route.library.id === v.id}
          onclick={() => nav.root({ name: "library", library: v })}>{tab.label}</button>
      {/if}
    {/each}
    <span class="spacer"></span>
    <button class="icon-btn" class:active={route.name === "search"} onclick={() => nav.root({ name: "search" })} aria-label="Search">
      <SearchIcon size={20} />
    </button>
    {#if access.catalogue}
      <button
        class="icon-btn"
        class:active={route.name === "requests"}
        onclick={() => nav.root({ name: "requests" })}
        aria-label="My requests"
        title="My requests"
      >
        <ListChecks size={20} />
      </button>
    {/if}
    {#if downloadsOn}
      <button
        class="icon-btn badge-host"
        class:active={route.name === "downloads"}
        onclick={() => nav.root({ name: "downloads" })}
        aria-label={activeDownloads ? `Downloads (${activeDownloads} in progress)` : "Downloads"}
        title="Downloads"
      >
        <DownloadIcon size={20} />
        {#if activeDownloads}<span class="count">{activeDownloads > 9 ? "9+" : activeDownloads}</span>{/if}
      </button>
    {/if}
    <UserMenu {session} onsettings={() => nav.root({ name: "settings" })} onlogout={logout} />
  </nav>
  <main>
    {#if route.name === "home"}
      <Home onplay={play} onopen={open} onopentmdb={openTmdb} />
    {:else if route.name === "library"}
      <Library library={route.library} onactivate={open} />
    {:else if route.name === "item"}
      <Detail id={route.id} onplay={play} onopen={open} onopentmdb={openTmdb} />
    {:else if route.name === "search"}
      <Search {route} onopen={open} onopentmdb={openTmdb} />
    {:else if route.name === "tmdb"}
      {#key `${route.mediaType}-${route.tmdbId}`}
        <TmdbDetail mediaType={route.mediaType} tmdbId={route.tmdbId} onopentmdb={openTmdb} />
      {/key}
    {:else if route.name === "settings"}
      <Settings />
    {:else if route.name === "requests"}
      <Requests onopentmdb={openTmdb} onopenitem={(id) => nav.push({ name: "item", id })} />
    {:else if route.name === "downloads"}
      <Downloads onopentmdb={openTmdb} onopenitem={(id) => nav.push({ name: "item", id })} />
    {/if}
  </main>
{/if}

<ContextMenu />
<UpdateBanner />
<PlayerOverlay />

{#if toast.message}
  <div class="toast" role="status">{toast.message}</div>
{/if}

<style>
  nav {
    position: sticky;
    top: 0;
    z-index: var(--z-header);
    height: var(--header-h);
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 var(--pad-page);
    background: linear-gradient(to bottom, color-mix(in srgb, var(--bg) 90%, transparent), color-mix(in srgb, var(--bg) 40%, transparent) 70%, transparent);
    white-space: nowrap;
    transition: background var(--t-med);
  }
  /* What scrolls under the header is blurred, fading out at its bottom
     edge, so its icons and tabs stay readable over busy content. */
  nav::before {
    content: "";
    position: absolute;
    inset: 0;
    z-index: -1;
    backdrop-filter: blur(10px);
    mask-image: linear-gradient(to bottom, #000 55%, transparent);
    pointer-events: none;
    transition: opacity var(--t-med);
  }
  nav.clear { background: transparent; }
  nav.clear::before { opacity: 0; }
  nav :global(button) { background: none; }
  nav :global(button:hover) { background: var(--bg-raised); }
  .tab { height: var(--control-h); font-weight: 600; color: var(--text-dim); padding: 0 14px; }
  .tab:hover, .tab.active { color: var(--text); background: none; }
  .tab.active { background: none; box-shadow: inset 0 -2px 0 var(--text); border-radius: 0; }
  nav :global(.icon-btn.active) { color: var(--text); background: var(--bg-raised); }
  .spacer { flex: 1; }
  .badge-host { position: relative; }
  .count {
    position: absolute;
    top: 2px;
    right: 0;
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    border-radius: var(--radius-pill);
    background: var(--accent-strong);
    color: #fff;
    font-size: var(--fs-xs);
    font-weight: 700;
    line-height: 18px;
    text-align: center;
  }
  main { padding: 20px 0 40px; }
  .toast {
    position: fixed;
    left: 50%;
    bottom: 24px;
    z-index: var(--z-toast);
    transform: translateX(-50%);
    max-width: min(600px, 90vw);
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 10px 16px;
    box-shadow: var(--shadow-2);
  }
</style>
