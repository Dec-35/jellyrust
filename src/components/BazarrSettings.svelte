<script lang="ts">
  // Bazarr connection: URL + API key (checked, key kept in the keyring).
  // Enables the Subtitles button on movie and episode pages.
  import { onMount } from "svelte";
  import { api, errorText } from "../lib/api";
  import { toast } from "../lib/toast.svelte";

  let { summary }: { summary: { url: string; hasKey: boolean } } = $props();

  let url = $state("");
  let key = $state("");
  let connected = $state(false);
  let editing = $state(false);
  let busy = $state(false);
  let version = $state<string | null>(null);

  onMount(() => {
    url = summary.url;
    connected = summary.hasKey && !!summary.url;
  });

  async function connect() {
    busy = true;
    try {
      version = await api.bazarrConnect(url, key);
      url = (await api.settings()).bazarr.url;
      connected = true;
      editing = false;
      key = "";
      toast.show(`Connected to Bazarr ${version}`, 2500);
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      busy = false;
    }
  }

  async function disconnect() {
    try {
      await api.bazarrDisconnect();
      connected = false;
      url = "";
      version = null;
    } catch (e) {
      toast.show(errorText(e));
    }
  }
</script>

<section>
  <h2>Bazarr</h2>
  {#if !connected || editing}
    <p class="dim small note">
      Bazarr finds subtitles for movies and episodes, from their detail page. It needs Radarr (movies) and Sonarr
      (shows) set up above. Find the API key in Bazarr → Settings → General.
    </p>
    <div class="row">
      <span>URL</span>
      <input class="wide" placeholder="http://192.168.1.10:6767" bind:value={url} autocomplete="off" spellcheck="false" />
    </div>
    <div class="row">
      <span>API key</span>
      <input
        class="wide"
        type="password"
        placeholder={summary.hasKey ? "Keep the saved key" : "API key"}
        bind:value={key}
        autocomplete="off"
        onkeydown={(e) => e.key === "Enter" && connect()}
      />
    </div>
    <div class="row">
      <span></span>
      <button class="primary" onclick={connect} disabled={busy || !url.trim() || (!key.trim() && !summary.hasKey)}>
        {busy ? "Connecting…" : "Connect"}
      </button>
      {#if editing}<button onclick={() => (editing = false)}>Cancel</button>{/if}
    </div>
  {:else}
    <div class="row">
      <span>Server</span>
      <span class="ok">Connected</span>
      <span class="dim small">{url}{version ? ` · v${version}` : ""}</span>
      <button onclick={() => (editing = true)}>Change</button>
      <button onclick={disconnect}>Disconnect</button>
    </div>
  {/if}
</section>

<style>
  section { margin-bottom: 36px; }
  h2 { font-size: var(--fs-lg); margin: 0 0 8px; }
  .small { font-size: var(--fs-sm); }
  .note { max-width: 70ch; margin: 4px 0 12px; }
  .row { display: flex; align-items: center; flex-wrap: wrap; gap: 10px 16px; min-height: 48px; }
  .row > span:first-child { width: 200px; color: var(--text-dim); }
  .wide { width: 360px; max-width: 100%; }
  .ok { color: #7fd99a; font-weight: 600; }
</style>
