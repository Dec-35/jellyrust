<script lang="ts">
  // While mpv draws inside the window, the page is see-through and this
  // layer covers it: it forwards the pointer, buttons, wheel and keys to mpv
  // so mpv's own controls (uosc) and our Skip intro / Next episode buttons
  // work exactly as in mpv's window. Hides the cursor when it rests.
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { mpvButton, mpvKey, mpvWheel } from "../lib/mpvInput";
  import { ui } from "../lib/ui.svelte";

  const CURSOR_IDLE_MS = 1500;

  let idle = $state(false);
  let idleTimer = 0;
  let frame = 0;
  let pointer: [number, number] | null = null;
  // Key name sent on keydown, by physical key, so keyup matches even if
  // modifiers changed in between.
  const down = new Map<string, string>();

  const send = (command: (string | number)[]) => void api.playerInput(command).catch(() => {});

  /** mpv wants OSD (device) pixels. */
  const at = (e: MouseEvent): [number, number] => {
    const dpr = window.devicePixelRatio || 1;
    return [Math.round(e.clientX * dpr), Math.round(e.clientY * dpr)];
  };

  function wake() {
    idle = false;
    clearTimeout(idleTimer);
    idleTimer = window.setTimeout(() => (idle = true), CURSOR_IDLE_MS);
  }

  function onpointermove(e: PointerEvent) {
    wake();
    pointer = at(e);
    // One mouse command per frame is plenty.
    frame ||= requestAnimationFrame(() => {
      frame = 0;
      if (pointer) send(["mouse", ...pointer]);
    });
  }

  function onpointerdown(e: PointerEvent) {
    const name = mpvButton(e.button);
    if (!name) return;
    e.preventDefault();
    // Keep getting moves and the release while dragging (seek bar).
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    wake();
    send(["mouse", ...at(e)]);
    send(["keydown", name]);
  }

  function onpointerup(e: PointerEvent) {
    const name = mpvButton(e.button);
    if (name) send(["keyup", name]);
  }

  function onwheel(e: WheelEvent) {
    e.preventDefault();
    const name = mpvWheel(e);
    if (name) send(["keypress", name]);
  }

  // Window-level and in the capture phase: the hidden page must not see keys.
  function onkey(e: KeyboardEvent) {
    if (!ui.playing) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.type === "keydown") {
      if (e.repeat) return; // mpv repeats held keys itself
      const name = mpvKey(e);
      if (!name) return;
      down.set(e.code, name);
      send(["keydown", name]);
    } else {
      const name = down.get(e.code);
      if (!name) return;
      down.delete(e.code);
      send(["keyup", name]);
    }
  }

  // Focus left the window mid-press: release everything.
  function onblur() {
    if (down.size) send(["keyup"]);
    down.clear();
  }

  onMount(() => {
    window.addEventListener("keydown", onkey, true);
    window.addEventListener("keyup", onkey, true);
    window.addEventListener("blur", onblur);
    const un = listen<boolean>("embedded-player", (e) => {
      ui.playing = e.payload;
      down.clear();
      if (e.payload) wake();
    });
    return () => {
      window.removeEventListener("keydown", onkey, true);
      window.removeEventListener("keyup", onkey, true);
      window.removeEventListener("blur", onblur);
      void un.then((u) => u());
      clearTimeout(idleTimer);
      cancelAnimationFrame(frame);
    };
  });
</script>

{#if ui.playing}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="player-surface"
    class:idle
    aria-label="Video"
    {onpointermove}
    {onpointerdown}
    {onpointerup}
    {onwheel}
    oncontextmenu={(e) => e.preventDefault()}
  ></div>
{/if}

<style>
  .player-surface {
    position: fixed;
    inset: 0;
    z-index: var(--z-dialog);
    background: transparent;
    touch-action: none;
  }
  .idle {
    cursor: none;
  }
</style>
