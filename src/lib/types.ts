// Mirrors the Rust DTOs in src-tauri/src/{config,jellyfin/models,commands}.rs.

export interface SessionInfo {
  serverUrl: string;
  serverName: string;
  userId: string;
  userName: string;
  isAdmin: boolean;
}

export interface PublicSystemInfo {
  serverName: string;
  version: string;
  id: string;
}

export interface UserData {
  played: boolean;
  playbackPositionTicks: number;
  playedPercentage?: number | null;
  unplayedItemCount?: number | null;
  isFavorite: boolean;
}

export interface BaseItem {
  id: string;
  name: string;
  type: string;
  /** External ids: "Tmdb", "Tvdb", "Imdb". */
  providerIds?: Record<string, string>;
  /** TMDB still file for episodes (set when there is a Seerr). */
  tmdbStill?: string | null;
  mediaType?: string | null;
  collectionType?: string | null;
  overview?: string | null;
  productionYear?: number | null;
  runTimeTicks?: number | null;
  communityRating?: number | null;
  officialRating?: string | null;
  indexNumber?: number | null;
  parentIndexNumber?: number | null;
  seriesId?: string | null;
  seriesName?: string | null;
  seriesPrimaryImageTag?: string | null;
  imageTags: Record<string, string>;
  remoteTrailers?: { url: string; name?: string | null }[];
  backdropImageTags: string[];
  parentBackdropItemId?: string | null;
  parentBackdropImageTags: string[];
  parentThumbItemId?: string | null;
  parentThumbImageTag?: string | null;
  parentLogoItemId?: string | null;
  parentLogoImageTag?: string | null;
  primaryImageAspectRatio?: number | null;
  userData?: UserData | null;
  seasonId?: string | null;
  seasonName?: string | null;
  childCount?: number | null;
  premiereDate?: string | null;
  endDate?: string | null;
  status?: string | null;
  genres: string[];
  taglines: string[];
  studios: { name: string; id: string }[];
  people: Person[];
  mediaSources: MediaSource[];
}

export interface Person {
  id: string;
  name: string;
  role?: string | null;
  type?: string | null;
  primaryImageTag?: string | null;
}

export interface MediaSource {
  id: string;
  name?: string | null;
  container?: string | null;
  size?: number | null;
  bitrate?: number | null;
  defaultAudioStreamIndex?: number | null;
  defaultSubtitleStreamIndex?: number | null;
  mediaStreams: MediaStream[];
}

export interface MediaStream {
  index: number;
  type: "Video" | "Audio" | "Subtitle" | string;
  codec?: string | null;
  language?: string | null;
  displayTitle?: string | null;
  title?: string | null;
  isDefault: boolean;
  isForced: boolean;
  isExternal: boolean;
  width?: number | null;
  height?: number | null;
  videoRange?: string | null;
  videoRangeType?: string | null;
  channels?: number | null;
}

export interface ItemsPage {
  items: BaseItem[];
  totalRecordCount: number;
}

export interface Home {
  nextUp: BaseItem[];
  latest: BaseItem[];
}

export interface PlayerInfo {
  binary: string;
  version?: string | null;
  error?: string | null;
}

export interface AppInfo {
  version: string;
  flatpak: boolean;
  macApp: boolean;
  windows: boolean;
  tv: boolean;
  player: PlayerInfo;
}

/** Jellyfin stream indices; undefined = server default, subtitle -1 = off. */
export interface PlayOptions {
  audioIndex?: number;
  subtitleIndex?: number;
  /** Start here instead of the resume point. */
  startSeconds?: number;
}

export type Quality = "original" | "1080p-20" | "1080p-8" | "720p-4" | "480p-1.5";

export interface SubtitleStyle {
  scale: number;
  color: string;
  outline: number;
  outlineColor: string;
  background: "none" | "box";
  backgroundOpacity: number;
  position: number;
  overrideAss: boolean;
}

export interface NowPlaying {
  title: string;
  delayTitle: string;
  delay: number;
  subtitlesOn: boolean;
  imageSubtitles: boolean;
  itemId: string;
  seriesId?: string | null;
  seasonId?: string | null;
  /** Episode after this one. */
  nextId?: string | null;
  /** Jellyfin's info for subtitle files mpv loaded by URL. */
  externalSubs: { index: number; url: string; language?: string | null; title?: string | null; forced: boolean }[];
  quality: Quality;
  qualities: { key: Quality; label: string; detail: string }[];
  /** Tracks it started with (Jellyfin indexes; subtitle -1 = off). */
  audioIndex?: number | null;
  subtitleIndex?: number | null;
}

export interface Settings {
  autoplayNext: boolean;
  trailers: boolean;
  errorReports: boolean;
  errorReportsAvailable: boolean;
  embeddedPlayer: boolean;
  /** This system can draw video inside the window. */
  embeddedAvailable: boolean;
  /** HDR plays inside the window too. */
  hdrInApp: boolean;
  radarr: ArrSummary;
  sonarr: ArrSummary;
  bazarr: { url: string; hasKey: boolean };
  subtitleStyle: SubtitleStyle;
  defaultSubtitleStyle: SubtitleStyle;
  nowPlaying: NowPlaying | null;
}

/** A TMDB movie/show that isn't in the library. */
export interface TmdbItem {
  tmdbId: number;
  mediaType: "movie" | "tv";
  title: string;
  year?: number | null;
  overview?: string | null;
  poster?: string | null;
  popularity: number;
  /** Set when the library has it. */
  libraryItemId?: string | null;
}

export interface RecRow {
  title: string;
  items: TmdbItem[];
}

export interface TmdbDetails {
  tmdbId: number;
  mediaType: "movie" | "tv";
  title: string;
  year?: number | null;
  overview?: string | null;
  tagline?: string | null;
  runtimeMinutes?: number | null;
  rating?: number | null;
  genres: string[];
  poster?: string | null;
  backdrop?: string | null;
  cast: { name: string; character?: string | null; profile?: string | null }[];
  directors: string[];
  trailers: string[];
  tvdbId?: number | null;
  seasons: Season[];
  recommendations: TmdbItem[];
  libraryItemId?: string | null;
  request: RequestInfo;
}

export interface Season {
  number: number;
  name: string;
  episodes?: number | null;
  state: "none" | "pending" | "approved" | "partial" | "available";
}

/** Where a title's request stands in Seerr. */
export interface RequestInfo {
  state: "none" | "pending" | "approved" | "partial" | "available" | "declined" | "failed";
  progress?: number | null;
  /** The user's own pending request, which they may withdraw. */
  cancelId?: number | null;
  requestable: boolean;
}

export interface TitleRequest {
  request: RequestInfo;
  seasons: Season[];
}

export interface RequestServer {
  id: number;
  name: string;
  isDefault: boolean;
  profileId?: number | null;
  rootFolder?: string | null;
  profiles: { id: number; name: string }[];
  rootFolders: string[];
}

export interface RequestOptions {
  serverId: number;
  profileId: number;
  rootFolder: string;
}

/** One of the user's requests in Seerr. */
export interface MyRequest {
  id: number;
  mediaType: "movie" | "tv";
  tmdbId: number;
  state: Exclude<RequestInfo["state"], "none">;
  progress?: number | null;
  seasons: number[];
  createdAt?: string | null;
  title: string;
  poster?: string | null;
  year?: number | null;
  itemId?: string | null;
}

/** What this user can do. */
export interface Access {
  /** Jellyfin administrator: Radarr, Sonarr and Bazarr. */
  admin: boolean;
  seerr: {
    state: "ready" | "password" | "off" | "none" | "unreachable";
    message?: string | null;
    url?: string | null;
    defaultUrl?: string | null;
    /** null: the default address. Empty: turned off. */
    customUrl?: string | null;
    requestMovies: boolean;
    requestShows: boolean;
    chooseOptions: boolean;
  };
}

export type ArrService = "radarr" | "sonarr";

/** One download in Radarr/Sonarr's queue (season packs grouped). */
export interface QueueItem {
  ids: number[];
  service: ArrService;
  mediaType: "movie" | "tv";
  tmdbId?: number | null;
  title: string;
  detail?: string | null;
  release: string;
  poster?: string | null;
  progress: number;
  size: number;
  state: "downloading" | "queued" | "paused" | "importing" | "warning" | "failed";
  message?: string | null;
  timeLeft?: string | null;
  /** Bytes per second while downloading, once measured. */
  speed?: number | null;
  quality?: string | null;
  client?: string | null;
}

/** A title requested from the app. */
export interface RequestView {
  mediaType: "movie" | "tv";
  tmdbId: number;
  arrId: number;
  title: string;
  poster?: string | null;
  year?: number | null;
  requestedAt: number;
  arrivedAt?: number | null;
  itemId?: string | null;
  state: "searching" | "downloading" | "arrived";
}

export interface Downloads {
  queue: QueueItem[];
  requests: RequestView[];
  errors: string[];
  configured: boolean;
}

/** Sent with add/grab so the title shows on the Downloads page. */
export interface RequestArg {
  tmdbId: number;
  arrId: number;
  title: string;
  poster?: string | null;
  year?: number | null;
}

/** A subtitle language as Bazarr reports it (`code`: ISO 639-1). */
export interface SubLang {
  name: string;
  code: string;
  forced: boolean;
  hi: boolean;
  path?: string | null;
}

export interface SubtitleOverview {
  current: SubLang[];
  missing: SubLang[];
}

/** A subtitle a Bazarr provider offers. Sent back as-is to download it. */
export interface FoundSubtitle {
  provider: string;
  subtitle: string;
  language: string;
  score: number;
  hi: boolean;
  forced: boolean;
  originalFormat: boolean;
  release: string[];
  uploader?: string | null;
  matches: string[];
  mismatches: string[];
}

export interface ArrSummary {
  url: string;
  qualityProfileId?: number | null;
  rootFolder?: string | null;
  hasKey: boolean;
  ready: boolean;
}

export interface ArrOptions {
  version: string;
  qualityProfiles: { id: number; name: string }[];
  rootFolders: { path: string; freeSpace?: number | null }[];
}

export interface Release {
  guid: string;
  indexerId: number;
  title: string;
  indexer: string;
  protocol: string;
  quality: string;
  size: number;
  ageHours: number;
  seeders?: number | null;
  leechers?: number | null;
  customFormatScore: number;
  languages: string[];
  rejected: boolean;
  rejections: string[];
  fullSeason: boolean;
}

export interface Disk {
  path: string;
  label: string;
  free: number;
  total: number;
}

export interface UpdateInfo {
  version: string;
  current: string;
  notes: string;
  pageUrl: string;
  assetName: string;
  assetUrl: string;
  size: number;
}
