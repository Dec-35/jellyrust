// Stack router. Back restores scroll position and the previously focused card,
// which matters for keyboard/gamepad use.
import { tick } from "svelte";
import type { BaseItem, TmdbItem } from "./types";

/** What the Search page shows, kept on its history entry so Back restores it. */
export interface SearchMemory {
  term: string;
  searched: string;
  results: BaseItem[];
  missing: TmdbItem[];
  episodesScroll: number;
}

export type Route =
  | { name: "home" }
  | { name: "library"; library: BaseItem }
  | { name: "item"; id: string }
  | { name: "search"; memory?: SearchMemory }
  | { name: "settings" }
  | { name: "downloads" }
  | { name: "requests" }
  | { name: "tmdb"; mediaType: "movie" | "tv"; tmdbId: number };

interface Entry {
  route: Route;
  scrollY: number;
  focusKey: string | null;
}

let stack = $state<Entry[]>([{ route: { name: "home" }, scrollY: 0, focusKey: null }]);

function snapshot() {
  const top = stack[stack.length - 1];
  top.scrollY = window.scrollY;
  top.focusKey = (document.activeElement as HTMLElement | null)?.dataset?.focusKey ?? null;
}

async function arrive(entry: Entry | null) {
  await tick();
  // Give async views a moment to render before restoring.
  requestAnimationFrame(() => {
    window.scrollTo({ top: entry?.scrollY ?? 0 });
    const main = document.querySelector("main");
    const target =
      (entry?.focusKey && main?.querySelector<HTMLElement>(`[data-focus-key="${CSS.escape(entry.focusKey)}"]`)) ||
      main?.querySelector<HTMLElement>("[data-autofocus]") ||
      main?.querySelector<HTMLElement>("button, input, a[href]");
    target?.focus({ preventScroll: true });
  });
}

export const nav = {
  get route(): Route {
    return stack[stack.length - 1].route;
  },
  get canBack(): boolean {
    return stack.length > 1;
  },
  push(route: Route) {
    snapshot();
    stack.push({ route, scrollY: 0, focusKey: null });
    arrive(null);
  },
  /** Top-level navigation (nav bar): reset history. */
  root(route: Route) {
    stack = [{ route, scrollY: 0, focusKey: null }];
    arrive(null);
  },
  /** Swap the current page (e.g. a TMDB page for the library's own). */
  replace(route: Route) {
    stack[stack.length - 1] = { route, scrollY: 0, focusKey: null };
    arrive(null);
  },
  back() {
    if (stack.length < 2) return;
    stack.pop();
    arrive(stack[stack.length - 1]);
  },
};
