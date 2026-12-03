<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { api, errorText } from "./lib/api";
  import ContextMenu from "./components/ContextMenu.svelte";
  import { moveFocus, type Direction } from "./lib/focus";
  import { menu, openMenuForFocused } from "./lib/menu.svelte";
  import { startGamepad } from "./lib/gamepad";
  import { nav } from "./lib/router.svelte";
  import { toast } from "./lib/toast.svelte";
  import type { BaseItem, PlayOptions, SessionInfo } from "./lib/types";
  import { data, ui } from "./lib/ui.svelte";
  import Detail from "./views/Detail.svelte";
  import Home from "./views/Home.svelte";
  import Library from "./views/Library.svelte";
  import Login from "./views/Login.svelte";
  import Search from "./views/Search.svelte";
  import Settings from "./views/Settings.svelte";

  let booted = $state(false);
  let session = $state<SessionInfo | null>(null);
  let views = $state<BaseItem[]>([]);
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
    startGamepad({
      back: () => (menu.current ? menu.close() : nav.back()),
      fullscreen: toggleFullscreen,
      menu: openMenuForFocused,
    });
    const unlisten = [
      listen("playback-stopped", () => data.invalidate()),
      listen<string>("playback-error", (e) => toast.show(e.payload, 8000)),
    ];
    return () => unlisten.forEach((p) => void p.then((u) => u()));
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
    {#if nav.canBack}<button onclick={nav.back} aria-label="Back">←</button>{/if}
    <button class:active={route.name === "home"} onclick={() => nav.root({ name: "home" })}>Home</button>
    {#each views as v (v.id)}
      <button
        class:active={route.name === "library" && route.library.id === v.id}
        onclick={() => nav.root({ name: "library", library: v })}>{v.name}</button>
    {/each}
    <button class:active={route.name === "search"} onclick={() => nav.root({ name: "search" })} aria-label="Search"
      >⌕ Search</button>
    <span class="spacer"></span>
    <span class="dim user">{session.userName} @ {session.serverName}</span>
    <button class:active={route.name === "settings"} onclick={() => nav.root({ name: "settings" })}>Settings</button>
    <button onclick={logout}>Sign out</button>
  </nav>
  <main>
    {#if route.name === "home"}
      <Home onplay={play} onopen={open} />
    {:else if route.name === "library"}
      <Library library={route.library} onactivate={open} />
    {:else if route.name === "item"}
      <Detail id={route.id} onplay={play} onopen={open} />
    {:else if route.name === "search"}
      <Search onopen={open} />
    {:else if route.name === "settings"}
      <Settings />
    {/if}
  </main>
{/if}

<ContextMenu />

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
    overflow-x: auto;
    white-space: nowrap;
  }
  nav button { background: none; }
  nav button:hover { background: var(--bg-raised); }
  nav button.active { background: var(--bg-raised); }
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
  :global(html.tv) .user { display: none; }
</style>
