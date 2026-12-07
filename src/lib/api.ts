// Typed wrappers over Tauri commands. The UI never calls services directly.
import { invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  ArrOptions,
  ArrService,
  ArrState,
  BaseItem,
  Disk,
  Downloads,
  FoundSubtitle,
  Home,
  ItemsPage,
  PlayOptions,
  PublicSystemInfo,
  Quality,
  RecRow,
  Release,
  RequestArg,
  SessionInfo,
  Settings,
  SubtitleOverview,
  SubtitleStyle,
  TmdbDetails,
  TmdbItem,
  UpdateInfo,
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
  /** Audio stream in the language last chosen for this show (or movie). */
  savedAudioStream: (itemId: string) => invoke<number | null>("saved_audio_stream", { itemId }),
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
  searchMissing: (term: string) => invoke<TmdbItem[]>("search_missing", { term }),
  setTmdbKey: (key: string) => invoke<void>("set_tmdb_key", { key }),
  recommendations: (refresh = false) => invoke<RecRow[]>("get_recommendations", { refresh }),
  tmdbDetails: (mediaType: string, tmdbId: number) => invoke<TmdbDetails>("tmdb_details", { mediaType, tmdbId }),
  prepareTmdbTrailer: (mediaType: string, tmdbId: number) =>
    invoke<string | null>("prepare_tmdb_trailer", { mediaType, tmdbId }),
  arrConnect: (service: ArrService, url: string, key: string) =>
    invoke<ArrOptions>("arr_connect", { service, url, key }),
  arrOptions: (service: ArrService) => invoke<ArrOptions>("arr_options", { service }),
  arrSetDefaults: (service: ArrService, qualityProfileId: number, rootFolder: string) =>
    invoke<void>("arr_set_defaults", { service, qualityProfileId, rootFolder }),
  arrDisconnect: (service: ArrService) => invoke<void>("arr_disconnect", { service }),
  /** `id`: TMDB id for movies, TVDB id for shows. */
  arrState: (mediaType: string, id: number) => invoke<ArrState>("arr_state", { mediaType, id }),
  arrAdd: (mediaType: string, id: number, request?: RequestArg) =>
    invoke<ArrState>("arr_add", { mediaType, id, request: request ?? null }),
  arrReleases: (mediaType: string, id: number, season?: number) =>
    invoke<Release[]>("arr_releases", { mediaType, id, season: season ?? null }),
  libraryRecommendations: (itemId: string) => invoke<TmdbItem[]>("library_recommendations", { itemId }),
  trending: (window: "day" | "week") => invoke<TmdbItem[]>("get_trending", { window }),
  checkUpdate: () => invoke<UpdateInfo | null>("check_update"),
  installUpdate: (version: string) => invoke<string>("install_update", { info: { version } }),
  diskUsage: () => invoke<Disk[]>("disk_usage"),
  arrGrab: (mediaType: string, guid: string, indexerId: number, request?: RequestArg) =>
    invoke<void>("arr_grab", { mediaType, guid, indexerId, request: request ?? null }),
  downloads: (live = false) => invoke<Downloads>("get_downloads", { live }),
  removeDownload: (service: ArrService, ids: number[], blocklist: boolean) =>
    invoke<void>("remove_download", { service, ids, blocklist }),
  searchRequest: (mediaType: string, arrId: number) => invoke<void>("search_request", { mediaType, arrId }),
  setOpinion: (mediaType: string, tmdbId: number, title: string, opinion: "like" | "dislike" | null) =>
    invoke<void>("set_opinion", { mediaType, tmdbId, title, opinion }),
  getOpinion: (mediaType: string, tmdbId: number) =>
    invoke<"like" | "dislike" | null>("get_opinion", { mediaType, tmdbId }),
  disliked: () => invoke<string[]>("get_disliked"),
  forgetRequest: (mediaType: string, tmdbId: number) => invoke<void>("forget_request", { mediaType, tmdbId }),
  setTrailers: (enabled: boolean) => invoke<void>("set_trailers", { enabled }),
  setEmbeddedPlayer: (enabled: boolean) => invoke<void>("set_embedded_player", { enabled }),
  setQuality: (quality: Quality) => invoke<void>("set_quality", { quality }),
  playerCommand: (command: (string | number | boolean)[]) => invoke<void>("player_command", { command }),
  prepareTrailer: (itemId: string) => invoke<string | null>("prepare_trailer", { itemId }),
  setSubtitleDelay: (seconds: number) => invoke<void>("set_subtitle_delay", { seconds }),
  bazarrConnect: (url: string, key: string) => invoke<string>("bazarr_connect", { url, key }),
  bazarrDisconnect: () => invoke<void>("bazarr_disconnect"),
  subtitlesOverview: (itemId: string) => invoke<SubtitleOverview>("subtitles_overview", { itemId }),
  subtitlesSearch: (itemId: string) => invoke<FoundSubtitle[]>("subtitles_search", { itemId }),
  subtitlesDownload: (itemId: string, found: FoundSubtitle) =>
    invoke<{ refreshed: boolean }>("subtitles_download", { itemId, found }),
  subtitlesAuto: (itemId: string, language: string, hi: boolean, forced: boolean) =>
    invoke<{ refreshed: boolean }>("subtitles_auto", { itemId, language, hi, forced }),
};

export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}
