import type { BaseItem } from "./types";

// Custom scheme served by src-tauri/src/images.rs (Windows' WebView2 uses the http form).
const BASE = navigator.userAgent.includes("Windows") ? "http://img.localhost/" : "img://localhost/";

export type Shape = "poster" | "landscape";

/** Round requested width up to a 100 px bucket (better cache hits), scaled for HiDPI. */
function px(cssWidth: number): number {
  return Math.min(3840, Math.ceil((cssWidth * (window.devicePixelRatio || 1)) / 100) * 100);
}

function url(id: string, kind: string, width: number, tag?: string | null): string {
  const q = new URLSearchParams({ w: String(px(width)) });
  if (tag) q.set("tag", tag);
  return `${BASE}${id}/${kind}?${q}`;
}

export function cardImage(item: BaseItem, shape: Shape, width: number): string | null {
  if (shape === "poster") {
    if (item.imageTags.Primary) return url(item.id, "Primary", width, item.imageTags.Primary);
    if (item.seriesId && item.seriesPrimaryImageTag)
      return url(item.seriesId, "Primary", width, item.seriesPrimaryImageTag);
    return null;
  }
  // Landscape: episode still (TMDB's first: Jellyfin's are often generic),
  // then own thumb/backdrop, then parent's.
  if (item.type === "Episode" && item.tmdbStill) return tmdbPoster(item.tmdbStill, width);
  if (item.type === "Episode" && item.imageTags.Primary) return url(item.id, "Primary", width, item.imageTags.Primary);
  if (item.imageTags.Thumb) return url(item.id, "Thumb", width, item.imageTags.Thumb);
  if (item.backdropImageTags[0]) return url(item.id, "Backdrop", width, item.backdropImageTags[0]);
  if (item.parentThumbItemId && item.parentThumbImageTag)
    return url(item.parentThumbItemId, "Thumb", width, item.parentThumbImageTag);
  if (item.parentBackdropItemId && item.parentBackdropImageTags[0])
    return url(item.parentBackdropItemId, "Backdrop", width, item.parentBackdropImageTags[0]);
  return null;
}

/** Wide background art for heroes/detail pages. */
export function backdropImage(item: BaseItem, width: number): string | null {
  if (item.backdropImageTags[0]) return url(item.id, "Backdrop", width, item.backdropImageTags[0]);
  if (item.parentBackdropItemId && item.parentBackdropImageTags[0])
    return url(item.parentBackdropItemId, "Backdrop", width, item.parentBackdropImageTags[0]);
  if (item.imageTags.Thumb) return url(item.id, "Thumb", width, item.imageTags.Thumb);
  return null;
}

export function logoImage(item: BaseItem, width: number): string | null {
  if (item.imageTags.Logo) return url(item.id, "Logo", width, item.imageTags.Logo);
  if (item.parentLogoItemId && item.parentLogoImageTag)
    return url(item.parentLogoItemId, "Logo", width, item.parentLogoImageTag);
  return null;
}

export function personImage(id: string, tag: string | null | undefined, width: number): string | null {
  return tag ? url(id, "Primary", width, tag) : null;
}

/** TMDB image (poster, backdrop, profile) through the same image proxy/cache. */
export function tmdbPoster(file: string | null | undefined, width: number): string | null {
  return file ? `${BASE}tmdb/${encodeURIComponent(file)}?w=${px(width)}` : null;
}
