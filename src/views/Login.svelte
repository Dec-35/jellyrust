<script lang="ts">
  import { onMount } from "svelte";
  import { api, errorText } from "../lib/api";
  import type { AppInfo, SessionInfo } from "../lib/types";

  let { onlogin }: { onlogin: (s: SessionInfo) => void } = $props();

  let serverUrl = $state("");
  let username = $state("");
  let password = $state("");
  let busy = $state(false);
  let error = $state<string | null>(null);
  let serverLabel = $state<string | null>(null);
  let info = $state<AppInfo | null>(null);

  onMount(async () => {
    serverUrl = (await api.lastServerUrl()) ?? "";
    info = await api.appInfo();
  });

  async function probe() {
    serverLabel = null;
    if (!serverUrl.trim()) return;
    try {
      const s = await api.serverInfo(serverUrl);
      serverLabel = `${s.serverName} · Jellyfin ${s.version}`;
    } catch {
      serverLabel = null;
    }
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = null;
    try {
      onlogin(await api.login(serverUrl, username, password));
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
      password = "";
    }
  }
</script>

<main>
  <form onsubmit={submit}>
    <h1>JellyRust</h1>
    <label>
      Server
      <input bind:value={serverUrl} onblur={probe} placeholder="jellyfin.example.com" autocomplete="url" required />
    </label>
    {#if serverLabel}<p class="dim small">{serverLabel}</p>{/if}
    <label>
      Username
      <input bind:value={username} autocomplete="username" required />
    </label>
    <label>
      Password
      <input type="password" bind:value={password} autocomplete="current-password" />
    </label>
    {#if error}<p class="error small">{error}</p>{/if}
    <button class="primary" disabled={busy}>{busy ? "Signing in…" : "Sign in"}</button>
  </form>

  {#if info}
    <footer class="dim small">
      v{info.version} · {info.flatpak ? "Flatpak" : info.macApp ? "macOS app" : info.windows ? "Windows app" : "host build"} ·
      {#if info.player.version}{info.player.version}{:else}<span class="error">mpv unavailable: {info.player.error}</span>{/if}
    </footer>
  {/if}
</main>

<style>
  main { min-height: 100vh; display: grid; place-items: center; padding: var(--pad-page); }
  form { width: min(380px, 100%); display: flex; flex-direction: column; gap: var(--sp-4); }
  h1 { margin: 0 0 8px; font-size: var(--fs-xl); }
  label { display: flex; flex-direction: column; gap: 6px; font-size: var(--fs-sm); color: var(--text-dim); }
  .small { font-size: var(--fs-sm); margin: -6px 0 0; }
  footer { position: fixed; bottom: 12px; left: 0; right: 0; text-align: center; }
</style>
