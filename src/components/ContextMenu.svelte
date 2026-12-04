<script lang="ts">
  import { tick } from "svelte";
  import { menu } from "../lib/menu.svelte";

  let el = $state<HTMLElement>();
  let pos = $state({ left: 0, top: 0 });

  // Place at the pointer, clamped to the viewport, then focus the first action.
  $effect(() => {
    const m = menu.current;
    if (!m || !el) return;
    pos = { left: m.x, top: m.y };
    tick().then(() => {
      if (!el) return;
      const r = el.getBoundingClientRect();
      pos = {
        left: Math.max(8, Math.min(m.x, window.innerWidth - r.width - 8)),
        top: Math.max(8, Math.min(m.y, window.innerHeight - r.height - 8)),
      };
      el.querySelector<HTMLElement>("button")?.focus();
    });
  });

  async function run(action: () => void | Promise<void>) {
    menu.close();
    await action();
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape" || e.key === "Backspace") {
      e.preventDefault();
      e.stopPropagation();
      menu.close();
    }
  }
</script>

{#if menu.current}
  <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
  <div class="backdrop" onpointerdown={() => menu.close()} oncontextmenu={(e) => (e.preventDefault(), menu.close())}></div>
  <div class="menu" role="menu" tabindex="-1" bind:this={el} style:left="{pos.left}px" style:top="{pos.top}px" {onkeydown}>
    <div class="title">{menu.current.title}</div>
    {#each menu.current.actions as a (a.label)}
      <button role="menuitem" class:danger={a.danger} onclick={() => run(a.run)}>{a.label}</button>
    {/each}
  </div>
{/if}

<style>
  .backdrop { position: fixed; inset: 0; z-index: var(--z-menu); }
  .menu {
    position: fixed;
    z-index: calc(var(--z-menu) + 1);
    min-width: 230px;
    max-width: 340px;
    padding: 6px;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-2);
  }
  .title {
    padding: 6px 10px 8px;
    font-size: var(--fs-sm);
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  button { justify-content: flex-start; min-height: 0; background: none; text-align: left; padding: 9px 10px; border-radius: var(--radius-sm); }
  button:hover, button:focus-visible { background: var(--bg-hover); outline: none; }
  .danger { color: var(--danger); }
</style>
