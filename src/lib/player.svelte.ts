// State of the embedded player, for the controls drawn over the video.
// mpv sends property changes ("player-state"), the Skip intro / Next episode
// button ("player-button") and whether video is in the window at all
// ("embedded-player").
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { episodeCache } from "./episodes.svelte";
import type { NowPlaying } from "./types";
import { ui } from "./ui.svelte";

export interface Track {
  id: number;
  type: "audio" | "sub" | "video";
  title?: string;
  lang?: string;
  codec?: string;
  selected?: boolean;
  default?: boolean;
  forced?: boolean;
  external?: boolean;
  "external-filename"?: string;
  /** Stream index in the file (= Jellyfin's index for embedded tracks). */
  "ff-index"?: number;
  "demux-channel-count"?: number;
  /** Video tracks with Dolby Vision metadata. */
  "dolby-vision-profile"?: number;
}

/** What the HDR badge says: the video's dynamic range, `null` for SDR. */
export type Hdr = "Dolby Vision" | "HDR10" | "HLG";

export interface Chapter {
  title?: string;
  time: number;
}

export interface PlayerButton {
  kind: "next" | "skip";
  /** Autoplay countdown, 0..1. */
  fill: number;
}

class PlayerState {
  title = $state("");
  position = $state(0);
  /** When `position` was received, to move the seek bar between updates. */
  positionAt = $state(0);
  duration = $state(0);
  paused = $state(false);
  buffering = $state(false);
  /** Seconds buffered ahead of the position. */
  cached = $state(0);
  volume = $state(100);
  muted = $state(false);
  fullscreen = $state(false);
  subDelay = $state(0);
  tracks = $state<Track[]>([]);
  chapters = $state<Chapter[]>([]);
  /** Transfer function of the playing video (mpv `video-params/gamma`). */
  gamma = $state("");
  button = $state<PlayerButton | null>(null);
  /** What the app is playing (item, series, next episode). */
  item = $state<NowPlaying | null>(null);

  audio = $derived(this.tracks.filter((t) => t.type === "audio"));
  subs = $derived(this.tracks.filter((t) => t.type === "sub"));
  hdr = $derived.by((): Hdr | null => {
    const video = this.tracks.find((t) => t.type === "video" && t.selected);
    if (video?.["dolby-vision-profile"] != null) return "Dolby Vision";
    if (this.gamma === "pq") return "HDR10";
    if (this.gamma === "hlg") return "HLG";
    return null;
  });

  reset() {
    this.title = "";
    this.position = this.duration = this.cached = this.subDelay = 0;
    this.paused = this.buffering = false;
    this.tracks = [];
    this.chapters = [];
    this.gamma = "";
    this.button = null;
  }

  apply(name: string, data: unknown) {
    switch (name) {
      case "time-pos":
        if (typeof data === "number") {
          this.position = data;
          this.positionAt = performance.now();
        }
        break;
      case "duration":
        this.duration = typeof data === "number" ? data : 0;
        break;
      case "pause":
        this.paused = data === true;
        break;
      case "paused-for-cache":
        this.buffering = data === true;
        break;
      case "demuxer-cache-time":
        this.cached = typeof data === "number" ? data : 0;
        break;
      case "volume":
        if (typeof data === "number") this.volume = data;
        break;
      case "mute":
        this.muted = data === true;
        break;
      case "fullscreen":
        this.fullscreen = data === true;
        break;
      case "sub-delay":
        this.subDelay = typeof data === "number" ? data : 0;
        break;
      case "media-title":
        this.title = typeof data === "string" ? data : "";
        break;
      case "track-list":
        this.tracks = Array.isArray(data) ? (data as Track[]) : [];
        break;
      case "video-params/gamma":
        this.gamma = typeof data === "string" ? data : "";
        break;
      case "chapter-list":
        this.chapters = Array.isArray(data) ? (data as Chapter[]) : [];
        break;
    }
  }

  /** Position now, moved on from the last update while playing. */
  now(at: number): number {
    if (this.paused || this.buffering) return this.position;
    return Math.min(this.position + (at - this.positionAt) / 1000, this.duration || Infinity);
  }
}

export const player = new PlayerState();

/** Send an mpv command (see `player_command` for what's allowed). */
export function mpv(...command: (string | number | boolean)[]) {
  void api.playerCommand(command).catch(() => {});
}

export function startPlayerEvents() {
  const un = [
    listen<boolean>("embedded-player", (e) => {
      if (e.payload) player.reset();
      ui.playing = e.payload;
    }),
    listen<NowPlaying | null>("now-playing", (e) => {
      player.item = e.payload;
      // Ready before the episodes menu is opened.
      if (e.payload?.seriesId) episodeCache.prefetch(e.payload.seriesId, e.payload.seasonId);
    }),
    listen<{ name: string; data: unknown }>("player-state", (e) => player.apply(e.payload.name, e.payload.data)),
    listen<{ kind: "next" | "skip"; fill: number | null }>("player-button", (e) => {
      const { kind, fill } = e.payload;
      player.button = fill === null ? null : { kind, fill };
    }),
  ];
  return () => un.forEach((p) => void p.then((u) => u()));
}

/** "1:02:03" / "4:05". */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

const languages = new Intl.DisplayNames(undefined, { type: "language" });

/** Readable track name: its title, else its language, else its number.
 *  Subtitle files loaded by URL take Jellyfin's language and title (mpv
 *  only knows them as "stream.srt"). */
export function trackLabel(track: Track): string {
  const t = { ...track };
  if (t.external) {
    const info = player.item?.externalSubs?.find((s) => s.url === t["external-filename"]);
    if (info) {
      t.lang = info.language ?? undefined;
      t.title = info.title ?? undefined;
      t.forced = info.forced;
    }
    // A file name isn't a name.
    if (t.title && /\.[a-z0-9]{2,4}$/i.test(t.title)) t.title = undefined;
  }
  let lang = "";
  if (t.lang && t.lang !== "und") {
    try {
      lang = languages.of(t.lang) ?? t.lang;
    } catch {
      lang = t.lang;
    }
    lang = lang.charAt(0).toUpperCase() + lang.slice(1);
  }
  const name = t.title && t.title !== lang ? (lang ? `${lang} · ${t.title}` : t.title) : lang;
  const extra = [t.forced && "forced", t.type === "audio" && t["demux-channel-count"] && channels(t["demux-channel-count"])]
    .filter(Boolean)
    .join(", ");
  return [name || `Track ${t.id}`, extra && `(${extra})`].filter(Boolean).join(" ");
}

function channels(n: number): string {
  return n === 1 ? "mono" : n === 2 ? "stereo" : n === 6 ? "5.1" : n === 8 ? "7.1" : `${n} ch`;
}
