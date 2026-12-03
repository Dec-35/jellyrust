// One global context menu. Opened from a card's right-click, the Menu key /
// Shift+F10, or gamepad Y; restores focus to the opener when closed.

export interface MenuAction {
  label: string;
  run: () => void | Promise<void>;
  danger?: boolean;
}

let state = $state<{ x: number; y: number; title: string; actions: MenuAction[] } | null>(null);
let opener: HTMLElement | null = null;

export const menu = {
  get current() {
    return state;
  },
  open(x: number, y: number, title: string, actions: MenuAction[]) {
    if (!actions.length) return;
    opener = document.activeElement as HTMLElement | null;
    state = { x, y, title, actions };
  },
  close() {
    state = null;
    opener?.focus({ preventScroll: true });
    opener = null;
  },
};

/** Open the focused element's context menu (keyboard/gamepad). */
export function openMenuForFocused() {
  const el = document.activeElement as HTMLElement | null;
  if (!el || el === document.body) return;
  const r = el.getBoundingClientRect();
  el.dispatchEvent(
    new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + 16, clientY: r.top + 16 }),
  );
}
