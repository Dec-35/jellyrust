// Gamepad → navigation (standard mapping): d-pad / left stick move focus,
// A activates, B goes back, Y opens the context menu, Start toggles fullscreen.
// While video plays inside the window the pad drives mpv instead: A pause,
// B stop, d-pad seek (left/right) and up/down, Start fullscreen.
import { moveFocus, type Direction } from "./focus";

const BTN = { A: 0, B: 1, Y: 3, START: 9, UP: 12, DOWN: 13, LEFT: 14, RIGHT: 15 } as const;
const STICK = 0.5;
const REPEAT_DELAY = 400;
const REPEAT_RATE = 110;

const PLAYER_KEYS: [number, string][] = [
  [BTN.A, "SPACE"],
  [BTN.B, "q"],
  [BTN.START, "f"],
  [BTN.LEFT, "LEFT"],
  [BTN.RIGHT, "RIGHT"],
  [BTN.UP, "UP"],
  [BTN.DOWN, "DOWN"],
];

export function startGamepad(handlers: {
  back: () => void;
  fullscreen: () => void;
  menu: () => void;
  /** Embedded playback: send these as mpv key presses. */
  player?: { active: () => boolean; key: (name: string) => void };
}) {
  let raf = 0;
  const pressed = new Set<number>();
  let held: { dir: Direction; next: number } | null = null;

  function direction(gp: Gamepad): Direction | null {
    const b = (i: number) => gp.buttons[i]?.pressed;
    const [x = 0, y = 0] = gp.axes;
    if (b(BTN.UP) || y < -STICK) return "up";
    if (b(BTN.DOWN) || y > STICK) return "down";
    if (b(BTN.LEFT) || x < -STICK) return "left";
    if (b(BTN.RIGHT) || x > STICK) return "right";
    return null;
  }

  function edge(gp: Gamepad, i: number): boolean {
    const down = !!gp.buttons[i]?.pressed;
    const was = pressed.has(i);
    down ? pressed.add(i) : pressed.delete(i);
    return down && !was;
  }

  function poll(now: number) {
    const gp = [...navigator.getGamepads()].find((g): g is Gamepad => !!g?.connected);
    if (!gp) {
      raf = 0;
      return;
    }
    if (handlers.player?.active()) {
      held = null;
      for (const [i, key] of PLAYER_KEYS) if (edge(gp, i)) handlers.player.key(key);
      raf = requestAnimationFrame(poll);
      return;
    }
    const dir = direction(gp);
    if (!dir) held = null;
    else if (!held || held.dir !== dir) {
      moveFocus(dir);
      held = { dir, next: now + REPEAT_DELAY };
    } else if (now >= held.next) {
      moveFocus(dir);
      held.next = now + REPEAT_RATE;
    }
    if (edge(gp, BTN.A)) (document.activeElement as HTMLElement | null)?.click();
    if (edge(gp, BTN.B)) handlers.back();
    if (edge(gp, BTN.START)) handlers.fullscreen();
    if (edge(gp, BTN.Y)) handlers.menu();
    raf = requestAnimationFrame(poll);
  }

  const start = () => {
    if (!raf) raf = requestAnimationFrame(poll);
  };
  window.addEventListener("gamepadconnected", start);
  // A pad may already be connected (connection event fires on first input).
  if ([...navigator.getGamepads()].some((g) => g?.connected)) start();
}
