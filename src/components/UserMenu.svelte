<script lang="ts">
  // Header account button: a small popover with who's signed in, Settings
  // and Sign out. role="menu" makes focus.ts keep arrow keys inside it.
  import CircleUser from "@lucide/svelte/icons/circle-user";
  import HardDrive from "@lucide/svelte/icons/hard-drive";
  import LogOut from "@lucide/svelte/icons/log-out";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import { tick } from "svelte";
  import { api } from "../lib/api";
  import type { Disk, SessionInfo } from "../lib/types";

  let { session, onsettings, onlogout }: {
    session: SessionInfo;
    onsettings: () => void;
    onlogout: () => void;
  } = $props();

  let open = $state(false);
  let trigger = $state<HTMLButtonElement>();
  let popup = $state<HTMLElement>();
  // Library disks from Radarr/Sonarr (null = loading).
  let disks = $state<Disk[] | null>(null);

  const gb = (b: number) => (b >= 1e12 ? `${(b / 1e12).toFixed(1)} TB` : `${Math.round(b / 1e9)} GB`);

  async function show() {
    open = true;
    api.diskUsage().then((d) => (disks = d), () => (disks = []));
    await tick();
    popup?.querySelector<HTMLElement>("button")?.focus();
  }

  function close(refocus = true) {
    open = false;
    if (refocus) trigger?.focus();
  }

  function pick(action: () => void) {
    close(false);
    action();
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape" || e.key === "Backspace") {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  }
</script>

<div class="wrap">
  <button
    class="icon-btn"
    class:active={open}
    bind:this={trigger}
    onclick={() => (open ? close() : show())}
    aria-label="Account"
    aria-haspopup="menu"
    aria-expanded={open}
  >
    <CircleUser size={20} />
  </button>

  {#if open}
    <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
    <div class="backdrop" onpointerdown={() => close(false)}></div>
    <div class="popup" role="menu" tabindex="-1" bind:this={popup} {onkeydown}>
      <div class="who">
        <CircleUser size={36} strokeWidth={1.25} />
        <div>
          <div class="name">{session.userName}</div>
          <div class="server dim">{session.serverName}</div>
        </div>
      </div>
      {#if disks === null}
        <div class="disk dim">Checking disk space…</div>
      {:else if disks.length}
        {#each disks as d (d.path)}
          {@const used = (d.total - d.free) / d.total}
          <div class="disk" title={d.path}>
            <div class="disk-head">
              <HardDrive size={16} />
              <span class="disk-name">{d.label || d.path}</span>
              <span class="dim">{gb(d.free)} free</span>
            </div>
            <div class="meter" class:full={used > 0.9}><div style:width="{used * 100}%"></div></div>
            <div class="dim tiny">{gb(d.total - d.free)} of {gb(d.total)} used</div>
          </div>
        {/each}
      {:else}
        <div class="disk dim tiny">Set up Radarr or Sonarr in Settings to see disk space.</div>
      {/if}
      <div class="sep"></div>
      <button role="menuitem" onclick={() => pick(onsettings)}>
        <SettingsIcon size={18} /> Settings
      </button>
      <button role="menuitem" class="danger" onclick={() => pick(onlogout)}>
        <LogOut size={18} /> Sign out
      </button>
    </div>
  {/if}
</div>

<style>
  .wrap { position: relative; }
  .backdrop { position: fixed; inset: 0; z-index: var(--z-menu); }
  .popup {
    position: absolute;
    right: 0;
    top: calc(100% + 8px);
    z-index: calc(var(--z-menu) + 1);
    min-width: 240px;
    padding: 6px;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
    animation: pop 120ms ease-out;
  }
  @keyframes pop {
    from { opacity: 0; transform: translateY(-4px); }
  }
  .who {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 10px 12px;
    margin-bottom: 4px;
    border-bottom: 1px solid var(--border);
    color: var(--text-dim);
  }
  .name { color: var(--text); font-weight: 600; }
  .server { font-size: var(--fs-sm); }
  .popup button {
    display: flex;
    align-items: center;
    gap: 10px;
    background: none;
    text-align: left;
    justify-content: flex-start;
    min-height: 0;
    padding: 9px 10px;
    border-radius: var(--radius);
  }
  .popup button:hover, .popup button:focus-visible { background: var(--bg-hover); outline: none; }
  .danger { color: var(--danger); }
  .popup { min-width: 280px; }
  .disk { padding: 6px 10px 8px; display: flex; flex-direction: column; gap: 5px; font-size: var(--fs-sm); }
  .disk-head { display: flex; align-items: center; gap: 8px; }
  .disk-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meter { height: 6px; border-radius: var(--radius-pill); background: var(--bg-hover); overflow: hidden; }
  .meter div { height: 100%; background: var(--accent); border-radius: var(--radius-pill); }
  .meter.full div { background: var(--danger); }
  .tiny { font-size: var(--fs-xs); }
  .sep { height: 1px; background: var(--bg-hover); margin: 4px 0; }
</style>
