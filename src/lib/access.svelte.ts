// What this user can do: whether Seerr is there (catalogue and requests) and
// whether they're a Jellyfin administrator (Radarr, Sonarr, Bazarr). The
// Rust side decides; pages only read it.
import { api } from "./api";
import type { Access } from "./types";

let current = $state<Access | null>(null);
let loading: Promise<void> | null = null;
let generation = 0;

export const access = {
  get admin(): boolean {
    return current?.admin ?? false;
  },
  get seerr(): Access["seerr"] | null {
    return current?.seerr ?? null;
  },
  /** Titles beyond the library can be found and requested. */
  get catalogue(): boolean {
    return current?.seerr.state === "ready";
  },
  canRequest(mediaType: "movie" | "tv"): boolean {
    const s = current?.seerr;
    return !!s && (mediaType === "movie" ? s.requestMovies : s.requestShows);
  },
  /** Ask again (after signing in, or a change in Settings). */
  load(): Promise<void> {
    const mine = ++generation;
    loading = api.access().then(
      (a) => {
        if (mine === generation) current = a;
      },
      (e) => console.warn("access:", e),
    );
    return loading;
  },
  /** Once it's known. */
  ready(): Promise<void> {
    return loading ?? this.load();
  },
  clear() {
    generation++;
    current = null;
    loading = null;
  },
};
