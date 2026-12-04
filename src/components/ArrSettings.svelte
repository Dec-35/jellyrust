<script lang="ts">
  // Radarr / Sonarr connection: URL + API key (checked, key kept in the
  // keyring), then the quality profile and root folder new titles get.
  import { onMount } from "svelte";
  import { api, errorText } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import type { ArrOptions, ArrService, ArrSummary } from "../lib/types";

  let { service, summary }: { service: ArrService; summary: ArrSummary } = $props();

  const name = $derived(service === "radarr" ? "Radarr" : "Sonarr");
  const port = $derived(service === "radarr" ? 7878 : 8989);

  let url = $state("");
  let key = $state("");
  let connected = $state(false);
  let editing = $state(false);
  let busy = $state(false);
  let options = $state<ArrOptions | null>(null);
  let profileId = $state<number | undefined>();
  let rootFolder = $state<string | undefined>();
  let loadError = $state<string | null>(null);

  onMount(() => {
    url = summary.url;
    connected = summary.hasKey && !!summary.url;
    profileId = summary.qualityProfileId ?? undefined;
    rootFolder = summary.rootFolder ?? undefined;
    if (connected) {
      api.arrOptions(service).then(
        (o) => (options = o),
        (e) => (loadError = errorText(e)),
      );
    }
  });

  async function connect() {
    busy = true;
    try {
      const o = await api.arrConnect(service, url, key);
      options = o;
      // The backend kept valid picks or chose the first ones; read them back.
      const s = await api.settings();
      const mine = service === "radarr" ? s.radarr : s.sonarr;
      url = mine.url;
      profileId = mine.qualityProfileId ?? undefined;
      rootFolder = mine.rootFolder ?? undefined;
      connected = true;
      editing = false;
      key = "";
      loadError = null;
      toast.show(`Connected to ${name} ${o.version}`, 2500);
    } catch (e) {
      toast.show(errorText(e));
    } finally {
      busy = false;
    }
  }

  async function saveDefaults() {
    if (profileId == null || !rootFolder) return;
    try {
      await api.arrSetDefaults(service, profileId, rootFolder);
    } catch (e) {
      toast.show(errorText(e));
    }
  }

  async function disconnect() {
    try {
      await api.arrDisconnect(service);
      connected = false;
      options = null;
      url = "";
      profileId = undefined;
      rootFolder = undefined;
    } catch (e) {
      toast.show(errorText(e));
    }
  }

  const free = (b?: number | null) => (b ? ` · ${b >= 1e12 ? `${(b / 1e12).toFixed(1)} TB` : `${Math.round(b / 1e9)} GB`} free` : "");
</script>

<section>
  <h2>{name}</h2>
  {#if !connected || editing}
    <p class="dim small note">
      {name} adds {service === "radarr" ? "movies" : "shows"} from detail pages. Find the API key in {name} → Settings
      → General.
    </p>
    <div class="row">
      <span>URL</span>
      <input class="wide" placeholder="http://192.168.1.10:{port}" bind:value={url} autocomplete="off" spellcheck="false" />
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
      <span class="dim small">{url}{options ? ` · v${options.version}` : ""}</span>
      <button onclick={() => (editing = true)}>Change</button>
      <button onclick={disconnect}>Disconnect</button>
    </div>
    {#if loadError}
      <p class="error small">{loadError}</p>
    {:else if options}
      <div class="row">
        <span>Quality profile</span>
        <select bind:value={profileId} onchange={saveDefaults}>
          {#each options.qualityProfiles as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
        </select>
      </div>
      <div class="row">
        <span>Root folder</span>
        <select bind:value={rootFolder} onchange={saveDefaults}>
          {#each options.rootFolders as f (f.path)}<option value={f.path}>{f.path}{free(f.freeSpace)}</option>{/each}
        </select>
      </div>
    {:else}
      <p class="dim small">Loading {name} options…</p>
    {/if}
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
  select {
    min-width: 240px;
    background: var(--bg-raised);
    border: 1px solid var(--bg-hover);
    border-radius: var(--radius);
    padding: 8px 10px;
  }
</style>
