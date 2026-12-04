<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { api, errorText } from "./lib/api";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import House from "@lucide/svelte/icons/house";
  import SearchIcon from "@lucide/svelte/icons/search";
  import ContextMenu from "./components/ContextMenu.svelte";
  import UpdateBanner from "./components/UpdateBanner.svelte";
  import UserMenu from "./components/UserMenu.svelte";
  import { checkForUpdate } from "./lib/update.svelte";
  import { moveFocus, type Direction } from "./lib/focus";
  import { menu, openMenuForFocused } from "./lib/menu.svelte";
  import { startGamepad } from "./lib/gamepad";
  import { nav } from "./lib/router.svelte";
  import { toast } from "./lib/toast.svelte";
  import type { BaseItem, PlayOptions, SessionInfo, TmdbItem } from "./lib/types";
  import { data, ui } from "./lib/ui.svelte";
  import Detail from "./views/Detail.svelte";
  import Home from "./views/Home.svelte";
  import Library from "./views/Library.svelte";
  import Login from "./views/Login.svelte";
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
    });
    const unlisten = [
      listen("playback-stopped", () => data.invalidate()),
      listen<string>("playback-error", (e) => toast.show(e.payload, 8000)),
    ];
    return () => {
      clearTimeout(updateTimer);
      unlisten.forEach((p) => void p.then((u) => u()));
    };
  });

  $effect(() => {
    if (!session) return;
    api.views().then((v) => (views = v), (e) => toast.show(errorText(e)));
  });

  async function logout() {
    await api.logout().catch((e) => toast.show(errorText(e)));
    session = null;
    views = [];
    nav.root({ name: "home" });
  }

  function toggleFullscreen() {
    fullscreen = !fullscreen;
    api.setFullscreen(fullscreen).catch((e) => toast.show(errorText(e)));
  }

  function open(item: BaseItem) {
    // Seasons have no page of their own: show the series.
    const id = item.type === "Season" && item.seriesId ? item.seriesId : item.id;
    nav.push({ name: "item", id });
  }

  function openTmdb(item: TmdbItem) {
    if (item.libraryItemId) return nav.push({ name: "item", id: item.libraryItemId });
    nav.push({ name: "tmdb", mediaType: item.mediaType, tmdbId: item.tmdbId });
  }

  async function play(item: BaseItem, options?: PlayOptions) {
    try {
      await api.play(item.id, options);
      toast.show(`Playing “${item.type === "Episode" ? `${item.seriesName} – ${item.name}` : item.name}” in mpv`, 2500);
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
    if (e.button === 3) nav.back();
  }
</script>

<svelte:window {onkeydown} {onmouseup} {oncontextmenu} />

{#if !booted}
  <!-- restoring session -->
{:else if !session}
  <Login onlogin={(s) => (session = s)} />
{:else}
  {@const route = nav.route}
  <nav>
    {#if nav.canBack}
      <button class="icon" onclick={nav.back} aria-label="Back"><ArrowLeft size={22} strokeWidth={1.75} /></button>
    {/if}
    <button class="icon" class:active={route.name === "home"} onclick={() => nav.root({ name: "home" })} aria-label="Home">
      <House size={22} strokeWidth={1.75} />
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
    <button class="icon" class:active={route.name === "search"} onclick={() => nav.root({ name: "search" })} aria-label="Search">
      <SearchIcon size={22} strokeWidth={1.75} />
    </button>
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
      <Search onopen={open} onopentmdb={openTmdb} />
    {:else if route.name === "tmdb"}
      {#key `${route.mediaType}-${route.tmdbId}`}
        <TmdbDetail mediaType={route.mediaType} tmdbId={route.tmdbId} onopentmdb={openTmdb} />
      {/key}
    {:else if route.name === "settings"}
      <Settings />
    {/if}
  </main>
{/if}

<ContextMenu />
<UpdateBanner />

{#if toast.message}
  <div class="toast" role="status">{toast.message}</div>
{/if}

<style>
  nav {
    position: sticky;
    top: 0;
    z-index: 10;
    height: var(--header-h);
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 var(--pad-page);
    background: linear-gradient(to bottom, color-mix(in srgb, var(--bg) 90%, transparent), transparent);
    white-space: nowrap;
  }
  nav :global(button) { background: none; }
  nav :global(button:hover) { background: var(--bg-raised); }
  .tab { font-weight: 600; color: var(--text-dim); padding: 8px 14px; }
  .tab:hover, .tab.active { color: var(--text); }
  .tab.active { background: none; box-shadow: inset 0 -2px 0 var(--text); border-radius: 0; }
  nav :global(.icon) {
    width: 40px;
    height: 40px;
    padding: 0;
    display: grid;
    place-items: center;
    border-radius: 999px;
    color: var(--text-dim);
  }
  nav :global(.icon:hover), nav :global(.icon.active) { color: var(--text); background: var(--bg-raised); }
  .spacer { flex: 1; }
  main { padding: 20px 0 40px; }
  .toast {
    position: fixed;
    left: 50%;
    bottom: 24px;
    z-index: 20;
    transform: translateX(-50%);
    max-width: min(600px, 90vw);
    background: var(--bg-raised);
    border: 1px solid var(--bg-hover);
    border-radius: var(--radius);
    padding: 10px 16px;
    box-shadow: 0 8px 24px #0008;
  }
</style>
