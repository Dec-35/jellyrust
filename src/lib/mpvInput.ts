// Browser input → mpv input names, for the page above embedded video.
// Names follow mpv's `--input-keylist`.

const NAMED: Record<string, string> = {
  " ": "SPACE",
  "#": "SHARP",
  ArrowLeft: "LEFT",
  ArrowRight: "RIGHT",
  ArrowUp: "UP",
  ArrowDown: "DOWN",
  Enter: "ENTER",
  Escape: "ESC",
  Backspace: "BS",
  Tab: "TAB",
  Delete: "DEL",
  Insert: "INS",
  Home: "HOME",
  End: "END",
  PageUp: "PGUP",
  PageDown: "PGDWN",
  MediaPlayPause: "PLAYPAUSE",
  MediaStop: "STOP",
  MediaTrackNext: "NEXT",
  MediaTrackPrevious: "PREV",
  AudioVolumeUp: "VOLUME_UP",
  AudioVolumeDown: "VOLUME_DOWN",
  AudioVolumeMute: "MUTE",
};

const MODIFIERS = new Set(["Shift", "Control", "Alt", "Meta", "AltGraph", "CapsLock", "NumLock", "OS"]);

/** mpv key name for a keyboard event, or null for keys mpv can't use. */
export function mpvKey(e: KeyboardEvent): string | null {
  if (MODIFIERS.has(e.key) || e.key === "Dead" || e.key === "Unidentified") return null;
  let base = NAMED[e.key];
  const printable = [...e.key].length === 1;
  if (!base) {
    if (printable) base = e.key;
    else if (/^F\d{1,2}$/.test(e.key)) base = e.key;
    else return null;
  }
  // Printable characters already carry Shift ("A", "?"); named keys don't.
  const mods = [
    e.ctrlKey && "Ctrl",
    e.altKey && "Alt",
    e.metaKey && "Meta",
    e.shiftKey && !printable && "Shift",
  ].filter(Boolean);
  return [...mods, base].join("+");
}

/** mpv name for a pointer button (MouseEvent.button). */
export function mpvButton(button: number): string | null {
  return ["MBTN_LEFT", "MBTN_MID", "MBTN_RIGHT", "MBTN_BACK", "MBTN_FORWARD"][button] ?? null;
}

/** mpv name for a wheel step, by dominant direction. */
export function mpvWheel(e: WheelEvent): string | null {
  if (Math.abs(e.deltaY) >= Math.abs(e.deltaX)) return e.deltaY < 0 ? "WHEEL_UP" : e.deltaY > 0 ? "WHEEL_DOWN" : null;
  return e.deltaX < 0 ? "WHEEL_LEFT" : "WHEEL_RIGHT";
}
