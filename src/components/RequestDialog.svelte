<script lang="ts">
  // What to request: a show's seasons and, for those allowed to choose, the
  // server, quality profile and folder.
  import X from "@lucide/svelte/icons/x";
  import { onMount, tick } from "svelte";
  import { api, errorText } from "../lib/api";
  import type { RequestOptions, RequestServer, Season } from "../lib/types";

  let { mediaType, title, seasons, chooseOptions, onclose, onsubmit }: {
    mediaType: "movie" | "tv";
    title: string;
    seasons: Season[];
    chooseOptions: boolean;
    onclose: () => void;
    onsubmit: (seasons: number[] | null, options: RequestOptions | null) => void;
  } = $props();

  const list = $derived(seasons.filter((s) => s.number > 0 && s.episodes !== 0));
  const open = $derived(list.filter((s) => s.state === "none"));
  let picked = $state(new Set<number>());
  let servers = $state<RequestServer[]>([]);
  let serverId = $state<number | null>(null);
  let profileId = $state<number | null>(null);
  let rootFolder = $state<string | null>(null);
  let optionsError = $state<string | null>(null);
  let dialog = $state<HTMLElement>();

  const server = $derived(servers.find((s) => s.id === serverId) ?? null);
  const STATE: Record<Season["state"], string> = {
    none: "",
    pending: "Waiting for approval",
    approved: "Approved",
    partial: "Partly here",
    available: "In your library",
  };

  onMount(() => {
    picked = new Set(open.map((s) => s.number));
    if (chooseOptions) {
      api.requestServers(mediaType).then(
        (s) => {
          servers = s;
          pick(s.find((x) => x.isDefault) ?? s[0]);
        },
        (e) => (optionsError = errorText(e)),
      );
    }
    tick().then(() => dialog?.querySelector<HTMLElement>("[data-first]")?.focus());
  });

  /** Start from what Seerr would use. */
  function pick(s: RequestServer | undefined) {
    if (!s) return;
    serverId = s.id;
    profileId = s.profiles.some((p) => p.id === s.profileId) ? s.profileId! : (s.profiles[0]?.id ?? null);
    rootFolder = s.rootFolders.find((f) => f === s.rootFolder) ?? s.rootFolders[0] ?? null;
  }

  function toggle(n: number) {
    const next = new Set(picked);
    if (!next.delete(n)) next.add(n);
    picked = next;
  }

  function submit() {
    // Without a choice made, Seerr applies its own defaults.
    const options =
      serverId != null && profileId != null && rootFolder != null ? { serverId, profileId, rootFolder } : null;
    onsubmit(mediaType === "tv" ? [...picked].sort((a, b) => a - b) : null, options);
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape" || e.key === "Backspace") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
<div class="backdrop" onpointerdown={onclose}></div>
<div class="dialog" role="dialog" aria-modal="true" aria-label="Request {title}" tabindex="-1" bind:this={dialog} {onkeydown}>
  <header>
    <div>
      <h2>Request</h2>
      <p class="dim small">{title}</p>
    </div>
    <button class="icon-btn" onclick={onclose} aria-label="Close" title="Close"><X size={20} /></button>
  </header>

  <div class="body">
    {#if mediaType === "tv"}
      <ul>
        {#each list as s (s.number)}
          <li>
            <span class="name">{s.name}{s.episodes ? ` · ${s.episodes} episodes` : ""}</span>
            {#if s.state === "none"}
              <button
                class="switch"
                role="switch"
                aria-checked={picked.has(s.number)}
                aria-label="Request {s.name}"
                onclick={() => toggle(s.number)}
              ></button>
            {:else}
              <span class="dim small">{STATE[s.state]}</span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {#if chooseOptions}
      {#if optionsError}
        <p class="error small">{optionsError}</p>
      {:else if server}
        {#if servers.length > 1}
          <label>
            <span class="dim">Server</span>
            <select value={serverId} onchange={(e) => pick(servers.find((s) => s.id === Number(e.currentTarget.value)))}>
              {#each servers as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
            </select>
          </label>
        {/if}
        <label>
          <span class="dim">Quality profile</span>
          <select bind:value={profileId}>
            {#each server.profiles as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
          </select>
        </label>
        <label>
          <span class="dim">Folder</span>
          <select bind:value={rootFolder}>
            {#each server.rootFolders as f (f)}<option value={f}>{f}</option>{/each}
          </select>
        </label>
      {:else}
        <p class="dim small">Loading options…</p>
      {/if}
    {/if}
  </div>

  <footer>
    <button class="ghost" onclick={onclose}>Cancel</button>
    <button class="primary" data-first onclick={submit} disabled={mediaType === "tv" && !picked.size}>
      {mediaType === "tv" ? `Request ${picked.size} ${picked.size === 1 ? "season" : "seasons"}` : "Request"}
    </button>
  </footer>
</div>

<style>
  .backdrop { position: fixed; inset: 0; z-index: var(--z-dialog); background: var(--overlay); backdrop-filter: blur(3px); }
  .dialog {
    position: fixed;
    z-index: calc(var(--z-dialog) + 1);
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(480px, 92vw);
    max-height: 86vh;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-3);
    overflow: hidden;
  }
  header { display: flex; align-items: flex-start; justify-content: space-between; padding: var(--sp-5) var(--sp-5) var(--sp-2); }
  h2 { margin: 0; font-size: var(--fs-lg); }
  .small { font-size: var(--fs-sm); margin: 2px 0 0; }
  .body { overflow: auto; padding: var(--sp-2) var(--sp-5); display: flex; flex-direction: column; gap: var(--sp-3); }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; align-items: center; justify-content: space-between; gap: var(--sp-3); min-height: 44px; border-bottom: 1px solid var(--divider); }
  label { display: flex; align-items: center; gap: var(--sp-3); }
  label span { width: 120px; flex: none; }
  select { flex: 1; min-width: 0; }
  footer { display: flex; justify-content: flex-end; gap: var(--sp-2); padding: var(--sp-3) var(--sp-5) var(--sp-5); }
</style>
