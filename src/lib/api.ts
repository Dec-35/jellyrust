// Typed wrappers over Tauri commands. The UI never calls services directly.
import { invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  BaseItem,
  Home,
  ItemsPage,
  PlayOptions,
  PublicSystemInfo,
  SessionInfo,
  Settings,
  SubtitleStyle,
} from "./types";

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  lastServerUrl: () => invoke<string | null>("last_server_url"),
  serverInfo: (serverUrl: string) => invoke<PublicSystemInfo>("server_info", { serverUrl }),
  login: (serverUrl: string, username: string, password: string) =>
    invoke<SessionInfo>("login", { serverUrl, username, password }),
  restoreSession: () => invoke<SessionInfo | null>("restore_session"),
  logout: () => invoke<void>("logout"),
  views: () => invoke<BaseItem[]>("get_views"),
  libraryItems: (parentId: string, startIndex: number, limit: number) =>
    invoke<ItemsPage>("get_library_items", { parentId, startIndex, limit }),
  home: () => invoke<Home>("get_home"),
  item: (itemId: string) => invoke<BaseItem>("get_item", { itemId }),
  seasons: (seriesId: string) => invoke<BaseItem[]>("get_seasons", { seriesId }),
  episodes: (seriesId: string, seasonId: string) => invoke<BaseItem[]>("get_episodes", { seriesId, seasonId }),
  seriesNextUp: (seriesId: string) => invoke<BaseItem | null>("get_series_next_up", { seriesId }),
  similar: (itemId: string) => invoke<BaseItem[]>("get_similar", { itemId }),
  search: (term: string) => invoke<BaseItem[]>("search", { term }),
  setFullscreen: (fullscreen: boolean) => invoke<void>("set_fullscreen", { fullscreen }),
  markPlayed: (itemId: string, played: boolean) => invoke<void>("mark_played", { itemId, played }),
  resetProgress: (itemId: string) => invoke<void>("reset_progress", { itemId }),
  hideFromNextUp: (itemId: string) => invoke<void>("hide_from_next_up", { itemId }),
  play: (itemId: string, options?: PlayOptions) => invoke<void>("play_item", { itemId, options: options ?? null }),
  stop: () => invoke<void>("stop_playback"),
  settings: () => invoke<Settings>("get_settings"),
  setAutoplay: (enabled: boolean) => invoke<void>("set_autoplay", { enabled }),
  setSubtitleStyle: (style: SubtitleStyle) => invoke<SubtitleStyle>("set_subtitle_style", { style }),
  setTrailers: (enabled: boolean) => invoke<void>("set_trailers", { enabled }),
  prepareTrailer: (itemId: string) => invoke<string | null>("prepare_trailer", { itemId }),
  setSubtitleDelay: (seconds: number) => invoke<void>("set_subtitle_delay", { seconds }),
};

export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}
