// Seasons and episodes of the series playing, fetched in the background as
// soon as an episode starts, so the player's episodes menu opens instantly.
// The playing season is fetched first, then the others; each new episode
// refreshes the playing season (watched marks) behind the cached list.
import { api, errorText } from "./api";
import type { BaseItem } from "./types";

class EpisodeCache {
  seriesId = $state<string | null>(null);
  seasons = $state<BaseItem[] | null>(null);
  /** Episodes by season id. */
  episodes = $state<Record<string, BaseItem[]>>({});
  error = $state("");

  private loading = new Map<string, Promise<void>>();

  /** Start (or refresh) the background fetch for `seriesId`. */
  prefetch(seriesId: string, seasonId: string | null | undefined) {
    if (seriesId !== this.seriesId) {
      this.seriesId = seriesId;
      this.seasons = null;
      this.episodes = {};
      this.error = "";
      this.loading.clear();
    }
    void this.run(seriesId, seasonId ?? null);
  }

  private async run(seriesId: string, seasonId: string | null) {
    try {
      if (seasonId) await this.load(seriesId, seasonId, true);
      if (!this.seasons) {
        const seasons = await api.seasons(seriesId);
        if (this.seriesId !== seriesId) return;
        this.seasons = seasons;
      }
      // The rest, one after the other, without hurrying the server.
      for (const s of this.seasons) await this.load(seriesId, s.id, false);
    } catch (e) {
      if (this.seriesId === seriesId && !this.seasons) this.error = errorText(e);
    }
  }

  /** Episodes of a season: cached, or fetched once (`fresh`: again). */
  load(seriesId: string, seasonId: string, fresh = false): Promise<void> {
    const pending = this.loading.get(seasonId);
    if (pending && !fresh) return pending;
    if (!fresh && this.episodes[seasonId]) return Promise.resolve();
    const p = api.episodes(seriesId, seasonId).then((eps) => {
      if (this.seriesId === seriesId) this.episodes = { ...this.episodes, [seasonId]: eps };
    });
    this.loading.set(seasonId, p);
    return p.finally(() => this.loading.get(seasonId) === p && this.loading.delete(seasonId));
  }
}

export const episodeCache = new EpisodeCache();
