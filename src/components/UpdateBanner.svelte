<script lang="ts">
  // Bottom-right card when a new release is out.
  import Download from "@lucide/svelte/icons/download";
  import X from "@lucide/svelte/icons/x";
  import { dismissUpdate, installUpdate, update } from "../lib/update.svelte";

  const mb = (b: number) => `${Math.round(b / 1e6)} MB`;
</script>

{#if update.info && !update.dismissed && update.phase !== "idle" && update.phase !== "checking"}
  <aside class="card" role="status">
    <div class="top">
      <Download size={20} />
      <div class="text">
        {#if update.phase === "opened"}
          <strong>Install JellyRust {update.info.version}</strong>
          <p class="dim small">
            Confirm in your software center, then restart JellyRust. If nothing opened, run:
          </p>
          <code>flatpak install --user {update.path}</code>
        {:else if update.phase === "error"}
          <strong>Update failed</strong>
          <p class="dim small">{update.error}</p>
        {:else}
          <strong>JellyRust {update.info.version} is available</strong>
          <p class="dim small">You have {update.info.current} · {mb(update.info.size)}</p>
        {/if}
      </div>
      <button class="close" onclick={dismissUpdate} aria-label="Later"><X size={16} /></button>
    </div>
    {#if update.phase === "downloading"}
      <div class="meter"><div style:width="{update.progress * 100}%"></div></div>
    {:else if update.phase === "available" || update.phase === "error"}
      <div class="actions">
        <button onclick={dismissUpdate}>Later</button>
        <button class="primary" onclick={installUpdate}>{update.phase === "error" ? "Retry" : "Update"}</button>
      </div>
    {/if}
  </aside>
{/if}

<style>
  .card {
    position: fixed;
    right: 24px;
    bottom: 24px;
    z-index: 25;
    width: 360px;
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    background: var(--bg-raised);
    border: 1px solid var(--bg-hover);
    border-radius: 12px;
    box-shadow: 0 16px 40px #000b;
  }
  .top { display: flex; gap: 12px; align-items: flex-start; }
  .text { flex: 1; min-width: 0; }
  .text p { margin: 4px 0 0; }
  .small { font-size: var(--fs-sm); }
  code {
    display: block;
    margin-top: 6px;
    padding: 6px 8px;
    border-radius: 6px;
    background: var(--bg);
    font-size: 11px;
    word-break: break-all;
    user-select: all;
  }
  .close { width: 28px; height: 28px; padding: 0; display: grid; place-items: center; border-radius: 999px; background: none; }
  .close:hover { background: var(--bg-hover); }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
  .meter { height: 6px; border-radius: 999px; background: var(--bg-hover); overflow: hidden; }
  .meter div { height: 100%; background: var(--accent); transition: width 0.2s; }
</style>
