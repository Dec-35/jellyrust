import type { BaseItem } from "./types";

const TICKS_PER_SECOND = 10_000_000;

/** "1h 52m" / "47m" */
export function runtime(ticks?: number | null): string {
  if (!ticks) return "";
  const m = Math.round(ticks / TICKS_PER_SECOND / 60);
  return m >= 60 ? `${Math.floor(m / 60)}h ${m % 60}m` : `${m}m`;
}

/** "1:02:03" / "12:34" */
export function clock(ticks: number): string {
  const s = Math.floor(ticks / TICKS_PER_SECOND);
  const hh = Math.floor(s / 3600);
  const mm = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return hh ? `${hh}:${String(mm).padStart(2, "0")}:${ss}` : `${mm}:${ss}`;
}

/** "S1·E3" */
export function episodeCode(item: BaseItem): string {
  return `S${item.parentIndexNumber ?? "?"}·E${item.indexNumber ?? "?"}`;
}

export function years(item: BaseItem): string {
  if (item.type !== "Series") return item.productionYear?.toString() ?? "";
  const start = item.productionYear;
  if (!start) return "";
  if (item.status === "Continuing") return `${start}–`;
  const end = item.endDate ? new Date(item.endDate).getFullYear() : null;
  return end && end !== start ? `${start}–${end}` : String(start);
}

export function resumeTicks(item: BaseItem | null | undefined): number {
  return item?.userData?.playbackPositionTicks ?? 0;
}
