// App updates from GitHub releases: checked shortly after startup and from
// Settings. Installing downloads the release file and opens it with the
// system installer (Discover / GNOME Software, or Finder for the macOS disk
// image), then the app is restarted.
import { listen } from "@tauri-apps/api/event";
import { api, errorText } from "./api";
import type { UpdateInfo } from "./types";

type Phase = "idle" | "checking" | "available" | "downloading" | "opened" | "error";

export const update = $state({
  phase: "idle" as Phase,
  info: null as UpdateInfo | null,
  progress: 0,
  path: "",
  error: "",
  /** Banner hidden ("Later"); Settings still shows the update. */
  dismissed: false,
  checkedUpToDate: false,
});

const SKIP_KEY = "updateDismissed";

export async function checkForUpdate(manual = false) {
  if (update.phase === "checking" || update.phase === "downloading") return;
  update.phase = "checking";
  update.checkedUpToDate = false;
  try {
    const info = await api.checkUpdate();
    update.info = info;
    update.phase = info ? "available" : "idle";
    update.checkedUpToDate = !info;
    // "Later" hides the banner for that version until the next manual check.
    update.dismissed = !manual && !!info && localStorage.getItem(SKIP_KEY) === info.version;
  } catch (e) {
    update.phase = manual ? "error" : "idle";
    update.error = errorText(e);
  }
}

export function dismissUpdate() {
  if (update.info) localStorage.setItem(SKIP_KEY, update.info.version);
  update.dismissed = true;
}

export async function installUpdate() {
  if (!update.info) return;
  update.phase = "downloading";
  update.progress = 0;
  const un = await listen<number>("update-progress", (e) => (update.progress = e.payload));
  try {
    update.path = await api.installUpdate(update.info.version);
    update.phase = "opened";
  } catch (e) {
    update.phase = "error";
    update.error = errorText(e);
  } finally {
    un();
  }
}
