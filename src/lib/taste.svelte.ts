// The user's likes / "not interested" marks. Not-interested titles vanish
// from every TMDB row at once; the backend also leaves them out of
// recommendations from then on.
import { api } from "./api";
import type { TmdbItem } from "./types";
import { toast } from "./toast.svelte";
import { errorText } from "./api";

export type Opinion = "like" | "dislike";

let hidden = $state(new Set<string>());

const key = (mediaType: string, tmdbId: number) => `${mediaType}:${tmdbId}`;

export const taste = {
  isHidden(item: Pick<TmdbItem, "mediaType" | "tmdbId">): boolean {
    return hidden.has(key(item.mediaType, item.tmdbId));
  },
  async load() {
    try {
      hidden = new Set(await api.disliked());
    } catch {
      // keep what we have
    }
  },
  /** Set or clear (`null`) an opinion. Returns false if it failed. */
  async set(mediaType: "movie" | "tv", tmdbId: number, title: string, opinion: Opinion | null): Promise<boolean> {
    try {
      await api.setOpinion(mediaType, tmdbId, title, opinion);
    } catch (e) {
      toast.show(errorText(e));
      return false;
    }
    const next = new Set(hidden);
    if (opinion === "dislike") next.add(key(mediaType, tmdbId));
    else next.delete(key(mediaType, tmdbId));
    hidden = next;
    return true;
  },
};
