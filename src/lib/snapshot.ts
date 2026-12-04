// Instant start: show the last saved copy of a home-screen request (kept by
// the backend per user) while the real request runs, then replace it.
import { invoke } from "@tauri-apps/api/core";

export type SnapshotKey = "home" | "views" | "recommendations" | "trending-day" | "trending-week";

/**
 * Apply the saved copy of `key` (unless `fresh` settles first), then the
 * fresh result. Resolves with the fresh value; rejects like `fresh`, after
 * telling `onStale(true)` whether saved data is on screen.
 */
export async function savedThenFresh<T>(
  key: SnapshotKey,
  fresh: Promise<T>,
  apply: (value: T) => void,
  onStale?: (showingSaved: boolean) => void,
): Promise<T> {
  let settled = false;
  let showingSaved = false;
  invoke<T | null>("get_snapshot", { key }).then(
    (saved) => {
      if (!settled && saved != null) {
        showingSaved = true;
        apply(saved);
      }
    },
    () => {},
  );
  try {
    const value = await fresh;
    settled = true;
    apply(value);
    onStale?.(false);
    return value;
  } catch (e) {
    settled = true;
    onStale?.(showingSaved);
    throw e;
  }
}
